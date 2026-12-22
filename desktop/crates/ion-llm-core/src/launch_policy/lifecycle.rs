//! Optional extension callbacks for an actual engine start.
#[cfg(test)]
mod tests;
use super::decision::{
    provider_busy, provider_cancelled, provider_failed, provider_not_called, provider_timed_out,
    provider_unreadable,
};
use super::pipeline::{call_detached, Admitted, Call};
use super::slots::Registered;
use super::{Decision, Extensions, LaunchView, Provider, PROVIDER_TIMEOUT};
use std::io;
use std::ops::{Deref, DerefMut};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::process::Child;

/// Identity read from the owned engine child while ion retains it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct EngineProcess {
    pub pid: u32,
    /// Windows process creation time in FILETIME ticks, read from the child handle.
    pub windows_creation_time: Option<u64>,
}

impl EngineProcess {
    fn read(child: &Child) -> io::Result<Self> {
        let pid = child
            .id()
            .ok_or_else(|| io::Error::other("engine PID is unavailable"))?;
        #[cfg(windows)]
        let windows_creation_time = {
            use windows_sys::Win32::{Foundation::FILETIME, System::Threading::GetProcessTimes};
            let handle = child
                .raw_handle()
                .ok_or_else(|| io::Error::other("engine handle is unavailable"))?;
            let [mut birth, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
            if unsafe { GetProcessTimes(handle, &mut birth, &mut end, &mut kernel, &mut user) } == 0
            {
                return Err(io::Error::last_os_error());
            }
            Some((u64::from(birth.dwHighDateTime) << 32) | u64::from(birth.dwLowDateTime))
        };
        #[cfg(not(windows))]
        let windows_creation_time = None;
        Ok(Self {
            pid,
            windows_creation_time,
        })
    }
}

/// What ion could establish when it stopped owning the operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum LaunchEnd {
    NeverStarted,
    Exited(EngineProcess),
    Unconfirmed(Option<EngineProcess>),
}

/// Prepares state only for a real start, after admission. Implementations that
/// fail or panic before returning their guard own cleanup of partial work.
// Decision is the public refusal type providers return; boxing it would change
// the provider API.
#[allow(clippy::result_large_err)]
pub trait LaunchLifecycle: Provider {
    fn prepare(
        &self,
        launch: &LaunchView,
        deadline: Instant,
    ) -> Result<Box<dyn PreparedStart>, Decision>;
}

/// State for one launch. Calls for the same guard occur in order. If attach
/// runs past its deadline, ion stops the engine and delivers the terminal
/// outcome when the outstanding callback returns. Finalization must be brief.
/// Callbacks run on extension threads. ion bounds its waits and leaves the
/// provider busy while a timed-out callback or finalizer is outstanding.
/// If the host process is terminated, callbacks may never finish. Durable
/// external state must have its own recovery path.
// Decision is the public refusal type providers return; boxing it would change
// the provider API.
#[allow(clippy::result_large_err)]
pub trait PreparedStart: Send + Sync + 'static {
    /// Request an owned-engine readiness notification. Windows supports a successful
    /// llama.cpp health response on a verified local connection.
    fn observes_readiness(&self) -> bool {
        false
    }

    /// Return true when the notification is recorded. A false result can be
    /// retried after a fresh health response while this same child is running.
    fn ready(&self, _process: EngineProcess, _deadline: Instant) -> bool {
        true
    }
    /// Called after every participant has prepared, before ion attempts to
    /// create the process. A refusal ends this attempt before spawn.
    fn before_spawn(&self, _deadline: Instant) -> Result<(), Decision> {
        Ok(())
    }
    fn attach(&self, process: EngineProcess, deadline: Instant) -> Result<(), Decision>;
    fn finished(self: Box<Self>, end: LaunchEnd);
}

struct Guard {
    #[cfg(windows)]
    observes_readiness: bool,
    inner: Option<Box<dyn PreparedStart>>,
    end: Arc<Mutex<LaunchEnd>>,
    finalizer: mpsc::Sender<(Box<dyn PreparedStart>, LaunchEnd)>,
    busy: Arc<Mutex<Vec<Arc<AtomicBool>>>>,
    done: Arc<AtomicBool>,
}

impl Drop for Guard {
    fn drop(&mut self) {
        let end = *self.end.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(inner) = self.inner.take() {
            self.busy
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(self.done.clone());
            let _ = self.finalizer.send((inner, end));
        }
    }
}

