//! ion's calls to launch policy providers, each on a blocking thread with a
//! deadline, and what it makes of their answers: one decision from the
//! admission providers, and the advisors' proposals. `admit_by` runs them
//! for a launch and returns the `Admitted` token that
//! `process::spawn_engine` takes.

use std::collections::BTreeSet;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use futures_util::future::join_all;
use serde::Serialize;
use tokio::process::Command;
use tokio::time::Instant;

use super::decision::{
    option_list_unavailable, proposal_rejected, proposals_conflict, provider_busy,
    provider_cancelled, provider_failed, provider_not_called, provider_timed_out,
    provider_unreadable, registration_problem, showable, strictest, watched_without_watch,
};
use super::machine_policy;
use super::slots::Registered;
use super::{
    Decision, Extensions, LaunchRecord, LaunchView, Outcome, Proposal, Purpose, ReplacedServer,
    ServerConfig, PROVIDER_TIMEOUT,
};
use crate::commands::server::PREPARE_TIMEOUT;
use crate::engine::launch::{
    assemble, assemble_with, AppliedProposal, PreparedLaunch, ProposalError, Resolved,
    NO_OPTION_LIST,
};
use crate::engine::risky_options::Needs;
use crate::logging::RefusalStage;
use crate::net::validate_prepared_command;
use crate::option_guard::{needs_of_launch, unreadable};
use crate::IonError;

// Only the tests name these; they reach them through `use super::*`.
#[cfg(test)]
use super::{Admission, LaunchAdvisor, Provider, RuntimeWatch, WatchContext, WatchEnd};
#[cfg(test)]
use std::time::Duration;

#[cfg(test)]
mod context_pool_tests;
#[cfg(test)]
mod model_name_tests;
#[cfg(test)]
mod picture_file_tests;
#[cfg(test)]
mod repeated_text_tests;
#[cfg(test)]
mod thinking_tests;

/// The most proposals one advisor's answer, and all the advisors' answers
/// once equal proposals count once, may hold.
const MAX_PROPOSALS: usize = 32;
/// The longest option a proposal may name, in characters.
const MAX_OPTION: usize = 64;
/// The most values one proposal may hold.
const MAX_VALUES: usize = 8;
/// The longest value a proposal may hold, in characters.
const MAX_VALUE: usize = 4096;
/// The longest reason a proposal may give, in characters.
const MAX_REASON: usize = 300;

/// How ion's call to one provider went.
pub(crate) enum Call<T> {
    /// The provider answered in time.
    Done(T),
    /// The deadline passed before the provider answered; the call may still run.
    TimedOut,
    /// The shared deadline had already passed, so the provider was not called.
    DeadlineElapsed,
    /// The provider panicked.
    Panicked,
    /// The runtime cancelled the task before its blocking callback ran.
    Cancelled,
    /// A call that timed out earlier has not returned yet, so ion did not
    /// call the provider again.
    Busy,
}

/// Calls every provider at once, each on a blocking thread, and waits for
/// their answers until `deadline`. A provider whose call timed out is
/// `Busy` until that call returns. A deadline that has already passed calls
/// no provider: each is `DeadlineElapsed`, and none becomes `Busy`. The results
/// keep the providers' order, each with the provider's id.
pub(crate) async fn call_each<P, T, F>(
    providers: &[Registered<P>],
    deadline: Instant,
    call: F,
) -> Vec<(String, Call<T>)>
where
    P: ?Sized + Send + Sync + 'static,
    T: Send + 'static,
    F: Fn(&P) -> T + Clone + Send + 'static,
{
    join_all(providers.iter().map(|registered| {
        let call = call.clone();
        async move {
            (
                registered.id.clone(),
                call_one(registered, deadline, call).await,
            )
        }
    }))
    .await
}

/// `call_each` with each provider given `view` as ion gives it to a
/// provider at the surface version that provider declared
/// (`LaunchView::for_surface`).
async fn call_each_on<P, T>(
    providers: &[Registered<P>],
    deadline: Instant,
    view: &Arc<LaunchView>,
    call: fn(&P, &LaunchView) -> T,
) -> Vec<(String, Call<T>)>
where
    P: ?Sized + Send + Sync + 'static,
    T: Send + 'static,
{
    join_all(providers.iter().map(|registered| {
        let view = LaunchView::for_surface(view, registered.version);
        let call = move |provider: &P| call(provider, &view);
        async move {
            (
                registered.id.clone(),
                call_one(registered, deadline, call).await,
            )
        }
    }))
    .await
}

async fn call_one<P, T, F>(registered: &Registered<P>, deadline: Instant, call: F) -> Call<T>
where
    P: ?Sized + Send + Sync + 'static,
    T: Send + 'static,
    F: FnOnce(&P) -> T + Send + 'static,
{
    call_registered(registered, deadline, call, false).await
}

pub(crate) async fn call_detached<P, T, F>(
    registered: &Registered<P>,
    deadline: Instant,
    call: F,
) -> Call<T>
where
    P: ?Sized + Send + Sync + 'static,
    T: Send + 'static,
    F: FnOnce(&P) -> T + Send + 'static,
{
    call_registered(registered, deadline, call, true).await
}

async fn call_registered<P, T, F>(
    registered: &Registered<P>,
    deadline: Instant,
    call: F,
    detached: bool,
) -> Call<T>
where
    P: ?Sized + Send + Sync + 'static,
    T: Send + 'static,
    F: FnOnce(&P) -> T + Send + 'static,
{
    call_tracked(
        &registered.provider,
        &registered.id,
        &registered.stuck,
        deadline,
        call,
        detached,
    )
    .await
}

/// One call to `provider`, whose unfinished calls `stuck` tracks: while one
/// that timed out still runs, the provider is `Busy` for calls tracked there.
async fn call_tracked<P, T, F>(
    provider: &Arc<P>,
    id: &str,
    stuck: &Mutex<Vec<Arc<AtomicBool>>>,
    deadline: Instant,
    call: F,
    detached: bool,
) -> Call<T>
where
    P: ?Sized + Send + Sync + 'static,
    T: Send + 'static,
    F: FnOnce(&P) -> T + Send + 'static,
{
    // An earlier step of the same admission may have used up the deadline;
    // a call that started now would only time out and leave the provider
    // busy.
    if deadline <= Instant::now() {
        return Call::DeadlineElapsed;
    }
    let Some(done) = start(stuck) else {
        return Call::Busy;
    };
    let _pending = PendingCall {
        stuck,
        done: Arc::clone(&done),
    };
    let provider = Arc::clone(provider);
    let returned = SetOnDrop(Arc::clone(&done));
    let crash = super::crash::capture();
    let source = id.to_string();
    let invoke = move || {
        let _returned = returned;
        super::crash::scope(crash, source, || call(&*provider))
    };
    if detached {
        // Lifecycle callbacks may outlive cancelled starts. The runtime must
        // be able to shut down without joining an extension's blocked thread.
        let (sent, received) = tokio::sync::oneshot::channel();
        let thread = std::thread::Builder::new()
            .name("ion-llm-launch-callback".into())
            .spawn(move || {
                let _ = sent.send(std::panic::catch_unwind(std::panic::AssertUnwindSafe(
                    invoke,
                )));
            });
        if thread.is_err() {
            return Call::Cancelled;
        }
        return match tokio::time::timeout_at(deadline, received).await {
            Ok(Ok(Ok(value))) => Call::Done(value),
            Ok(Ok(Err(_))) => Call::Panicked,
            Ok(Err(_)) => Call::Cancelled,
            Err(_) => Call::TimedOut,
        };
    }
    let task = tokio::task::spawn_blocking(invoke);
    match tokio::time::timeout_at(deadline, task).await {
        Ok(answer) => joined(answer),
        Err(_) => Call::TimedOut,
    }
}

/// Distinguish a callback panic from a task cancelled before it could run.
fn joined<T>(answer: Result<T, tokio::task::JoinError>) -> Call<T> {
    match answer {
        Ok(answer) => Call::Done(answer),
        Err(error) if error.is_cancelled() => Call::Cancelled,
        Err(_) => Call::Panicked,
    }
}

/// The done flag for a new call tracked in `stuck`, or None while a call
/// that timed out is still running.
fn start(stuck: &Mutex<Vec<Arc<AtomicBool>>>) -> Option<Arc<AtomicBool>> {
    let mut stuck = lock(stuck);
    stuck.retain(|done| !done.load(Ordering::Acquire));
    if !stuck.is_empty() {
        return None;
    }
    Some(Arc::new(AtomicBool::new(false)))
}

/// Retain every unfinished call when its waiter times out or is cancelled.
/// Concurrent calls must not overwrite one another's outstanding work.
struct PendingCall<'a> {
    stuck: &'a Mutex<Vec<Arc<AtomicBool>>>,
    done: Arc<AtomicBool>,
}

