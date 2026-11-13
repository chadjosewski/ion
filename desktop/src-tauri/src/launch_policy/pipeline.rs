//! Herd's calls to launch policy providers, each on a blocking thread with a
//! deadline, and what it makes of their answers: one decision from the
//! admission providers, and the advisors' proposals.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use futures_util::future::join_all;
use tokio::time::Instant;

use super::decision::{
    proposal_rejected, proposals_conflict, provider_busy, provider_failed, provider_timed_out,
    provider_unreadable, strictest, watched_without_watch,
};
use super::slots::Registered;
use super::{Decision, Extensions, LaunchView, Outcome, Proposal};
use crate::engine::launch::{AppliedProposal, ProposalError};

// Only the tests name these; they reach them through `use super::*`.
#[cfg(test)]
use super::{Admission, LaunchAdvisor, Provider, RuntimeWatch, WatchContext, WatchEnd};
#[cfg(test)]
use std::time::Duration;

/// The most proposals one advisor's answer may hold.
const MAX_PROPOSALS: usize = 32;
/// The longest option a proposal may name, in characters.
const MAX_OPTION: usize = 64;
/// The most values one proposal may hold.
const MAX_VALUES: usize = 8;
/// The longest value a proposal may hold, in characters.
const MAX_VALUE: usize = 4096;
/// The longest reason a proposal may give, in characters.
const MAX_REASON: usize = 300;

/// How Herd's call to one provider went.
pub(crate) enum Call<T> {
    /// The provider answered in time.
    Done(T),
    /// The deadline passed first; the call may still be running.
    TimedOut,
    /// The provider panicked.
    Panicked,
    /// A call that timed out earlier has not returned yet, so Herd did not
    /// call the provider again.
    Busy,
}

/// Calls every provider at once, each on a blocking thread, and waits for
/// their answers until `deadline`. A provider whose call timed out is
/// `Busy` until that call returns. The results keep the providers' order,
/// each with the provider's id.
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
        async move { (registered.id.clone(), call_one(registered, deadline, call).await) }
    }))
    .await
}

async fn call_one<P, T, F>(registered: &Registered<P>, deadline: Instant, call: F) -> Call<T>
where
    P: ?Sized + Send + Sync + 'static,
    T: Send + 'static,
    F: Fn(&P) -> T + Send + 'static,
{
    let Some(done) = start(registered) else {
        return Call::Busy;
    };
    let provider = Arc::clone(&registered.provider);
    let returned = SetOnDrop(Arc::clone(&done));
    let task = tokio::task::spawn_blocking(move || {
        let _returned = returned;
        call(&*provider)
    });
    match tokio::time::timeout_at(deadline, task).await {
        Ok(Ok(answer)) => Call::Done(answer),
        // A blocking task fails by panicking, or when the runtime shuts down
        // before it runs; either way the provider gave no answer.
        Ok(Err(_)) => Call::Panicked,
        Err(_) => {
            *lock(&registered.stuck) = Some(done);
            Call::TimedOut
        }
    }
}