pub(crate) enum StartError {
    Refused(Decision),
    Process(io::Error),
}

#[derive(Debug, thiserror::Error)]
#[error("engine exited with {status} before its process identity could be read: {source}")]
pub(crate) struct EngineExited {
    status: std::process::ExitStatus,
    source: io::Error,
}

fn checked_refusal(id: &str, mut reason: Decision) -> Decision {
    reason.source = Some(id.to_owned());
    if !reason.is_refusal() || reason.validate().is_err() {
        provider_unreadable(id, "invalid start refusal")
    } else {
        reason
    }
}

// Decision is the public refusal type providers return; boxing it would change
// the provider API.
#[allow(clippy::result_large_err)]
fn checked_call<T>(id: &str, result: Call<Result<T, Decision>>) -> Result<T, Decision> {
    match result {
        Call::Done(Ok(value)) => Ok(value),
        Call::Done(Err(reason)) => Err(checked_refusal(id, reason)),
        Call::TimedOut => Err(provider_timed_out(id)),
        Call::DeadlineElapsed => Err(provider_not_called(id)),
        Call::Busy => Err(provider_busy(id)),
        Call::Panicked => Err(provider_failed(id)),
        Call::Cancelled => Err(provider_cancelled(id)),
    }
}

pub(crate) struct Guards {
    entries: Vec<(Registered<dyn LaunchLifecycle>, Arc<Guard>)>,
    end: Arc<Mutex<LaunchEnd>>,
    finished: Vec<tokio::sync::oneshot::Receiver<()>>,
}