impl Drop for PendingCall<'_> {
    fn drop(&mut self) {
        if !self.done.load(Ordering::Acquire) {
            lock(self.stuck).push(Arc::clone(&self.done));
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Sets its flag when dropped: when the call that owns it returns, panics
/// or never runs.
struct SetOnDrop(Arc<AtomicBool>);

impl Drop for SetOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

/// The admission providers' decision on `view`: the strictest of their
/// answers, each valid one with its provider's id as `source`, and ion's
/// refusal for each provider that returned a decision failing validation,
/// timed out, panicked or is still busy. The id replaces any source the
/// provider gave before the decision is checked. A watched admission
/// refuses unless a watch from that same extension is registered. Each
/// provider's watch requirement is checked before decisions are combined.
/// No providers admit.
pub(crate) async fn decide(ext: &Extensions, view: Arc<LaunchView>, deadline: Instant) -> Decision {
    let answers = call_each_on(&ext.admission, deadline, &view, |p, view| p.decide(view)).await;
    strictest(answers.into_iter().map(|(id, call)| match call {
        Call::Done(mut decision) => {
            decision.source = Some(id.clone());
            match decision.validate() {
                Ok(())
                    if decision.outcome == Outcome::AdmitWatched
                        && !ext.watches.iter().any(|watch| watch.id == id) =>
                {
                    watched_without_watch(&id)
                }
                Ok(()) => decision,
                Err(why) => provider_unreadable(&id, &why),
            }
        }
        Call::TimedOut => provider_timed_out(&id),
        Call::DeadlineElapsed => provider_not_called(&id),
        Call::Panicked => provider_failed(&id),
        Call::Cancelled => provider_cancelled(&id),
        Call::Busy => provider_busy(&id),
    }))
}

/// How long ion waits for each admission provider's recheck token.
pub(crate) const TOKEN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

/// What the admission providers' recheck tokens say now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Recheck {
    /// Each provider's last token answer, in registration order. It changes
    /// only when an answer does: a call that is slow, still running from an
    /// earlier ask, or panicked keeps the provider's last answer.
    pub(crate) key: String,
    /// Whether asking again can change `key`: some provider answered a
    /// token, or has not answered yet. False once every provider answered
    /// None, and with no admission providers.
    pub(crate) poll: bool,
}

/// Asks every admission provider for its recheck token, each until
/// `deadline` at the latest, on calls of its own: such a call never makes
/// the provider `Busy` for `decide`, and while one that timed out still
/// runs, ion does not ask that provider again.
pub(crate) async fn recheck(ext: &Extensions, deadline: Instant) -> Recheck {
    let answers = join_all(ext.admission.iter().map(|registered| async move {
        let call = call_tracked(
            &registered.provider,
            &registered.id,
            &registered.side.stuck,
            deadline,
            super::Admission::recheck_token,
            true,
        )
        .await;
        let mut last = lock(&registered.side.last_token);
        if let Call::Done(token) = call {
            *last = Some(token);
        }
        (registered.id.clone(), *last)
    }))
    .await;
    let poll = answers.iter().any(|(_, last)| *last != Some(None));
    let key = answers
        .iter()
        .map(|(id, last)| match last {
            Some(Some(token)) => format!("{id}={token}"),
            Some(None) => format!("{id}=-"),
            None => format!("{id}=?"),
        })
        .collect::<Vec<_>>()
        .join(";");
    Recheck { key, poll }
}

/// The advisors' proposals for `view`, in their order. Proposals whose
/// options match once `_` counts as `-` in a `--` word count once when their
/// values are equal and refuse when they differ. An advisor that timed out,
/// panicked, is still busy, or answered with a malformed proposal or more
/// than 32 refuses; the strictest such refusal is the `Err`. More than 32
/// proposals in all refuse too.
pub(crate) async fn propose(
    ext: &Extensions,
    view: Arc<LaunchView>,
    deadline: Instant,
) -> Result<Vec<AppliedProposal>, Decision> {
    let answers = call_each_on(&ext.advisors, deadline, &view, |p, view| p.propose(view)).await;
    let mut refusals = Vec::new();
    let mut proposed = Vec::new();
    for ((id, call), advisor) in answers.into_iter().zip(&ext.advisors) {
        match call {
            Call::Done(proposals) => match answer(&id, advisor.version, proposals) {
                Ok(applied) => proposed.extend(applied),
                Err(error) => refusals.push(proposal_rejected(&error)),
            },
            Call::TimedOut => refusals.push(provider_timed_out(&id)),
            Call::DeadlineElapsed => refusals.push(provider_not_called(&id)),
            Call::Panicked => refusals.push(provider_failed(&id)),
            Call::Cancelled => refusals.push(provider_cancelled(&id)),
            Call::Busy => refusals.push(provider_busy(&id)),
        }
    }
    if !refusals.is_empty() {
        return Err(strictest(refusals));
    }
    merged(proposed).map_err(|error| match error.why {
        CONFLICT => proposals_conflict(&error.option),
        _ => proposal_rejected(&error),
    })
}

/// Why `merged` refuses proposals that give one option different values.
const CONFLICT: &str = "proposed again with a different value";
/// Why ion refuses proposals past the 32nd.
const TOO_MANY: &str = "more than 32 proposals";

/// One advisor's answer as ion applies it, each proposal with the
/// advisor's id and declared surface version; or why ion refuses it: it
/// holds more than 32 proposals, naming the first past the limit, or a
/// malformed one, naming the first.
pub(crate) fn answer(
    id: &str,
    version: u32,
    proposals: Vec<Proposal>,
) -> Result<Vec<AppliedProposal>, ProposalError> {
    let error = |option: &str, why| ProposalError {
        extension_id: id.to_string(),
        option: option.to_string(),
        why,
    };
    if let Some(extra) = proposals.get(MAX_PROPOSALS) {
        return Err(error(&extra.option, TOO_MANY));
    }
    if let Some((proposal, why)) = proposals
        .iter()
        .find_map(|p| malformed(p).map(|why| (p, why)))
    {
        return Err(error(&proposal.option, why));
    }
    Ok(proposals
        .into_iter()
        .map(|p| AppliedProposal {
            extension_id: id.to_string(),
            surface_version: version,
            option: p.option,
            values: p.values,
            reason: p.reason,
        })
        .collect())
}

/// `proposed` in order, with proposals whose options match once `_` counts
/// as `-` in a `--` word counted once, in the earliest one's place, when
/// their values are equal; or why ion refuses them: such values differ
/// (`CONFLICT`, naming the earlier option), or more than 32 remain. Of
/// equal proposals the first is kept, except that one from an advisor below
/// the version that may replace ion defaults takes the place of an earlier
/// one from an advisor at or above it. Each advisor's proposal is then held to
/// its own version's rule whatever order the advisors are registered in, and
/// advisors that share a rule keep today's first-wins order.
pub(crate) fn merged(
    proposed: Vec<AppliedProposal>,
) -> Result<Vec<AppliedProposal>, ProposalError> {
    let mut applied: Vec<AppliedProposal> = Vec::new();
    for proposal in proposed {
        let key = option_key(&proposal.option);
        match applied
            .iter_mut()
            .find(|earlier| option_key(&earlier.option) == key)
        {
            None => applied.push(proposal),
            Some(earlier) if earlier.values == proposal.values => {
                if proposal.surface_version < super::REPLACES_ION_DEFAULTS
                    && earlier.surface_version >= super::REPLACES_ION_DEFAULTS
                {
                    *earlier = proposal;
                }
            }
            Some(earlier) => {
                return Err(ProposalError {
                    extension_id: proposal.extension_id,
                    option: earlier.option.clone(),
                    why: CONFLICT,
                })
            }
        }
    }
    if let Some(extra) = applied.get(MAX_PROPOSALS) {
        return Err(ProposalError {
            extension_id: extra.extension_id.clone(),
            option: extra.option.clone(),
            why: TOO_MANY,
        });
    }
    Ok(applied)
}

/// Why `proposal` is malformed, if it is. The option and the reason reach
/// ion's log and refusals, so neither may hold a character that is not
/// `decision::showable`: a control, format or line-break character; a value
/// may hold any character but NUL, since a chat template may span lines.
fn malformed(proposal: &Proposal) -> Option<&'static str> {
    let chars = |text: &str| text.chars().count();
    let hidden = |text: &str| !text.chars().all(showable);
    let option = &proposal.option;
    if option.is_empty() || chars(option) > MAX_OPTION || hidden(option) {
        Some("the option is empty, longer than 64 characters or holds a control, format or line-break character")
    } else if proposal.values.len() > MAX_VALUES {
        Some("more than 8 values")
    } else if proposal
        .values
        .iter()
        .any(|value| chars(value) > MAX_VALUE || value.contains('\0'))
    {
        Some("a value is longer than 4,096 characters or holds NUL")
    } else if chars(&proposal.reason) > MAX_REASON || hidden(&proposal.reason) {
        Some("the reason is longer than 300 characters or holds a control, format or line-break character")
    } else {
        None
    }
}

/// `option` as proposals compare it: llama.cpp reads `_` as `-` in a word
/// that starts with `--`.
fn option_key(option: &str) -> String {
    if option.starts_with("--") {
        option.replace('_', "-")
    } else {
        option.to_string()
    }
}

/// A launch to admit: its configuration, why ion asks, and the running
/// server it replaces, if any.
#[derive(Clone)]
pub(crate) struct Request {
    pub(crate) config: ServerConfig,
    pub(crate) purpose: Purpose,
    pub(crate) replacing: Option<ReplacedServer>,
    /// What the user confirmed for this start (`option_guard`).
    pub(crate) confirmed: BTreeSet<String>,
}

/// How an admission ended.
// Built once per launch and matched at once; boxing would only add a hop.
#[allow(clippy::large_enum_variant)]
pub(crate) enum Verdict {
    /// Every check passed; the token is what `process::spawn_engine` takes.
    Admitted(Admitted),
    /// Refused before start, by a provider or by ion because of one.
    Refused(Decision),
    /// The final command failed ion's key check.
    Failed(IonError),
    /// The final command turns on options that the request does not confirm.
    Unconfirmed(Needs),
    /// ion cannot tell what the final command turns on.
    Unreadable(IonError),
    /// These checks did not finish within `PREPARE_TIMEOUT`.
    PrepareTimedOut,
}

/// An admitted launch: the command to spawn, the launch as the providers
/// saw it and the decision that admitted it. Only `admit_by` builds one, and
/// `process::spawn_engine` takes nothing else, so every engine start passes
/// admission.
pub(crate) struct Admitted {
    pub(crate) prepared: Option<super::lifecycle::Guards>,
    command: Command,
    launch: Arc<LaunchView>,
    decision: Decision,
    needs: Needs,
}

impl Admitted {
    /// What the launch turns on, all of it confirmed.
    pub(crate) fn needs(&self) -> &Needs {
        &self.needs
    }

    /// The launch as admission saw it.
    pub(crate) fn launch(&self) -> Arc<LaunchView> {
        Arc::clone(&self.launch)
    }

    /// The decision that admitted the launch.
    pub(crate) fn decision(&self) -> &Decision {
        &self.decision
    }

    /// Sets the engine's stdio. With `stdin` None, the engine inherits
    /// ion's.
    pub(crate) fn set_stdio(&mut self, stdin: Option<Stdio>, stdout: Stdio, stderr: Stdio) {
        if let Some(stdin) = stdin {
            self.command.stdin(stdin);
        }
        self.command.stdout(stdout).stderr(stderr);
    }

    /// The arguments of the command to spawn, secret values included.
    pub(crate) fn args(&self) -> Vec<String> {
        let args = self.command.as_std().get_args();
        args.map(|arg| arg.to_string_lossy().into_owned()).collect()
    }

    /// The command to spawn, for `process::spawn_engine`.
    pub(crate) fn into_command(self) -> Command {
        self.command
    }
}

#[cfg(test)]
impl Admitted {
    /// A token for `command`, as if a launch with no providers had been
    /// admitted.
    pub(crate) fn for_test(command: Command) -> Admitted {
        Self::for_test_with_view(command, LaunchView::for_test())
    }

    pub(crate) fn for_test_with_view(command: Command, view: LaunchView) -> Admitted {
        Admitted {
            command,
            launch: Arc::new(view),
            decision: Decision::admit(),
            needs: Needs::default(),
            prepared: None,
        }
    }
}

/// Admits `request`, waiting for providers up to `PROVIDER_TIMEOUT` from
/// now, and names the check that refused, for ion's log.
pub(crate) async fn admit_with_stage(
    ext: &Extensions,
    resolved: Arc<Resolved>,
    request: Request,
) -> (Verdict, RefusalStage) {
    admit_staged(ext, resolved, request, Instant::now() + PROVIDER_TIMEOUT).await
}

/// `admit_staged` without the stage.
#[cfg(test)]
pub(crate) async fn admit_by(
    ext: &Extensions,
    resolved: Arc<Resolved>,
    request: Request,
    deadline: Instant,
) -> Verdict {
    admit_staged(ext, resolved, request, deadline).await.0
}

/// Admits `request`'s launch, resolved as `resolved`, or says why it does
/// not start. In order: a provider that failed registration refuses; this
/// computer's launch policy refuses a start it does not allow, with
/// providers or without; the advisors' proposals join the launch, and one
/// ion cannot apply refuses; the final command passes ion's key check and
/// turns on nothing that is not confirmed (`option_guard`), both within
/// `PREPARE_TIMEOUT`; the admission providers decide on the final
/// launch. Providers are waited for until `deadline`, which their views
/// carry. The stage names the check that refused; it is `Admission` when
/// nothing was refused.
pub(crate) async fn admit_staged(
    ext: &Extensions,
    resolved: Arc<Resolved>,
    request: Request,
    deadline: Instant,
) -> (Verdict, RefusalStage) {
    // Registration comes first, as in check_config: the policy would call a
    // required provider that failed registration missing from the build.
    if let Some(problem) = ext.problems.first() {
        return (
            Verdict::Refused(registration_problem(problem)),
            RefusalStage::Registration,
        );
    }
    if let Some(refusal) = machine_policy::refusal(ext).await {
        return (Verdict::Refused(refusal), RefusalStage::MachinePolicy);
    }
    (
        admit_after_policy(ext, resolved, request, deadline).await,
        RefusalStage::Admission,
    )
}