/// The done flag for a new call to `registered`, or None while a call that
/// timed out is still running.
fn start<P: ?Sized>(registered: &Registered<P>) -> Option<Arc<AtomicBool>> {
    let mut stuck = lock(&registered.stuck);
    if stuck.as_ref().is_some_and(|done| !done.load(Ordering::Acquire)) {
        return None;
    }
    *stuck = None;
    Some(Arc::new(AtomicBool::new(false)))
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
/// answers, each valid one with its provider's id as `source`, and Herd's
/// refusal for each provider that returned a decision failing validation,
/// timed out, panicked or is still busy. A watched admission refuses when
/// no watch is registered. No providers admit.
#[allow(dead_code)] // the admission pipeline in a later task calls it
pub(crate) async fn decide(
    ext: &Extensions,
    view: Arc<LaunchView>,
    deadline: Instant,
) -> Decision {
    let answers = call_each(&ext.admission, deadline, move |p| p.decide(&view)).await;
    let decision = strictest(answers.into_iter().map(|(id, call)| match call {
        Call::Done(mut decision) => match decision.validate() {
            Ok(()) => {
                decision.source = Some(id);
                decision
            }
            Err(why) => provider_unreadable(&id, &why),
        },
        Call::TimedOut => provider_timed_out(&id),
        Call::Panicked => provider_failed(&id),
        Call::Busy => provider_busy(&id),
    }));
    if decision.outcome == Outcome::AdmitWatched && ext.watches.is_empty() {
        return watched_without_watch();
    }
    decision
}

/// The advisors' proposals for `view`, in their order. Proposals whose
/// options match once `_` counts as `-` in a `--` word count once when their
/// values are equal and refuse when they differ. An advisor that timed out,
/// panicked, is still busy, or answered with a malformed proposal or more
/// than 32 refuses; the strictest such refusal is the `Err`.
#[allow(dead_code)] // the admission pipeline in a later task calls it
pub(crate) async fn propose(
    ext: &Extensions,
    view: Arc<LaunchView>,
    deadline: Instant,
) -> Result<Vec<AppliedProposal>, Decision> {
    let answers = call_each(&ext.advisors, deadline, move |p| p.propose(&view)).await;
    let mut refusals = Vec::new();
    let mut proposed = Vec::new();
    for (id, call) in answers {
        match call {
            Call::Done(proposals) => match rejected_answer(&id, &proposals) {
                Some(refusal) => refusals.push(refusal),
                None => proposed.extend(proposals.into_iter().map(|p| AppliedProposal {
                    extension_id: id.clone(),
                    option: p.option,
                    values: p.values,
                    reason: p.reason,
                })),
            },
            Call::TimedOut => refusals.push(provider_timed_out(&id)),
            Call::Panicked => refusals.push(provider_failed(&id)),
            Call::Busy => refusals.push(provider_busy(&id)),
        }
    }
    if !refusals.is_empty() {
        return Err(strictest(refusals));
    }
    let mut applied: Vec<AppliedProposal> = Vec::new();
    for proposal in proposed {
        let key = option_key(&proposal.option);
        match applied.iter().find(|earlier| option_key(&earlier.option) == key) {
            None => applied.push(proposal),
            Some(earlier) if earlier.values == proposal.values => {}
            Some(earlier) => return Err(proposals_conflict(&earlier.option)),
        }
    }
    Ok(applied)
}

/// Herd's refusal of an advisor's answer that holds more than 32 proposals
/// or a malformed one, naming the first proposal past the limit or the first
/// malformed one.
fn rejected_answer(id: &str, proposals: &[Proposal]) -> Option<Decision> {
    let (proposal, why) = match proposals.get(MAX_PROPOSALS) {
        Some(extra) => (extra, "more than 32 proposals"),
        None => proposals.iter().find_map(|p| malformed(p).map(|why| (p, why)))?,
    };
    let error =
        ProposalError { extension_id: id.to_string(), option: proposal.option.clone(), why };
    Some(proposal_rejected(&error))
}

/// Why `proposal` is malformed, if it is.
fn malformed(proposal: &Proposal) -> Option<&'static str> {
    let chars = |text: &str| text.chars().count();
    if proposal.option.is_empty() || chars(&proposal.option) > MAX_OPTION {
        Some("the option is empty or longer than 64 characters")
    } else if proposal.values.len() > MAX_VALUES {
        Some("more than 8 values")
    } else if proposal.values.iter().any(|value| chars(value) > MAX_VALUE || value.contains('\0')) {
        Some("a value is longer than 4,096 characters or holds NUL")
    } else if chars(&proposal.reason) > MAX_REASON {
        Some("the reason is longer than 300 characters")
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

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    pub(crate) struct Fixed(pub(crate) &'static str, pub(crate) Decision);
    pub(crate) struct Slow(pub(crate) Duration);
    pub(crate) struct Panics;
    pub(crate) struct Quiet;
    struct Advises(&'static str, &'static str, &'static str);
    impl Provider for Fixed { fn extension_id(&self) -> &str { self.0 } fn surface_version(&self) -> u32 { 1 } }
    impl Admission for Fixed { fn decide(&self, _: &LaunchView) -> Decision { self.1.clone() } }
    impl Provider for Slow { fn extension_id(&self) -> &str { "example.slow" } fn surface_version(&self) -> u32 { 1 } }
    impl Admission for Slow { fn decide(&self, _: &LaunchView) -> Decision { std::thread::sleep(self.0); Decision::admit() } }
    impl Provider for Panics { fn extension_id(&self) -> &str { "example.panics" } fn surface_version(&self) -> u32 { 1 } }
    impl Admission for Panics { fn decide(&self, _: &LaunchView) -> Decision { panic!("conformance: provider panic") } }
    impl Provider for Quiet { fn extension_id(&self) -> &str { "example.quiet" } fn surface_version(&self) -> u32 { 1 } }
    impl RuntimeWatch for Quiet { fn watch(&self, ctx: WatchContext) -> WatchEnd { while !ctx.wait_end(Duration::from_secs(1)) {} WatchEnd::ServerEnded } }
    impl Provider for Advises { fn extension_id(&self) -> &str { self.0 } fn surface_version(&self) -> u32 { 1 } }
    impl LaunchAdvisor for Advises { fn propose(&self, _: &LaunchView) -> Vec<Proposal> { vec![Proposal::new(self.1, vec![self.2.into()], "example")] } }
    pub(crate) fn ext(p: impl Admission) -> Extensions { Extensions::none().with_admission(Arc::new(p)) }
    fn soon() -> Instant { Instant::now() + Duration::from_millis(200) }

    #[tokio::test]
    async fn failing_admission_providers_refuse_and_name_themselves() {
        let view = Arc::new(LaunchView::for_test());
        let deny = decide(&ext(Fixed("example.deny", Decision::refuse("No."))), view.clone(), soon()).await;
        assert_eq!((deny.outcome, deny.source.as_deref()), (Outcome::Refuse, Some("example.deny")));
        assert!(decide(&ext(Slow(Duration::from_secs(2))), view.clone(), soon()).await.transient);
        let panicked = decide(&ext(Panics), view.clone(), soon()).await;
        assert!(panicked.is_refusal() && !panicked.transient);
        assert!(decide(&ext(Fixed("example.bad", Decision::refuse(""))), view.clone(), soon()).await.headline.contains("cannot read"));
        assert_eq!(decide(&Extensions::none(), view, soon()).await, Decision::admit());
    }
    #[tokio::test]
    async fn a_provider_that_timed_out_is_busy_until_its_call_returns() {
        let (ext, view) = (ext(Slow(Duration::from_millis(300))), Arc::new(LaunchView::for_test()));
        assert!(decide(&ext, view.clone(), Instant::now() + Duration::from_millis(50)).await.transient);
        assert!(decide(&ext, view.clone(), Instant::now() + Duration::from_secs(5)).await.headline.contains("still busy"));
        let started = Instant::now();   // poll rather than sleep a fixed time, so a loaded runner cannot race the 300 ms call
        while decide(&ext, view.clone(), Instant::now() + Duration::from_secs(5)).await.outcome != Outcome::Admit {
            assert!(started.elapsed() < Duration::from_secs(5), "still busy long after the call returned");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
    #[tokio::test]
    async fn advisors_that_disagree_refuse() {
        let view = Arc::new(LaunchView::for_test());
        let two = |a, b| Extensions::none().with_advisor(Arc::new(Advises("example.a", "--parallel", a))).with_advisor(Arc::new(Advises("example.b", "--parallel", b)));
        assert_eq!(propose(&two("2", "2"), view.clone(), soon()).await.unwrap().len(), 1);
        assert!(propose(&two("2", "4"), view, soon()).await.unwrap_err().headline.contains("cannot apply"));
    }
    #[tokio::test]
    async fn a_watched_admission_needs_a_registered_watch() {
        let view = Arc::new(LaunchView::for_test());
        let watched = || Fixed("example.watched", Decision::admit_watched("Watched start."));
        let alone = decide(&ext(watched()), view.clone(), Instant::now() + Duration::from_secs(5)).await;
        assert!(alone.is_refusal() && alone.headline.contains("no watch is registered"));
        let paired = ext(watched()).with_watch(Arc::new(Quiet));
        assert_eq!(decide(&paired, view, Instant::now() + Duration::from_secs(5)).await.outcome, Outcome::AdmitWatched);
    }
}