impl Guards {
    #[cfg(windows)]
    fn observe_windows_ready(&self, identity: EngineProcess, view: Arc<LaunchView>) {
        let mut pending: Vec<_> = self
            .entries
            .iter()
            .filter(|(_, guard)| guard.observes_readiness)
            .map(|(provider, guard)| (provider.clone(), Arc::downgrade(guard)))
            .collect();
        if pending.is_empty() {
            return;
        }
        tokio::spawn(async move {
            let deadline = tokio::time::Instant::now() + Duration::from_secs(30 * 60);
            let observe = async {
                loop {
                    pending.retain(|(_, weak)| weak.strong_count() != 0);
                    if pending.is_empty() {
                        break;
                    }
                    match crate::commands::server::owned_windows_health(
                        &view.config.host,
                        view.config.port,
                        identity,
                    )
                    .await
                    {
                        None => break,
                        Some(false) => {}
                        Some(true) => {
                            let mut retry = Vec::new();
                            for (provider, weak) in pending.drain(..) {
                                let Some(guard) = weak.upgrade() else {
                                    continue;
                                };
                                let until =
                                    deadline.min(tokio::time::Instant::now() + PROVIDER_TIMEOUT);
                                let result = call_detached(&provider, until, move |_| {
                                    if *guard.end.lock().unwrap_or_else(|e| e.into_inner())
                                        != LaunchEnd::Unconfirmed(Some(identity))
                                    {
                                        return true;
                                    }
                                    guard
                                        .inner
                                        .as_ref()
                                        .expect("attached guard")
                                        .ready(identity, until.into_std())
                                })
                                .await;
                                if !matches!(result, Call::Done(true) | Call::Panicked) {
                                    retry.push((provider, weak));
                                }
                            }
                            pending = retry;
                            if pending.is_empty() {
                                break;
                            }
                        }
                    }
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            };
            let _ = tokio::time::timeout_at(deadline, observe).await;
        });
    }

    fn set(&self, end: LaunchEnd) {
        *self.end.lock().unwrap_or_else(|e| e.into_inner()) = end;
    }

    async fn prepare(
        ext: &Extensions,
        launch: Arc<LaunchView>,
        deadline: tokio::time::Instant,
    ) -> Result<Self, Decision> {
        let end = Arc::new(Mutex::new(LaunchEnd::NeverStarted));
        let mut entries = Vec::new();
        let mut finished = Vec::new();
        for provider in &ext.lifecycle {
            let on_return = end.clone();
            let view = LaunchView::for_surface(&launch, provider.version);
            let source = provider.id.clone();
            let busy = provider.stuck.clone();
            let crash = super::crash::capture();
            let result = call_detached(provider, deadline, move |p| {
                let (finalizer, receiver) = mpsc::channel::<(Box<dyn PreparedStart>, LaunchEnd)>();
                let (sent, received) = tokio::sync::oneshot::channel();
                let done = Arc::new(AtomicBool::new(false));
                let terminal = done.clone();
                // Establish the finalization thread before the extension acquires
                // anything. Dropping an unreturned guard only sends to this thread.
                std::thread::Builder::new()
                    .name("ion-llm-launch-finish".into())
                    .spawn(move || {
                        if let Ok((guard, end)) = receiver.recv() {
                            let _ = catch_unwind(AssertUnwindSafe(|| {
                                super::crash::scope(crash, source, || guard.finished(end))
                            }));
                        }
                        terminal.store(true, Ordering::Release);
                        let _ = sent.send(());
                    })
                    .map_err(|_| Decision::refuse("ion could not prepare a launch extension."))?;
                let inner = p.prepare(&view, deadline.into_std())?;
                let guard = Guard {
                    #[cfg(windows)]
                    observes_readiness: false,
                    inner: Some(inner),
                    end: on_return,
                    finalizer,
                    busy,
                    done,
                };
                #[cfg(windows)]
                let guard = {
                    let mut guard = guard;
                    guard.observes_readiness = guard
                        .inner
                        .as_ref()
                        .expect("prepared guard")
                        .observes_readiness();
                    guard
                };
                Ok((Arc::new(guard), received))
            })
            .await;
            let (guard, receiver) = checked_call(&provider.id, result)?;
            entries.push((provider.clone(), guard));
            finished.push(receiver);
        }
        Ok(Self {
            entries,
            end,
            finished,
        })
    }

    async fn finalize(self) {
        drop(self.entries);
        let _ = tokio::time::timeout(PROVIDER_TIMEOUT, async {
            for receipt in self.finished {
                let _ = receipt.await;
            }
        })
        .await;
    }

    async fn notify(
        &self,
        identity: Option<EngineProcess>,
        deadline: tokio::time::Instant,
    ) -> Result<(), Decision> {
        for (provider, guard) in &self.entries {
            let guard = Arc::clone(guard);
            let result = call_detached(provider, deadline, move |_| {
                let guard = guard.inner.as_ref().expect("live start guard");
                match identity {
                    Some(identity) => guard.attach(identity, deadline.into_std()),
                    None => guard.before_spawn(deadline.into_std()),
                }
            })
            .await;
            checked_call(&provider.id, result)?;
        }
        Ok(())
    }
}

/// Keeps the native child and callbacks together across cancellation and
/// early returns. A successful wait proves the exit; so does the exit
/// watcher's own check of the process when waiting fails.
pub(crate) struct Engine {
    child: Option<Child>,
    guards: Option<Guards>,
    identity: Option<EngineProcess>,
}

impl Deref for Engine {
    type Target = Child;
    fn deref(&self) -> &Child {
        self.child.as_ref().expect("owned child")
    }
}
impl DerefMut for Engine {
    fn deref_mut(&mut self) -> &mut Child {
        self.child.as_mut().expect("owned child")
    }
}

impl Engine {
    /// Identity of the retained child for a later replacement check.
    pub(crate) fn windows_creation_time(&self) -> Option<u64> {
        #[cfg(windows)]
        return self
            .identity
            .or_else(|| EngineProcess::read(self).ok())?
            .windows_creation_time;
        #[cfg(not(windows))]
        None
    }

    fn take_exited(&mut self) -> Option<Guards> {
        if let (Some(guards), Some(identity)) = (&self.guards, self.identity) {
            if matches!(
                self.child.as_mut().expect("owned child").try_wait(),
                Ok(Some(_))
            ) {
                guards.set(LaunchEnd::Exited(identity));
                return self.guards.take();
            }
        }
        None
    }

    pub(crate) async fn finish(&mut self) {
        if let Some(guards) = self.take_exited() {
            guards.finalize().await;
        }
    }

    /// Ends the callbacks for a process that is proven gone although waiting
    /// for it fails.
    pub(crate) async fn finish_unreaped(mut self) {
        if let (Some(guards), Some(identity)) = (self.guards.take(), self.identity) {
            guards.set(LaunchEnd::Exited(identity));
            guards.finalize().await;
        }
        // On Unix a dropped Child is killed by its pid, which another process
        // may have by now, so it is not dropped.
        #[cfg(unix)]
        std::mem::forget(self.child.take());
    }