/// The proposal, key-check and admission steps of `admit_staged`.
async fn admit_after_policy(
    ext: &Extensions,
    resolved: Arc<Resolved>,
    request: Request,
    deadline: Instant,
) -> Verdict {
    let Proposed {
        prepared,
        view: launch,
        ..
    } = match proposed_launch(ext, &resolved, &request, deadline).await {
        Ok(proposed) => proposed,
        Err(refusal) => return Verdict::Refused(refusal),
    };
    // The key check reads --api-key-file, which may sit on an unreachable
    // share: it runs on a blocking thread, and ion stops waiting in time.
    let config = request.config;
    let of = Arc::clone(&resolved);
    let checked = tokio::time::timeout(
        PREPARE_TIMEOUT,
        tokio::task::spawn_blocking(move || {
            let checked =
                validate_prepared_command(&config, &prepared.command, prepared.grammar.as_deref());
            let needs = needs_of_launch(&of, &prepared);
            (prepared.command, checked, needs)
        }),
    )
    .await;
    let (command, needs) = match checked {
        Ok(Ok((command, Ok(()), needs))) => (command, needs),
        Ok(Ok((_, Err(error), _))) => return Verdict::Failed(error),
        // The check ran out of time, or its thread panicked or never ran.
        Ok(Err(_)) | Err(_) => return Verdict::PrepareTimedOut,
    };
    if let Some(error) = unreadable(&needs) {
        return Verdict::Unreadable(error);
    }
    if !needs.covered(&request.confirmed) {
        return Verdict::Unconfirmed(needs);
    }
    let decision = decide(ext, Arc::clone(&launch), deadline).await;
    if decision.is_refusal() {
        return Verdict::Refused(decision);
    }
    Verdict::Admitted(Admitted {
        command,
        launch,
        decision,
        needs,
        prepared: None,
    })
}

/// What `admit_by` would decide for `request`, without starting anything:
/// the same registration, proposal and admission steps, but no key check, no
/// token and no side effects, so the UI can check a launch while it is
/// edited. Providers see `request.purpose` and are waited for until
/// `deadline`, which their views carry.
#[cfg(test)]
pub(crate) async fn check_by(
    ext: &Extensions,
    resolved: Arc<Resolved>,
    request: Request,
    deadline: Instant,
) -> Decision {
    check_detailed_by(ext, resolved, request, deadline)
        .await
        .decision
}

/// A proposal ion applied to a checked launch, as the desktop shows it.
/// ion fills it from what it applied, so no provider can add to it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct ShownProposal {
    /// The extension whose advisor proposed it.
    pub(crate) extension_id: String,
    /// The option, as the launch record shows it.
    pub(crate) option: String,
    /// The words that follow the option, redacted as the record shows them.
    pub(crate) values: Vec<String>,
    /// Why the advisor proposed it: one line of at most 300 characters.
    pub(crate) reason: String,
    /// The ion-default words it replaces; empty when it replaces none.
    pub(crate) replaces: Vec<String>,
    /// The launch field the option sets (`ctx_size`, `n_gpu_layers` or
    /// `threads`), when it sets one.
    pub(crate) field: Option<&'static str>,
}

/// What a check found: the decision, the proposals ion applied and the
/// launch the admission providers decided on, when ion got that far.
#[derive(Debug, Clone)]
pub(crate) struct Checked {
    pub(crate) decision: Decision,
    pub(crate) applied: Vec<ShownProposal>,
    pub(crate) record: Option<LaunchRecord>,
    /// What the launch turns on (`option_guard`), when the check got that far.
    pub(crate) needs: Option<Needs>,
}

impl Checked {
    /// A check that ended with `decision` before any launch was assembled.
    pub(crate) fn only(decision: Decision) -> Self {
        Checked {
            decision,
            applied: Vec::new(),
            record: None,
            needs: None,
        }
    }
}

/// `check_by`, also returning the applied proposals and the launch record.
/// Like `check_by`, it has no side effects: it starts and stops nothing.
pub(crate) async fn check_detailed_by(
    ext: &Extensions,
    resolved: Arc<Resolved>,
    request: Request,
    deadline: Instant,
) -> Checked {
    match proposed_launch(ext, &resolved, &request, deadline).await {
        Ok(Proposed {
            view,
            shown,
            prepared,
        }) => {
            let record = view.record.clone();
            let needs = tokio::task::spawn_blocking(move || needs_of_launch(&resolved, &prepared));
            Checked {
                needs: tokio::time::timeout(PREPARE_TIMEOUT, needs)
                    .await
                    .ok()
                    .and_then(Result::ok),
                decision: decide(ext, view, deadline).await,
                applied: shown,
                record: Some(record),
            }
        }
        Err(refusal) => Checked::only(refusal),
    }
}

/// `check_detailed_by`, waiting for providers up to `PROVIDER_TIMEOUT` from now.
pub(crate) async fn check_detailed(
    ext: &Extensions,
    resolved: Arc<Resolved>,
    request: Request,
) -> Checked {
    check_detailed_by(ext, resolved, request, Instant::now() + PROVIDER_TIMEOUT).await
}

/// A launch with the advisors' proposals applied.
struct Proposed {
    prepared: PreparedLaunch,
    /// What the admission providers decide on.
    view: Arc<LaunchView>,
    /// The applied proposals, as the desktop shows them.
    shown: Vec<ShownProposal>,
}

/// `proposals` as `prepared`, the launch `assemble_with` made of them, shows
/// them: the i-th `Extension` group is the i-th proposal, since an engine
/// resolves no such group itself.
fn shown_proposals(
    resolved: &Resolved,
    proposals: &[AppliedProposal],
    prepared: &PreparedLaunch,
) -> Vec<ShownProposal> {
    let groups = prepared
        .record
        .args
        .iter()
        .filter(|group| group.provenance == super::Provenance::Extension);
    proposals
        .iter()
        .zip(groups)
        .enumerate()
        .map(|(index, (proposal, group))| ShownProposal {
            extension_id: proposal.extension_id.clone(),
            option: group.words.first().cloned().unwrap_or_default(),
            values: group.words.iter().skip(1).cloned().collect(),
            reason: proposal.reason.clone(),
            replaces: prepared.replaced.get(index).cloned().unwrap_or_default(),
            field: crate::engine::launch::option_field(resolved, &proposal.option),
        })
        .collect()
}

/// `request`'s launch with the advisors' proposals applied, and the view of
/// it that the admission providers decide on; or the refusal: a provider
/// failed registration, an advisor refused, ion cannot apply a proposal,
/// or, for now, ion has no option list to check proposals against.
async fn proposed_launch(
    ext: &Extensions,
    resolved: &Arc<Resolved>,
    request: &Request,
    deadline: Instant,
) -> Result<Proposed, Decision> {
    if let Some(problem) = ext.problems.first() {
        return Err(registration_problem(problem));
    }
    let base = assemble(resolved);
    let base_view = launch_view(resolved, request, base.record.clone(), deadline);
    let (prepared, shown) = if ext.advisors.is_empty() {
        (base, Vec::new())
    } else {
        // Advisors may preview their proposals on exactly this launch.
        let advised = Arc::new(Arc::unwrap_or_clone(base_view).with_assembly(Arc::clone(resolved)));
        let proposals = propose(ext, advised, deadline).await?;
        let applied = assemble_with(resolved, &proposals).map_err(|error| {
            // The extension is not to blame for a --help that failed.
            if error.why == NO_OPTION_LIST {
                option_list_unavailable()
            } else {
                proposal_rejected(&error)
            }
        })?;
        let shown = shown_proposals(resolved, &proposals, &applied);
        (applied, shown)
    };
    crate::engine::advanced::validate_placement_inheritance(resolved, &request.config).map_err(
        |error| {
            let text = error.to_string();
            Decision::refuse(text.clone()).with_finding(super::Finding::new("engine", text))
        },
    )?;
    // A save is for any computer; the engine's files are this one's.
    if request.purpose != Purpose::Save {
        crate::engine::model_name::validate(resolved, &request.config, deadline).await?;
    }
    if request.purpose != Purpose::Save {
        crate::engine::picture_file::validate(resolved, &prepared, &request.config, deadline)
            .await?;
    }
    crate::engine::advanced::validate_placement_command(resolved, &prepared).map_err(|error| {
        let text = error.to_string();
        Decision::refuse(text.clone()).with_finding(super::Finding::new("engine", text))
    })?;
    crate::engine::thinking::validate(resolved, &prepared, &request.config).map_err(|error| {
        let text = error.to_string();
        Decision::refuse(text.clone()).with_finding(super::Finding::new("engine", text))
    })?;
    crate::engine::repeated_text::validate(
        resolved,
        &prepared,
        &request.config,
        request.purpose != Purpose::Save,
        deadline,
    )
    .await
    .map_err(|error| {
        let text = error.to_string();
        Decision::refuse(text.clone()).with_finding(super::Finding::new("engine", text))
    })?;
    crate::engine::devices::validate(resolved, &prepared, &request.config, deadline.into_std())
        .await
        .map_err(|error| {
            let text = error.to_string();
            Decision::refuse(text.clone()).with_finding(super::Finding::new("engine", text))
        })?;
    crate::engine::moe::validate(resolved, &prepared, &request.config, deadline)
        .await
        .map_err(|error| {
            let text = error.to_string();
            Decision::refuse(text.clone()).with_finding(super::Finding::new("engine", text))
        })?;
    crate::engine::context_pool::validate(resolved, &prepared, &request.config).map_err(
        |error| {
            let text = error.to_string();
            Decision::refuse(text.clone()).with_finding(super::Finding::new("engine", text))
        },
    )?;
    let view = launch_view(resolved, request, prepared.record.clone(), deadline);
    Ok(Proposed {
        prepared,
        view,
        shown,
    })
}