    async fn stop(&mut self, wait_for_callbacks: bool) {
        if let Some(child) = &mut self.child {
            let _ = tokio::time::timeout(Duration::from_secs(5), async {
                let _ = crate::process::kill_engine(child).await;
                crate::process::wait_killed(child).await
            })
            .await;
        }
        if wait_for_callbacks {
            self.finish().await;
        } else {
            drop(self.take_exited());
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        drop(self.take_exited());
        if let (Some(guards), Some(child)) = (self.guards.take(), self.child.take()) {
            // kill-on-drop still applies if the runtime shuts down. Leave the
            // outcome unconfirmed unless this task actually observes exit.
            let identity = self.identity;
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn(async move {
                    let mut child = child;
                    let reaped = tokio::time::timeout(Duration::from_secs(5), async {
                        let _ = crate::process::kill_engine(&mut child).await;
                        crate::process::wait_killed(&mut child).await
                    })
                    .await;
                    if let (Ok(Ok(_)), Some(identity)) = (reaped, identity) {
                        guards.set(LaunchEnd::Exited(identity));
                    }
                });
            }
        }
    }
}

pub(crate) async fn prepare(
    ext: &Extensions,
    mut admitted: Admitted,
    deadline: tokio::time::Instant,
) -> Result<Admitted, Decision> {
    if !ext.lifecycle.is_empty() {
        let deadline = deadline.min(tokio::time::Instant::now() + PROVIDER_TIMEOUT);
        let guards = Guards::prepare(ext, admitted.launch(), deadline).await?;
        guards.notify(None, deadline).await?;
        admitted.prepared = Some(guards);
    }
    Ok(admitted)
}

pub(crate) async fn start(ext: &Extensions, admitted: Admitted) -> Result<Engine, StartError> {
    let admitted = prepare(
        ext,
        admitted,
        tokio::time::Instant::now() + PROVIDER_TIMEOUT,
    )
    .await
    .map_err(StartError::Refused)?;
    spawn_prepared(admitted, None)
        .await?
        .ok_or_else(|| StartError::Process(io::Error::other("start interrupted")))
}

/// Receive the child even if Stop arrives during native containment. Once
/// ion owns it, cancellation can interrupt an attachment and safely reap it.
pub(crate) async fn spawn_prepared(
    mut admitted: Admitted,
    mut stop: Option<&mut tokio::sync::watch::Receiver<bool>>,
) -> Result<Option<Engine>, StartError> {
    let Some(guards) = admitted.prepared.take() else {
        let child = crate::process::spawn_engine(admitted)
            .await
            .map_err(StartError::Process)?;
        return Ok(Some(Engine {
            child: Some(child),
            guards: None,
            identity: None,
        }));
    };
    #[cfg(windows)]
    let view = admitted.launch();
    guards.set(LaunchEnd::Unconfirmed(None));
    let child = match crate::process::spawn_engine(admitted).await {
        Ok(child) => child,
        Err(error) => {
            if error
                .get_ref()
                .is_some_and(|e| e.is::<crate::process::NotCreated>())
            {
                guards.set(LaunchEnd::NeverStarted);
            }
            guards.finalize().await;
            return Err(StartError::Process(error));
        }
    };
    let mut engine = Engine {
        child: Some(child),
        guards: Some(guards),
        identity: None,
    };
    let identity = match EngineProcess::read(&engine) {
        Ok(identity) => identity,
        Err(error) => {
            let error = match engine.try_wait() {
                Ok(Some(status)) => io::Error::other(EngineExited {
                    status,
                    source: error,
                }),
                _ => error,
            };
            engine.stop(true).await;
            return Err(StartError::Process(error));
        }
    };
    engine.identity = Some(identity);
    let guards = engine.guards.as_ref().expect("prepared start");
    guards.set(LaunchEnd::Unconfirmed(Some(identity)));
    let attach = guards.notify(
        Some(identity),
        tokio::time::Instant::now() + PROVIDER_TIMEOUT,
    );
    let result = if let Some(stop) = &mut stop {
        tokio::select! { biased;
            _ = stop.wait_for(|requested| *requested) => None,
            answer = attach => Some(answer),
        }
    } else {
        Some(attach.await)
    };
    match result {
        Some(Ok(())) => {
            #[cfg(windows)]
            if view.engine == "llamacpp" {
                guards.observe_windows_ready(identity, view);
            }
            Ok(Some(engine))
        }
        failed => {
            engine.stop(failed.is_some()).await;
            match failed {
                Some(Err(reason)) => Err(StartError::Refused(reason)),
                _ => Ok(None),
            }
        }
    }
}