/// What providers see of `request`'s launch when ion would start `record`.
fn launch_view(
    resolved: &Resolved,
    request: &Request,
    record: LaunchRecord,
    deadline: Instant,
) -> Arc<LaunchView> {
    let mut view = LaunchView::new(
        resolved.engine,
        request.purpose,
        request.config.clone(),
        record,
    );
    view.grammar = resolved.grammar.clone();
    view.replacing = request.replacing.clone();
    view.settings = resolved.settings_extensions.clone();
    view.deadline = deadline.into_std();
    Arc::new(view)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    pub(crate) struct Fixed(pub(crate) &'static str, pub(crate) Decision);
    pub(crate) struct Slow(pub(crate) Duration);
    pub(crate) struct Panics;
    pub(crate) struct Quiet;
    struct Advises(&'static str, &'static str, &'static str);
    impl Provider for Fixed {
        fn extension_id(&self) -> &str {
            self.0
        }
        fn surface_version(&self) -> u32 {
            1
        }
    }
    impl Admission for Fixed {
        fn decide(&self, _: &LaunchView) -> Decision {
            self.1.clone()
        }
    }
    impl Provider for Slow {
        fn extension_id(&self) -> &str {
            "example.slow"
        }
        fn surface_version(&self) -> u32 {
            1
        }
    }
    impl Admission for Slow {
        fn decide(&self, _: &LaunchView) -> Decision {
            std::thread::sleep(self.0);
            Decision::admit()
        }
    }
    impl Provider for Panics {
        fn extension_id(&self) -> &str {
            "example.panics"
        }
        fn surface_version(&self) -> u32 {
            1
        }
    }
    impl Admission for Panics {
        fn decide(&self, _: &LaunchView) -> Decision {
            panic!("conformance: provider panic")
        }
    }
    impl Provider for Quiet {
        fn extension_id(&self) -> &str {
            "example.quiet"
        }
        fn surface_version(&self) -> u32 {
            1
        }
    }
    impl RuntimeWatch for Quiet {
        fn watch(&self, ctx: WatchContext) -> WatchEnd {
            while !ctx.wait_end(Duration::from_secs(1)) {}
            WatchEnd::ServerEnded
        }
    }
    impl Provider for Advises {
        fn extension_id(&self) -> &str {
            self.0
        }
        fn surface_version(&self) -> u32 {
            1
        }
    }
    impl LaunchAdvisor for Advises {
        fn propose(&self, _: &LaunchView) -> Vec<Proposal> {
            vec![Proposal::new(self.1, vec![self.2.into()], "example")]
        }
    }
    #[tokio::test]
    async fn providers_see_the_settings_extension_values() {
        struct Sees(Arc<std::sync::Mutex<Option<crate::launch_policy::ExtensionValues>>>);
        impl Provider for Sees {
            fn extension_id(&self) -> &str {
                "example.sees"
            }
            fn surface_version(&self) -> u32 {
                1
            }
        }
        impl Admission for Sees {
            fn decide(&self, v: &LaunchView) -> Decision {
                *self.0.lock().unwrap() = Some(v.settings.clone());
                Decision::admit()
            }
        }
        let seen = Arc::new(std::sync::Mutex::new(None));
        let mut resolved = crate::engine::launch::test_resolved();
        resolved.settings_extensions.insert(
            "example.policy".into(),
            serde_json::json!({"flavor": "plain"}),
        );
        let request = Request {
            config: LaunchView::for_test().config,
            purpose: Purpose::Check,
            replacing: None,
            confirmed: Default::default(),
        };
        check_by(
            &ext(Sees(seen.clone())),
            Arc::new(resolved),
            request,
            Instant::now() + Duration::from_secs(5),
        )
        .await;
        assert!(seen
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|s| s.contains_key("example.policy")));
    }

    pub(crate) fn ext(p: impl Admission) -> Extensions {
        Extensions::none()
            .with_admission(Arc::new(p))
            .without_machine_policy()
    }
    fn soon() -> Instant {
        Instant::now() + Duration::from_millis(200)
    }
    /// A deadline a slow runner cannot reach, for calls that must not time out.
    fn ample() -> Instant {
        Instant::now() + Duration::from_secs(5)
    }
    struct Answers(&'static str, Vec<Proposal>);
    impl Provider for Answers {
        fn extension_id(&self) -> &str {
            self.0
        }
        fn surface_version(&self) -> u32 {
            1
        }
    }
    impl LaunchAdvisor for Answers {
        fn propose(&self, _: &LaunchView) -> Vec<Proposal> {
            self.1.clone()
        }
    }
    struct Counted(Arc<std::sync::atomic::AtomicUsize>);
    impl Provider for Counted {
        fn extension_id(&self) -> &str {
            "example.counted"
        }
        fn surface_version(&self) -> u32 {
            1
        }
    }
    impl Admission for Counted {
        fn decide(&self, _: &LaunchView) -> Decision {
            self.0.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(300));
            Decision::admit()
        }
    }

    #[tokio::test]
    async fn failing_admission_providers_refuse_and_name_themselves() {
        let view = Arc::new(LaunchView::for_test());
        let deny = decide(
            &ext(Fixed("example.deny", Decision::refuse("No."))),
            view.clone(),
            ample(),
        )
        .await;
        assert_eq!(
            (deny.outcome, deny.source.as_deref()),
            (Outcome::Refuse, Some("example.deny"))
        );
        assert!(
            decide(&ext(Slow(Duration::from_secs(2))), view.clone(), soon())
                .await
                .transient
        );
        let panicked = decide(&ext(Panics), view.clone(), ample()).await;
        assert!(panicked.is_refusal() && !panicked.transient);
        assert!(decide(
            &ext(Fixed("example.bad", Decision::refuse(""))),
            view.clone(),
            ample()
        )
        .await
        .headline
        .contains("cannot read"));
        assert_eq!(
            decide(&Extensions::none(), view, ample()).await,
            Decision::admit()
        );
    }
    #[tokio::test]
    async fn a_provider_that_timed_out_is_busy_until_its_call_returns() {
        let (ext, view) = (
            ext(Slow(Duration::from_millis(300))),
            Arc::new(LaunchView::for_test()),
        );
        assert!(
            decide(
                &ext,
                view.clone(),
                Instant::now() + Duration::from_millis(50)
            )
            .await
            .transient
        );
        assert!(
            decide(&ext, view.clone(), Instant::now() + Duration::from_secs(5))
                .await
                .headline
                .contains("still busy")
        );
        let started = Instant::now(); // poll rather than sleep a fixed time, so a loaded runner cannot race the 300 ms call
        while decide(&ext, view.clone(), Instant::now() + Duration::from_secs(5))
            .await
            .outcome
            != Outcome::Admit
        {
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "still busy long after the call returned"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
    #[tokio::test]
    async fn cancelled_concurrent_calls_remain_busy_until_both_return() {
        let ext = ext(Fixed("example.blocked", Decision::admit()));
        let registered = &ext.admission[0];
        let mut waits = Vec::new();
        let mut releases = Vec::new();
        for _ in 0..2 {
            let provider = registered.clone();
            let (entered, started) = tokio::sync::oneshot::channel();
            let (release, blocked) = std::sync::mpsc::channel();
            waits.push(tokio::spawn(async move {
                call_one(
                    &provider,
                    Instant::now() + Duration::from_secs(10),
                    move |_| {
                        let _ = entered.send(());
                        blocked.recv_timeout(Duration::from_secs(5)).unwrap();
                    },
                )
                .await
            }));
            tokio::time::timeout(Duration::from_secs(2), started)
                .await
                .unwrap()
                .unwrap();
            releases.push(release);
        }
        for wait in waits {
            wait.abort();
            assert!(matches!(wait.await, Err(error) if error.is_cancelled()));
        }
        let pending = lock(&registered.stuck).clone();
        assert_eq!(pending.len(), 2);
        releases.pop().unwrap().send(()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while !pending[1].load(Ordering::Acquire) {
            assert!(Instant::now() < deadline);
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(matches!(
            call_one(registered, deadline, |_| ()).await,
            Call::Busy
        ));
        releases.pop().unwrap().send(()).unwrap();
        while !pending[0].load(Ordering::Acquire) {
            assert!(Instant::now() < deadline);
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(matches!(
            call_one(registered, deadline, |_| ()).await,
            Call::Done(())
        ));
    }
    #[tokio::test]
    async fn advisors_that_disagree_refuse() {
        let view = Arc::new(LaunchView::for_test());
        let two = |a, b| {
            Extensions::none()
                .with_advisor(Arc::new(Advises("example.a", "--parallel", a)))
                .with_advisor(Arc::new(Advises("example.b", "--parallel", b)))
        };
        assert_eq!(
            propose(&two("2", "2"), view.clone(), soon())
                .await
                .unwrap()
                .len(),
            1
        );
        assert!(propose(&two("2", "4"), view, soon())
            .await
            .unwrap_err()
            .headline
            .contains("cannot apply"));
    }
    #[tokio::test]
    async fn every_watched_admission_needs_its_own_extensions_watch() {
        struct WatchFor(&'static str);
        impl Provider for WatchFor {
            fn extension_id(&self) -> &str {
                self.0
            }
            fn surface_version(&self) -> u32 {
                1
            }
        }
        impl RuntimeWatch for WatchFor {
            fn watch(&self, _: WatchContext) -> WatchEnd {
                WatchEnd::ServerEnded
            }
        }
        let view = Arc::new(LaunchView::for_test());
        let watched = || Fixed("example.watched", Decision::admit_watched("Watched start."));
        let alone = decide(
            &ext(watched()),
            view.clone(),
            Instant::now() + Duration::from_secs(5),
        )
        .await;
        assert!(
            alone.is_refusal()
                && alone
                    .headline
                    .contains("no watch from that extension is registered")
        );
        let unrelated = ext(watched()).with_watch(Arc::new(Quiet));
        let refused = decide(
            &unrelated,
            view.clone(),
            Instant::now() + Duration::from_secs(5),
        )
        .await;
        assert!(refused.is_refusal() && refused.source.as_deref() == Some("example.watched"));
        let paired = ext(watched()).with_watch(Arc::new(WatchFor("example.watched")));
        assert_eq!(
            decide(
                &paired,
                view.clone(),
                Instant::now() + Duration::from_secs(5)
            )
            .await
            .outcome,
            Outcome::AdmitWatched
        );
        // The second watched answer would lose the strictest-decision tie.
        // Its missing watch must still refuse the entire launch.
        let two = paired.with_admission(Arc::new(Fixed(
            "example.second",
            Decision::admit_watched("Another watch."),
        )));
        let refused = decide(&two, view.clone(), Instant::now() + Duration::from_secs(5)).await;
        assert!(refused.is_refusal() && refused.source.as_deref() == Some("example.second"));
        let both = two.with_watch(Arc::new(WatchFor("example.second")));
        assert_eq!(
            decide(&both, view, Instant::now() + Duration::from_secs(5))
                .await
                .outcome,
            Outcome::AdmitWatched
        );
    }

    #[tokio::test]
    async fn advisors_admission_and_watches_get_redacted_config_without_changing_the_command() {
        use crate::engine::arguments::{split_posix, split_windows};
        use crate::launch_policy::Provenance;
        struct Sees(Arc<Mutex<Vec<(&'static str, LaunchView)>>>);
        impl Provider for Sees {
            fn extension_id(&self) -> &str {
                "example.sees"
            }
            fn surface_version(&self) -> u32 {
                1
            }
        }
        impl LaunchAdvisor for Sees {
            fn propose(&self, view: &LaunchView) -> Vec<Proposal> {
                self.0.lock().unwrap().push(("advisor", view.clone()));
                Vec::new()
            }
        }
        impl Admission for Sees {
            fn decide(&self, view: &LaunchView) -> Decision {
                self.0.lock().unwrap().push(("admission", view.clone()));
                Decision::admit_watched("Watched start.")
            }
        }
        impl RuntimeWatch for Sees {
            fn watch(&self, ctx: WatchContext) -> WatchEnd {
                self.0
                    .lock()
                    .unwrap()
                    .push(("watch", (*ctx.launch).clone()));
                WatchEnd::Stop(super::super::StopReason::new("Test complete."))
            }
        }
        let seen = Arc::new(Mutex::new(Vec::new()));
        let provider = Arc::new(Sees(seen.clone()));
        let extensions = Extensions::none()
            .without_machine_policy()
            .with_advisor(provider.clone())
            .with_admission(provider.clone())
            .with_watch(provider);
        let extra = r#"cross-secret --api-key 'launch secret' --hf-token=hf-secret --model-url https://user:pass@host.invalid/model --alias 'C:\models\two words' --chat-template 'say "hello"' --alias "it's""#;
        let mut request = start_request();
        request.config.extra_args = Some(extra.into());
        let original_config = serde_json::to_value(&request.config).unwrap();
        let mut resolved = with_grammar();
        // The first launch word is a key supplied to an option from Settings.
        resolved.groups[1].words.push("--api-key".into());
        resolved.groups[2].words = split_posix(extra).unwrap();
        let prepared = assemble(&resolved);
        let expected_args: Vec<_> = prepared
            .command
            .as_std()
            .get_args()
            .map(|word| word.to_owned())
            .collect();
        let expected_record = prepared.record;
        request.replacing = Some(ReplacedServer::new(
            3,
            Some(9),
            Some(expected_record.clone()),
        ));
        let resolved = Arc::new(resolved);
        for purpose in [Purpose::Check, Purpose::Save] {
            let mut check = request.clone();
            check.purpose = purpose;
            assert_eq!(
                check_by(
                    &extensions,
                    resolved.clone(),
                    check,
                    Instant::now() + Duration::from_secs(5)
                )
                .await
                .outcome,
                Outcome::AdmitWatched
            );
        }
        let Verdict::Admitted(admitted) = admit_by(
            &extensions,
            resolved,
            request.clone(),
            Instant::now() + Duration::from_secs(5),
        )
        .await
        else {
            panic!("expected admission")
        };
        assert_eq!(
            admitted.launch().record,
            expected_record,
            "redaction does not change launch identity"
        );
        let mut watches = super::super::watch::start_watches(
            &extensions,
            1,
            None,
            admitted.launch(),
            admitted.decision().clone(),
        )
        .unwrap();
        tokio::time::timeout(Duration::from_secs(5), watches.next_stop())
            .await
            .unwrap()
            .unwrap();
        let actual_args: Vec<_> = admitted
            .into_command()
            .as_std()
            .get_args()
            .map(|word| word.to_owned())
            .collect();
        assert_eq!(
            actual_args, expected_args,
            "execution receives the original credentials"
        );
        assert_eq!(
            serde_json::to_value(&request.config).unwrap(),
            original_config
        );
        let seen = seen.lock().unwrap();
        assert_eq!(
            seen.len(),
            7,
            "two providers for Check, Save and Start, then the watch"
        );
        for (stage, view) in seen.iter() {
            let text = format!("{view:?}");
            for secret in ["cross-secret", "launch secret", "hf-secret", "user:pass"] {
                assert!(!text.contains(secret), "{stage} exposed {secret}");
            }
            let words: Vec<_> = view
                .record
                .args
                .iter()
                .filter(|group| group.provenance == Provenance::ExtraArgsLaunch)
                .flat_map(|group| group.words.iter().cloned())
                .collect();
            let extra = view.config.extra_args.as_deref().unwrap();
            assert_eq!(split_posix(extra).unwrap(), words);
            assert_eq!(split_windows(extra).unwrap(), words);
            assert!(words.iter().any(|word| word == r"C:\models\two words"));
            assert!(words.iter().any(|word| word == "it's"));
        }
    }
    #[tokio::test]
    async fn only_an_admitting_pipeline_returns_a_token() {
        let resolved = Arc::new(crate::engine::launch::test_resolved());
        let request = || Request {
            config: LaunchView::for_test().config,
            purpose: Purpose::Start,
            replacing: None,
            confirmed: Default::default(),
        };
        let by = || Instant::now() + Duration::from_millis(200);
        for ext in [
            ext(Fixed("example.deny", Decision::refuse("No."))),
            ext(Panics),
            ext(Fixed("example.bad", Decision::refuse(""))),
            ext(Slow(Duration::from_secs(2))),
            ext(Fixed("example.bad", Decision::admit_watched(""))).with_watch(Arc::new(Quiet)),
        ] {
            let (verdict, stage) = admit_staged(&ext, resolved.clone(), request(), by()).await;
            assert!(matches!(verdict, Verdict::Refused(_)));
            assert!(matches!(stage, RefusalStage::Admission), "{stage:?}");
        }
        let Verdict::Admitted(admitted) = admit_by(
            &Extensions::none().without_machine_policy(),
            resolved,
            request(),
            by(),
        )
        .await
        else {
            panic!("expected a token")
        };
        assert!(
            admitted.decision() == &Decision::admit()
                && admitted
                    .launch()
                    .record
                    .argv()
                    .iter()
                    .any(|w| w == "--model")
        );
    }
    #[tokio::test]
    async fn control_characters_and_long_options_refuse_with_a_readable_decision() {
        let view = Arc::new(LaunchView::for_test());
        let one = |proposal: Proposal| {
            Extensions::none().with_advisor(Arc::new(Answers("example.a", vec![proposal])))
        };
        // a line break in a reason would split ion's log line and could forge one
        let reason = propose(
            &one(Proposal::new(
                "--parallel",
                vec!["2".into()],
                "two\n[ion] Started",
            )),
            view.clone(),
            soon(),
        )
        .await
        .unwrap_err();
        assert!(
            reason.findings[0].text.contains("the reason") && reason.validate().is_ok(),
            "{reason:?}"
        );
        let long = propose(
            &one(Proposal::new(
                format!("--{}", "x".repeat(500)),
                Vec::new(),
                "example",
            )),
            view.clone(),
            soon(),
        )
        .await
        .unwrap_err();
        let shown = long.findings[0].value.clone().unwrap_or_default();
        assert!(
            long.validate().is_ok()
                && shown.starts_with("\"--x")
                && shown.ends_with('…')
                && shown.chars().count() == 65,
            "{long:?}"
        );
        let control = propose(
            &one(Proposal::new("--para\u{1b}llel", Vec::new(), "example")),
            view.clone(),
            soon(),
        )
        .await
        .unwrap_err();
        assert!(
            control.validate().is_ok()
                && control.findings[0].value.as_deref() == Some("\"--para\\u{1b}llel\""),
            "{control:?}"
        );
        // A line break is whitespace too: the option is shown up to it.
        let line = propose(
            &one(Proposal::new("--para\nllel", Vec::new(), "example")),
            view.clone(),
            soon(),
        )
        .await
        .unwrap_err();
        assert!(
            line.validate().is_ok() && line.findings[0].value.as_deref() == Some("--para…"),
            "{line:?}"
        );
        // A format or line separator character refuses like a control character.
        let mut accepted = Vec::new();
        for (proposal, part, shown) in [
            (
                Proposal::new("--parallel", vec!["2".into()], "two\u{2028}[ion] Started"),
                "the reason",
                None,
            ),
            (
                Proposal::new("--para\u{202e}llel", Vec::new(), "example"),
                "the option",
                Some("\"--para\\u{202e}llel\""),
            ),
        ] {
            match propose(&one(proposal), view.clone(), soon()).await {
                Err(d)
                    if d.validate().is_ok()
                        && d.findings[0].text.contains(part)
                        && (shown.is_none() || d.findings[0].value.as_deref() == shown) => {}
                other => accepted.push(format!("{other:?}")),
            }
        }
        assert!(accepted.is_empty(), "{accepted:#?}");
        // a value may span lines, as a chat template does
        assert!(propose(
            &one(Proposal::new(
                "--chat-template",
                vec!["{{ a }}\n{{ b }}".into()],
                "example"
            )),
            view,
            soon()
        )
        .await
        .is_ok());
    }
    #[tokio::test]
    async fn more_than_32_proposals_in_all_refuse() {
        let view = Arc::new(LaunchView::for_test());
        let options = |range: std::ops::Range<usize>| {
            range
                .map(|i| Proposal::new(format!("--example-{i}"), vec!["1".into()], "example"))
                .collect::<Vec<_>>()
        };
        let both = |a, b| {
            Extensions::none()
                .with_advisor(Arc::new(Answers("example.a", a)))
                .with_advisor(Arc::new(Answers("example.b", b)))
        };
        assert_eq!(
            propose(&both(options(0..32), options(0..32)), view.clone(), soon())
                .await
                .unwrap()
                .len(),
            32,
            "equal proposals count once"
        );
        let refusal = propose(&both(options(0..32), options(16..48)), view, soon())
            .await
            .unwrap_err();
        assert_eq!(
            (
                refusal.findings[0].text.as_str(),
                refusal.findings[0].value.as_deref()
            ),
            ("more than 32 proposals (example.b).", Some("--example-32"))
        );
    }
    #[tokio::test]
    async fn a_passed_deadline_calls_no_provider_and_leaves_it_free() {
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (ext, view) = (
            ext(Counted(calls.clone())),
            Arc::new(LaunchView::for_test()),
        );
        let late = call_each(&ext.admission, Instant::now(), {
            let view = view.clone();
            move |p| p.decide(&view)
        })
        .await;
        assert!(matches!(late[..], [(_, Call::DeadlineElapsed)]));
        let refused = decide(&ext, view.clone(), Instant::now()).await;
        assert!(refused.is_refusal() && refused.transient && refused.validate().is_ok());
        assert!(refused.findings[0].text.contains("was not called"));
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        let fresh = call_each(
            &ext.admission,
            Instant::now() + Duration::from_secs(5),
            move |p| p.decide(&view),
        )
        .await;
        assert!(
            matches!(fresh[..], [(_, Call::Done(_))]),
            "a passed deadline must not leave the provider busy"
        );
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "a passed deadline calls no provider"
        );
    }

    #[tokio::test]
    async fn cancelled_tasks_are_not_classified_as_provider_panics() {
        let cancelled = tokio::spawn(std::future::pending::<()>());
        cancelled.abort();
        assert!(matches!(joined(cancelled.await), Call::Cancelled));
        let panicked = tokio::spawn(async { panic!("synthetic provider panic") });
        assert!(matches!(joined(panicked.await), Call::<()>::Panicked));
        assert!(matches!(joined(Ok(7)), Call::Done(7)));
        let interrupted = provider_cancelled("example.cancelled");
        assert!(
            interrupted.is_refusal() && !interrupted.transient && interrupted.validate().is_ok()
        );
        assert_ne!(
            interrupted.headline,
            provider_failed("example.cancelled").headline
        );
    }

    #[tokio::test]
    async fn machine_policy_then_proposal_failure_prevent_later_checks_and_tokens() {
        struct Stage(Arc<Mutex<Vec<&'static str>>>);
        impl Provider for Stage {
            fn extension_id(&self) -> &str {
                "example.stage"
            }
            fn surface_version(&self) -> u32 {
                1
            }
        }
        impl LaunchAdvisor for Stage {
            fn propose(&self, _: &LaunchView) -> Vec<Proposal> {
                self.0.lock().unwrap().push("advisor");
                vec![Proposal::new(
                    "--host",
                    vec!["127.0.0.1".into()],
                    "ion owns the host",
                )]
            }
        }
        impl Admission for Stage {
            fn decide(&self, _: &LaunchView) -> Decision {
                self.0.lock().unwrap().push("admission");
                Decision::admit()
            }
        }
        fn machine_refuses(_: &std::collections::BTreeSet<String>) -> Option<Decision> {
            Some(Decision::refuse("Synthetic machine policy refusal."))
        }
        let seen = Arc::new(Mutex::new(Vec::new()));
        let provider = Arc::new(Stage(seen.clone()));
        let mut ext = Extensions::none()
            .with_advisor(provider.clone())
            .with_admission(provider);
        ext.machine_policy = Some(machine_refuses);
        // With no key, this command would fail the later authentication check.
        let mut resolved = with_grammar();
        resolved.key = crate::engine::launch::KeyPlan::None;
        resolved.groups[0].words[3] = "0.0.0.0".into();
        resolved.groups[2].words = vec!["--alias".into(), "example".into()];
        let resolved = Arc::new(resolved);
        let mut request = start_request();
        request.config.host = "0.0.0.0".into();
        let (verdict, stage) = admit_staged(
            &ext,
            resolved.clone(),
            request.clone(),
            Instant::now() + Duration::from_secs(5),
        )
        .await;
        assert!(
            matches!(verdict, Verdict::Refused(d) if d.headline == "Synthetic machine policy refusal.")
        );
        assert!(matches!(stage, RefusalStage::MachinePolicy), "{stage:?}");
        assert!(
            seen.lock().unwrap().is_empty(),
            "machine policy must run before providers"
        );
        let (verdict, stage) = admit_staged(
            &ext.without_machine_policy(),
            resolved,
            request,
            Instant::now() + Duration::from_secs(5),
        )
        .await;
        assert!(
            matches!(verdict, Verdict::Refused(d) if d.headline.contains("cannot apply")),
            "proposal rejection must precede authentication and token issuance"
        );
        assert!(matches!(stage, RefusalStage::Admission), "{stage:?}");
        assert_eq!(*seen.lock().unwrap(), ["advisor"]);
    }

    type Seen = Arc<std::sync::Mutex<Option<(Purpose, Option<u64>)>>>;
    struct Recorder(Seen);
    impl Provider for Recorder {
        fn extension_id(&self) -> &str {
            "example.recorder"
        }
        fn surface_version(&self) -> u32 {
            1
        }
    }
    impl Admission for Recorder {
        fn decide(&self, v: &LaunchView) -> Decision {
            *self.0.lock().unwrap() = Some((v.purpose, v.replacing.as_ref().map(|r| r.server_id)));
            Decision::admit()
        }
    }
    #[tokio::test]
    async fn checks_never_build_a_token_and_tell_providers_why() {
        let seen = Arc::new(std::sync::Mutex::new(None));
        let request = Request {
            config: LaunchView::for_test().config,
            purpose: Purpose::Check,
            replacing: Some(ReplacedServer::new(3, Some(9), None)),
            confirmed: Default::default(),
        };
        let d = check_by(
            &ext(Recorder(seen.clone())),
            Arc::new(crate::engine::launch::test_resolved()),
            request,
            Instant::now() + Duration::from_secs(5),
        )
        .await;
        assert_eq!(
            (d.outcome, *seen.lock().unwrap()),
            (Outcome::Admit, Some((Purpose::Check, Some(3))))
        );
    }

    fn with_grammar() -> Resolved {
        let mut resolved = crate::engine::launch::test_resolved();
        resolved.grammar = crate::engine::option_grammar::OptionGrammar::from_help(include_str!(
            "../engine/fixtures/llama-server-help-master.txt"
        ))
        .map(Arc::new);
        resolved
    }
    fn start_request() -> Request {
        Request {
            config: LaunchView::for_test().config,
            purpose: Purpose::Start,
            replacing: None,
            confirmed: Default::default(),
        }
    }

    /// An option an extension adds passes the same question as the user's own:
    /// the admission providers are not asked before the answer.
    #[tokio::test]
    async fn an_option_an_extension_adds_does_not_slip_past_the_question() {
        let decided = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let extensions = Extensions::none()
            .without_machine_policy()
            .with_advisor(Arc::new(Advises("example.a", "--media-path", "/pictures")))
            .with_admission(Arc::new(Counted(decided.clone())));
        let by = || Instant::now() + Duration::from_secs(5);
        let mut request = start_request();
        let resolved = Arc::new(with_grammar());
        let start = |request| admit_by(&extensions, resolved.clone(), request, by());
        let Verdict::Unconfirmed(needs) = start(request.clone()).await else {
            panic!("started without the answer")
        };
        assert_eq!(needs.names(), ["--media-path"]);
        assert_eq!(needs.options[0].place, "a launch policy extension");
        assert_eq!(decided.load(Ordering::SeqCst), 0);
        // A check says what a start would ask about.
        request.purpose = Purpose::Check;
        let checked = check_detailed_by(&extensions, resolved.clone(), request.clone(), by()).await;
        assert_eq!(checked.needs.as_ref(), Some(&needs));
        assert!(!checked.decision.is_refusal());
        request.purpose = Purpose::Start;
        request.confirmed = needs.grants.clone();
        let Verdict::Admitted(admitted) = start(request).await else {
            panic!("the answer was not taken")
        };
        assert_eq!(admitted.needs(), &needs);
    }

    /// A file the launch depends on that ion cannot read is an error, not a
    /// question, whatever was confirmed.
    #[tokio::test]
    async fn a_launch_ion_cannot_judge_does_not_start() {
        let mut resolved = with_grammar();
        let missing = std::env::temp_dir()
            .join("ion-no-such-folder")
            .join("mcp.json");
        resolved.groups[2].words = vec![
            "--mcp-servers-config".into(),
            missing.to_string_lossy().into_owned(),
        ];
        let verdict = admit_by(
            &Extensions::none().without_machine_policy(),
            Arc::new(resolved),
            start_request(),
            Instant::now() + Duration::from_secs(5),
        )
        .await;
        let Verdict::Unreadable(error) = verdict else {
            panic!("expected an error")
        };
        assert!(error.detail().contains("--mcp-servers-config"), "{error}");
    }

    /// An advisor and admission provider at a surface version that previews
    /// its proposals, then records the launch admission sees.
    struct Previews(
        u32,
        Vec<Proposal>,
        Mutex<Option<Result<LaunchRecord, crate::launch_policy::PreviewError>>>,
        Mutex<Option<LaunchRecord>>,
    );
    impl Provider for Previews {
        fn extension_id(&self) -> &str {
            "example.preview"
        }
        fn surface_version(&self) -> u32 {
            self.0
        }
    }
    impl LaunchAdvisor for Previews {
        fn propose(&self, view: &LaunchView) -> Vec<Proposal> {
            *self.2.lock().unwrap() = Some(view.preview(self, &self.1));
            self.1.clone()
        }
    }
    impl Admission for Previews {
        fn decide(&self, view: &LaunchView) -> Decision {
            *self.3.lock().unwrap() = Some(view.record.clone());
            Decision::admit()
        }
    }
    fn ion_default_context() -> Arc<Resolved> {
        let mut resolved = with_grammar();
        resolved.groups[1].provenance = crate::launch_policy::Provenance::IonDefault;
        resolved
            .inherited
            .retain(|(name, _)| name != "LLAMA_ARG_CTX_SIZE");
        Arc::new(resolved)
    }

    #[tokio::test]
    async fn an_advisors_preview_is_the_launch_admission_then_sees() {
        let proposals = vec![
            Proposal::new("--ctx-size", vec!["4096".into()], "example"),
            Proposal::new("--parallel", vec!["2".into()], "example"),
        ];
        for version in [2, 3, 4] {
            let provider = Arc::new(Previews(
                version,
                proposals.clone(),
                Mutex::new(None),
                Mutex::new(None),
            ));
            let extensions = Extensions::none()
                .without_machine_policy()
                .with_advisor(provider.clone())
                .with_admission(provider.clone());
            let decision = check_by(
                &extensions,
                ion_default_context(),
                start_request(),
                Instant::now() + Duration::from_secs(5),
            )
            .await;
            let preview = provider
                .2
                .lock()
                .unwrap()
                .take()
                .expect("the advisor previewed");
            let seen = provider.3.lock().unwrap().take();
            if version == 2 {
                let error = preview.unwrap_err();
                assert_eq!(
                    (error.option.as_str(), error.why.as_str()),
                    ("--ctx-size", "already set by this launch")
                );
                assert!(
                    decision.is_refusal()
                        && decision.findings[0]
                            .text
                            .starts_with("already set by this launch"),
                    "{decision:?}"
                );
                assert!(
                    seen.is_none(),
                    "a refused proposal reaches no admission provider"
                );
            } else {
                assert_eq!(decision.outcome, Outcome::Admit, "{decision:?}");
                let preview = preview.unwrap();
                assert_eq!(
                    Some(&preview),
                    seen.as_ref(),
                    "the preview is the launch ion assembled"
                );
                assert!(preview
                    .args
                    .iter()
                    .all(|group| group.provenance != crate::launch_policy::Provenance::IonDefault));
            }
        }
    }

    #[tokio::test]
    async fn an_older_advisors_preview_describes_ion_defaults_as_admission_at_its_version_sees_them(
    ) {
        use crate::launch_policy::Provenance;
        let proposals = vec![Proposal::new("--parallel", vec!["2".into()], "example")];
        for (version, context) in [
            (2, Provenance::Settings),
            (3, Provenance::IonDefault),
            (4, Provenance::IonDefault),
        ] {
            let provider = Arc::new(Previews(
                version,
                proposals.clone(),
                Mutex::new(None),
                Mutex::new(None),
            ));
            let extensions = Extensions::none()
                .without_machine_policy()
                .with_advisor(provider.clone())
                .with_admission(provider.clone());
            let decision = check_by(
                &extensions,
                ion_default_context(),
                start_request(),
                Instant::now() + Duration::from_secs(5),
            )
            .await;
            assert_eq!(decision.outcome, Outcome::Admit, "{decision:?}");
            let preview = provider.2.lock().unwrap().take().unwrap().unwrap();
            assert_eq!(
                Some(&preview),
                provider.3.lock().unwrap().as_ref(),
                "version {version}"
            );
            assert_eq!(preview.args[1].provenance, context, "version {version}");
        }
    }

    /// An advisor, admission provider and watch at a surface version that
    /// records each view it is given.
    struct SeesAt(u32, Arc<Mutex<Vec<(&'static str, LaunchView)>>>);
    impl Provider for SeesAt {
        fn extension_id(&self) -> &str {
            "example.sees"
        }
        fn surface_version(&self) -> u32 {
            self.0
        }
    }
    impl LaunchAdvisor for SeesAt {
        fn propose(&self, view: &LaunchView) -> Vec<Proposal> {
            self.1.lock().unwrap().push(("advisor", view.clone()));
            Vec::new()
        }
    }
    impl Admission for SeesAt {
        fn decide(&self, view: &LaunchView) -> Decision {
            self.1.lock().unwrap().push(("admission", view.clone()));
            Decision::admit_watched("Watched start.")
        }
    }
    impl RuntimeWatch for SeesAt {
        fn watch(&self, ctx: WatchContext) -> WatchEnd {
            self.1
                .lock()
                .unwrap()
                .push(("watch", (*ctx.launch).clone()));
            WatchEnd::Stop(super::super::StopReason::new("Test complete."))
        }
    }

    #[tokio::test]
    async fn providers_before_version_3_see_ion_defaults_as_settings() {
        use crate::launch_policy::Provenance;
        let resolved = ion_default_context();
        let record = assemble(&resolved).record;
        let mut as_settings = record.clone();
        assert!(as_settings.ion_defaults_as_settings());
        let mut request = start_request();
        request.replacing = Some(ReplacedServer::new(3, Some(9), Some(record.clone())));
        for (version, expected) in [
            (1, &as_settings),
            (2, &as_settings),
            (3, &record),
            (4, &record),
        ] {
            let seen = Arc::new(Mutex::new(Vec::new()));
            let provider = Arc::new(SeesAt(version, seen.clone()));
            let extensions = Extensions::none()
                .without_machine_policy()
                .with_advisor(provider.clone())
                .with_admission(provider.clone())
                .with_watch(provider);
            let Verdict::Admitted(admitted) = admit_by(
                &extensions,
                resolved.clone(),
                request.clone(),
                Instant::now() + Duration::from_secs(5),
            )
            .await
            else {
                panic!("expected admission")
            };
            assert_eq!(
                admitted.launch().record,
                record,
                "ion keeps the record it assembled"
            );
            let mut watches = super::super::watch::start_watches(
                &extensions,
                1,
                None,
                admitted.launch(),
                admitted.decision().clone(),
            )
            .unwrap();
            tokio::time::timeout(Duration::from_secs(5), watches.next_stop())
                .await
                .unwrap()
                .unwrap();
            let seen = seen.lock().unwrap();
            assert_eq!(
                seen.iter().map(|(stage, _)| *stage).collect::<Vec<_>>(),
                ["advisor", "admission", "watch"]
            );
            for (stage, view) in seen.iter() {
                assert_eq!(&view.record, expected, "{stage} at version {version}");
                assert_eq!(
                    view.replacing
                        .as_ref()
                        .and_then(|server| server.record.as_ref()),
                    Some(expected),
                    "{stage} at version {version}"
                );
            }
        }
        // A view with no ion default is shared, not copied, at every version.
        let plain = Arc::new(LaunchView::for_test());
        for version in [1, 2, 3, 4] {
            assert!(Arc::ptr_eq(
                &LaunchView::for_surface(&plain, version),
                &plain
            ));
        }
        assert_eq!(
            as_settings
                .args
                .iter()
                .filter(|group| group.provenance == Provenance::Settings)
                .count(),
            record
                .args
                .iter()
                .filter(|group| matches!(
                    group.provenance,
                    Provenance::Settings | Provenance::IonDefault
                ))
                .count()
        );
    }

    /// An advisor at a surface version that proposes `--ctx-size 4096`.
    struct ContextAt(&'static str, u32);
    impl Provider for ContextAt {
        fn extension_id(&self) -> &str {
            self.0
        }
        fn surface_version(&self) -> u32 {
            self.1
        }
    }
    impl LaunchAdvisor for ContextAt {
        fn propose(&self, _: &LaunchView) -> Vec<Proposal> {
            vec![Proposal::new("--ctx-size", vec!["4096".into()], "example")]
        }
    }

    #[tokio::test]
    async fn equal_proposals_are_held_to_the_lowest_version_in_any_order() {
        let check = |advisors: &[(&'static str, u32)]| {
            let extensions = advisors.iter().fold(
                Extensions::none().without_machine_policy(),
                |ext, &(id, version)| ext.with_advisor(Arc::new(ContextAt(id, version))),
            );
            async move {
                check_by(
                    &extensions,
                    ion_default_context(),
                    start_request(),
                    Instant::now() + Duration::from_secs(5),
                )
                .await
            }
        };
        for order in [
            [("example.new", 3), ("example.old", 2)],
            [("example.old", 2), ("example.new", 3)],
            [("example.new", 4), ("example.old", 2)],
            [("example.old", 2), ("example.new", 4)],
        ] {
            let decision = check(&order).await;
            assert!(decision.is_refusal(), "{order:?}: {decision:?}");
            assert_eq!(
                decision.findings[0].text, "already set by this launch (example.old).",
                "{order:?}"
            );
        }
        assert_eq!(
            check(&[("example.a", 3), ("example.b", 3)]).await.outcome,
            Outcome::Admit
        );
        assert_eq!(
            check(&[("example.a", 4), ("example.b", 3)]).await.outcome,
            Outcome::Admit
        );
        // Of equal proposals at one version the first is kept, as before.
        let applied = |id, version| {
            answer(
                id,
                version,
                vec![Proposal::new("--parallel", vec!["2".into()], "example")],
            )
            .unwrap()
        };
        // Advisors that share a rule (1 and 2) keep first-wins order.
        for (versions, kept) in [
            ([3, 3], "example.a"),
            ([2, 2], "example.a"),
            ([3, 2], "example.b"),
            ([2, 3], "example.a"),
            ([2, 1], "example.a"),
            ([1, 2], "example.a"),
            ([3, 1], "example.b"),
            ([4, 4], "example.a"),
            ([3, 4], "example.a"),
            ([4, 3], "example.a"),
            ([4, 2], "example.b"),
            ([2, 4], "example.a"),
            ([4, 1], "example.b"),
        ] {
            let merged = merged(
                [
                    applied("example.a", versions[0]),
                    applied("example.b", versions[1]),
                ]
                .concat(),
            )
            .unwrap();
            assert_eq!(
                merged
                    .iter()
                    .map(|p| p.extension_id.as_str())
                    .collect::<Vec<_>>(),
                [kept],
                "{versions:?}"
            );
        }
    }

    #[test]
    fn a_preview_checks_the_answer_as_ion_does_and_changes_nothing() {
        let resolved = ion_default_context();
        let mut view = LaunchView::new(
            "llamacpp",
            Purpose::Check,
            LaunchView::for_test().config,
            assemble(&resolved).record,
        );
        view.grammar = resolved.grammar.clone();
        let before = view.record.clone();
        let at = |version| Previews(version, Vec::new(), Mutex::new(None), Mutex::new(None));
        let why = |version, proposals: &[Proposal]| {
            view.preview(&at(version), proposals).unwrap_err().why
        };
        let p =
            |option: &str, value: &str| Proposal::new(option, vec![value.to_string()], "example");
        assert_eq!(
            why(3, &[p("--parallel", "2"), p("--parallel", "4")]),
            CONFLICT
        );
        assert_eq!(
            why(3, &[Proposal::new("--para\nllel", Vec::new(), "example")])
                .split(' ')
                .next(),
            Some("the")
        );
        assert_eq!(why(3, &vec![p("--parallel", "2"); 33]), TOO_MANY);
        assert_eq!(
            why(2, &[p("--ctx-size", "4096")]),
            "already set by this launch"
        );
        let record = view
            .preview(
                &at(3),
                &[
                    p("--ctx-size", "4096"),
                    p("--parallel", "2"),
                    p("--parallel", "2"),
                ],
            )
            .unwrap();
        let applied = answer(
            "example.preview",
            3,
            vec![p("--ctx-size", "4096"), p("--parallel", "2")],
        )
        .unwrap();
        assert_eq!(record, assemble_with(&resolved, &applied).unwrap().record);
        assert_eq!(
            view.preview(&at(3), &[]).unwrap(),
            before,
            "no proposals: the launch as it is"
        );
        assert_eq!(view.record, before);
    }
    #[tokio::test]
    async fn a_missing_option_list_refuses_for_now_without_blaming_the_extension() {
        let advised = || {
            Extensions::none()
                .with_advisor(Arc::new(Advises("example.a", "--parallel", "2")))
                .without_machine_policy()
        };
        let resolved = Arc::new(crate::engine::launch::test_resolved());
        assert!(resolved.grammar.is_none());
        let checked = check_by(
            &advised(),
            resolved.clone(),
            start_request(),
            Instant::now() + Duration::from_secs(5),
        )
        .await;
        let Verdict::Refused(started) = admit_by(
            &advised(),
            resolved,
            start_request(),
            Instant::now() + Duration::from_secs(5),
        )
        .await
        else {
            panic!("expected a refusal")
        };
        for d in [checked, started] {
            assert!(
                d.is_refusal() && d.transient && d.validate().is_ok(),
                "{d:?}"
            );
            assert_ne!(
                d.headline,
                proposals_conflict("--parallel").headline,
                "the extension's proposal is not to blame"
            );
            assert!(
                d.headline.contains("option list") && d.source.is_none(),
                "{d:?}"
            );
        }
    }
    #[tokio::test]
    async fn a_proposal_option_with_a_space_shows_no_value() {
        let one = |option: &str| {
            Extensions::none().with_advisor(Arc::new(Answers(
                "example.a",
                vec![Proposal::new(option, Vec::new(), "example")],
            )))
        };
        for option in ["--api-key sk-example", "--api-key\tsk-example"] {
            let d = check_by(
                &one(option),
                Arc::new(with_grammar()),
                start_request(),
                Instant::now() + Duration::from_secs(5),
            )
            .await;
            let json = serde_json::to_string(&d).unwrap();
            assert!(
                d.is_refusal() && !json.contains("sk-example") && d.validate().is_ok(),
                "{json}"
            );
            assert_eq!(
                d.findings[0].value.as_deref(),
                Some("--api-key…"),
                "{option:?}"
            );
        }
    }
    #[tokio::test]
    async fn ion_names_the_provider_without_checking_the_source_it_gave() {
        let refusal = Decision {
            source: Some("x".repeat(300)),
            ..Decision::refuse("No.")
        };
        let d = decide(
            &ext(Fixed("example.deny", refusal)),
            Arc::new(LaunchView::for_test()),
            Instant::now() + Duration::from_secs(5),
        )
        .await;
        assert_eq!(
            (d.headline.as_str(), d.source.as_deref()),
            ("No.", Some("example.deny"))
        );
    }
    #[tokio::test]
    async fn the_key_check_runs_on_the_final_command_before_any_provider_decides() {
        let mut resolved = crate::engine::launch::test_resolved();
        resolved.groups[0].words[3] = "0.0.0.0".into();
        resolved.groups[2].words = ["--alias", "x"].map(String::from).into();
        resolved.key = crate::engine::launch::KeyPlan::None;
        let mut request = start_request();
        request.config.host = "0.0.0.0".into();
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let verdict = admit_by(
            &ext(Counted(calls.clone())),
            Arc::new(resolved),
            request,
            Instant::now() + Duration::from_secs(5),
        )
        .await;
        assert!(
            matches!(verdict, Verdict::Failed(_)),
            "a remote launch with no key fails the key check"
        );
        assert_eq!(
            calls.load(Ordering::SeqCst),
            0,
            "no admission provider is asked about it"
        );
    }
    struct SeesArgv(Arc<std::sync::Mutex<Vec<String>>>);
    impl Provider for SeesArgv {
        fn extension_id(&self) -> &str {
            "example.sees"
        }
        fn surface_version(&self) -> u32 {
            1
        }
    }
    impl Admission for SeesArgv {
        fn decide(&self, v: &LaunchView) -> Decision {
            *self.0.lock().unwrap() = v.record.argv();
            Decision::admit()
        }
    }
    #[tokio::test]
    async fn admission_decides_on_the_launch_with_the_proposals() {
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let ext = Extensions::none()
            .with_advisor(Arc::new(Advises("example.a", "--parallel", "2")))
            .with_admission(Arc::new(SeesArgv(seen.clone())))
            .without_machine_policy();
        let Verdict::Admitted(admitted) = admit_by(
            &ext,
            Arc::new(with_grammar()),
            start_request(),
            Instant::now() + Duration::from_secs(5),
        )
        .await
        else {
            panic!("expected a token")
        };
        assert!(
            seen.lock().unwrap().iter().any(|w| w == "--parallel"),
            "the admission view holds the proposal"
        );
        assert!(admitted
            .launch()
            .record
            .argv()
            .iter()
            .any(|w| w == "--parallel"));
        assert!(
            admitted
                .into_command()
                .as_std()
                .get_args()
                .any(|w| w == "--parallel"),
            "the command holds the proposal"
        );
    }
    impl LaunchAdvisor for Panics {
        fn propose(&self, _: &LaunchView) -> Vec<Proposal> {
            panic!("conformance: advisor panic")
        }
    }
    struct Blocks(std::sync::Mutex<std::sync::mpsc::Receiver<()>>);
    impl Provider for Blocks {
        fn extension_id(&self) -> &str {
            "example.blocks"
        }
        fn surface_version(&self) -> u32 {
            1
        }
    }
    impl LaunchAdvisor for Blocks {
        fn propose(&self, _: &LaunchView) -> Vec<Proposal> {
            let _ = self.0.lock().unwrap().recv();
            Vec::new()
        }
    }
    #[tokio::test]
    async fn an_advisor_that_fails_refuses_and_names_itself() {
        let view = Arc::new(LaunchView::for_test());
        let failed = propose(
            &Extensions::none().with_advisor(Arc::new(Panics)),
            view.clone(),
            ample(),
        )
        .await
        .unwrap_err();
        assert_eq!(
            (failed.headline.as_str(), failed.source.as_deref()),
            (
                provider_failed("example.panics").headline.as_str(),
                Some("example.panics")
            )
        );
        assert!(!failed.transient);
        let (release, blocked) = std::sync::mpsc::channel();
        let ext = Extensions::none().with_advisor(Arc::new(Blocks(std::sync::Mutex::new(blocked))));
        let late = propose(
            &ext,
            view.clone(),
            Instant::now() + Duration::from_millis(50),
        )
        .await
        .unwrap_err();
        assert_eq!(
            (late.headline.as_str(), late.source.as_deref()),
            (
                provider_timed_out("example.blocks").headline.as_str(),
                Some("example.blocks")
            )
        );
        assert!(late.transient);
        let busy = propose(&ext, view, Instant::now() + Duration::from_secs(5))
            .await
            .unwrap_err();
        assert_eq!(
            (busy.headline.as_str(), busy.source.as_deref()),
            (
                provider_busy("example.blocks").headline.as_str(),
                Some("example.blocks")
            )
        );
        assert!(busy.headline.contains("still busy") && busy.transient);
        release.send(()).unwrap();
    }
    #[tokio::test]
    async fn every_decision_is_validated_not_only_refusals() {
        let view = Arc::new(LaunchView::for_test());
        let watched =
            ext(Fixed("example.bad", Decision::admit_watched(""))).with_watch(Arc::new(Quiet));
        let transient: Decision =
            serde_json::from_value(serde_json::json!({"outcome": "admit", "transient": true}))
                .unwrap();
        for ext in [watched, ext(Fixed("example.bad", transient))] {
            let d = decide(&ext, view.clone(), Instant::now() + Duration::from_secs(5)).await;
            assert!(
                d.is_refusal()
                    && d.headline.contains("cannot read")
                    && d.source.as_deref() == Some("example.bad"),
                "{d:?}"
            );
        }
    }

    /// An admission provider whose recheck token is `token`; while `gate`
    /// holds a receiver, each token call waits for a message on it first.
    struct Tokens {
        id: &'static str,
        token: Arc<Mutex<Option<u64>>>,
        gate: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
        calls: Arc<std::sync::atomic::AtomicUsize>,
    }
    impl Tokens {
        fn new(id: &'static str, token: Option<u64>) -> Self {
            Tokens {
                id,
                token: Arc::new(Mutex::new(token)),
                gate: Mutex::new(None),
                calls: Arc::default(),
            }
        }
    }
    impl Provider for Tokens {
        fn extension_id(&self) -> &str {
            self.id
        }
        fn surface_version(&self) -> u32 {
            3
        }
    }
    impl Admission for Tokens {
        fn decide(&self, _: &LaunchView) -> Decision {
            Decision::admit()
        }
        fn recheck_token(&self) -> Option<u64> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if let Some(gate) = self.gate.lock().unwrap().as_ref() {
                let _ = gate.recv_timeout(Duration::from_secs(5));
            }
            *self.token.lock().unwrap()
        }
    }

    #[tokio::test]
    async fn polling_stops_only_when_every_admission_provider_answers_no_token() {
        let soon = || Instant::now() + TOKEN_TIMEOUT;
        assert_eq!(
            recheck(&Extensions::none(), soon()).await,
            Recheck {
                key: String::new(),
                poll: false
            }
        );
        // The default answers None: free of tokens, the desktop asks once.
        let plain = ext(Fixed("example.plain", Decision::admit()));
        assert!(!recheck(&plain, soon()).await.poll);
        let one = Tokens::new("example.tokens", Some(1));
        let token = one.token.clone();
        let mixed = plain.with_admission(Arc::new(one));
        assert!(
            recheck(&mixed, soon()).await.poll,
            "one provider with a token keeps the poll going"
        );
        *token.lock().unwrap() = None;
        assert!(
            !recheck(&mixed, soon()).await.poll,
            "it stops once every answer is None"
        );
    }

    #[tokio::test]
    async fn the_recheck_key_moves_only_when_a_token_changes() {
        let provider = Tokens::new("example.tokens", Some(41));
        let token = provider.token.clone();
        let ext = ext(provider);
        let key = || async { recheck(&ext, Instant::now() + TOKEN_TIMEOUT).await.key };
        let first = key().await;
        assert_eq!(first, "example.tokens=41");
        assert_eq!(key().await, first, "the same token keeps the key");
        *token.lock().unwrap() = Some(42);
        let moved = key().await;
        assert_ne!(moved, first, "a new token moves the key");
        assert_eq!(key().await, moved);
    }

    #[tokio::test]
    async fn a_slow_recheck_token_never_makes_admission_busy() {
        let provider = Tokens::new("example.tokens", Some(5));
        let (token, calls) = (provider.token.clone(), provider.calls.clone());
        let (release, gate) = std::sync::mpsc::channel();
        let provider = Arc::new(provider);
        let ext = Extensions::none()
            .without_machine_policy()
            .with_admission(provider.clone());
        let view = Arc::new(LaunchView::for_test());
        let known = recheck(&ext, Instant::now() + TOKEN_TIMEOUT).await;
        assert_eq!(known.key, "example.tokens=5");
        // The next answer is slow, with a new token behind it.
        *provider.gate.lock().unwrap() = Some(gate);
        *token.lock().unwrap() = Some(6);
        let late = recheck(&ext, Instant::now() + Duration::from_millis(50)).await;
        assert_eq!(late, known, "a late answer keeps the last key and the poll");
        assert_eq!(
            decide(&ext, view.clone(), Instant::now() + Duration::from_secs(5))
                .await
                .outcome,
            Outcome::Admit,
            "checks and starts are not refused as busy"
        );
        let Verdict::Admitted(_) = admit_by(
            &ext,
            Arc::new(crate::engine::launch::test_resolved()),
            start_request(),
            Instant::now() + Duration::from_secs(5),
        )
        .await
        else {
            panic!("a start must not wait for a token call")
        };
        // While that call runs ion does not call again, so polls pile up no threads.
        assert_eq!(recheck(&ext, Instant::now() + TOKEN_TIMEOUT).await, known);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        // The waiting call holds the gate, so release it before taking it away.
        release.send(()).unwrap();
        *provider.gate.lock().unwrap() = None;
        let started = Instant::now();
        loop {
            let now = recheck(&ext, Instant::now() + TOKEN_TIMEOUT).await;
            if now.key == "example.tokens=6" {
                break;
            }
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "the token call never returned"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(
            decide(&ext, view, Instant::now() + Duration::from_secs(5))
                .await
                .outcome,
            Outcome::Admit
        );
    }

    #[tokio::test]
    async fn a_check_shows_the_applied_proposals_and_the_launch_ion_filled() {
        let proposals = vec![
            Proposal::new(
                "--ctx-size",
                vec!["4096".into()],
                "example: fits the example budget",
            ),
            Proposal::new("--parallel", vec!["2".into()], "example"),
            Proposal::new("--hf-token", vec!["hf_example_secret".into()], "example"),
        ];
        let ext = Extensions::none()
            .without_machine_policy()
            .with_advisor(Arc::new(Answers3("example.advisor", proposals)));
        // No inherited token, so the token option is the launch's to take.
        let mut resolved = Resolved::clone(&ion_default_context());
        resolved.inherited.retain(|(name, _)| name != "HF_TOKEN");
        let checked = check_detailed_by(
            &ext,
            Arc::new(resolved),
            start_request(),
            Instant::now() + Duration::from_secs(5),
        )
        .await;
        assert_eq!(checked.decision, Decision::admit());
        let json = serde_json::to_value(&checked.applied).unwrap();
        assert_eq!(
            json,
            serde_json::json!([
                {"extension_id": "example.advisor", "option": "--ctx-size", "values": ["4096"], "reason": "example: fits the example budget", "replaces": ["--ctx-size", "32768"], "field": "ctx_size"},
                {"extension_id": "example.advisor", "option": "--parallel", "values": ["2"], "reason": "example", "replaces": [], "field": null},
                {"extension_id": "example.advisor", "option": "--hf-token", "values": ["[redacted]"], "reason": "example", "replaces": [], "field": null},
            ])
        );
        let record = checked.record.expect("the launch admission decided on");
        assert!(!serde_json::to_string(&record)
            .unwrap()
            .contains("hf_example_secret"));
        assert_eq!(
            record
                .args
                .iter()
                .filter(|group| group.provenance == crate::launch_policy::Provenance::Extension)
                .count(),
            3
        );
        // A refused check shows no applied proposal and no launch.
        let refused = check_detailed_by(
            &Extensions::none().with_advisor(Arc::new(Answers(
                "example.old",
                vec![Proposal::new("--ctx-size", vec!["4096".into()], "example")],
            ))),
            ion_default_context(),
            start_request(),
            Instant::now() + Duration::from_secs(5),
        )
        .await;
        assert!(
            refused.decision.is_refusal() && refused.applied.is_empty() && refused.record.is_none()
        );
    }

    #[tokio::test]
    async fn a_restart_preview_applies_proposals_beside_the_running_launch_without_touching_it() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let provider = Arc::new(SeesAt(3, seen.clone()));
        let advisor = Arc::new(Answers3(
            "example.advisor",
            vec![Proposal::new("--ctx-size", vec!["4096".into()], "example")],
        ));
        let ext = Extensions::none()
            .without_machine_policy()
            .with_advisor(advisor)
            .with_admission(provider.clone())
            .with_watch(provider);
        let running = assemble(&ion_default_context()).record;
        let mut request = start_request();
        request.purpose = Purpose::Check;
        request.replacing = Some(ReplacedServer::new(7, Some(4242), Some(running.clone())));
        let checked = check_detailed_by(
            &ext,
            ion_default_context(),
            request,
            Instant::now() + Duration::from_secs(5),
        )
        .await;
        assert_eq!(checked.decision.outcome, Outcome::AdmitWatched);
        assert_eq!(
            checked.applied.iter().map(|p| p.field).collect::<Vec<_>>(),
            [Some("ctx_size")]
        );
        let record = checked.record.unwrap();
        assert_ne!(
            record, running,
            "the preview shows what a restart would choose"
        );
        let seen = seen.lock().unwrap();
        assert_eq!(
            seen.iter().map(|(stage, _)| *stage).collect::<Vec<_>>(),
            ["admission"],
            "no watch runs: nothing started"
        );
        let (_, view) = &seen[0];
        assert_eq!(view.purpose, Purpose::Check);
        assert_eq!(
            view.replacing
                .as_ref()
                .and_then(|server| server.record.as_ref()),
            Some(&running),
            "the running launch is passed as it is"
        );
    }

    /// `Answers` at surface version 3.
    struct Answers3(&'static str, Vec<Proposal>);
    impl Provider for Answers3 {
        fn extension_id(&self) -> &str {
            self.0
        }
        fn surface_version(&self) -> u32 {
            3
        }
    }
    impl LaunchAdvisor for Answers3 {
        fn propose(&self, _: &LaunchView) -> Vec<Proposal> {
            self.1.clone()
        }
    }
}
