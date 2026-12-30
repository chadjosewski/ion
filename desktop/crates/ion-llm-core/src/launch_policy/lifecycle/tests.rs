use super::*;
#[cfg(windows)]
mod readiness;
use crate::launch_policy::{pipeline::Admitted, SURFACE_VERSION};
use std::sync::mpsc;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Event {
    Prepare,
    BeforeSpawn,
    Attach(EngineProcess),
    Finish(LaunchEnd),
}

struct Probe {
    id: &'static str,
    events: UnboundedSender<Event>,
    prepare_gate: Option<Mutex<mpsc::Receiver<()>>>,
    attach_gate: Mutex<Option<mpsc::Receiver<()>>>,
    before_gate: Mutex<Option<mpsc::Receiver<()>>>,
    deny_prepare: bool,
    deny_attach: bool,
}

fn probe(id: &'static str) -> (Probe, UnboundedReceiver<Event>) {
    let (events, receiver) = unbounded_channel();
    (
        Probe {
            id,
            events,
            prepare_gate: None,
            attach_gate: Mutex::new(None),
            before_gate: Mutex::new(None),
            deny_prepare: false,
            deny_attach: false,
        },
        receiver,
    )
}

impl Provider for Probe {
    fn extension_id(&self) -> &str {
        self.id
    }
    fn surface_version(&self) -> u32 {
        SURFACE_VERSION
    }
}

struct Observer {
    events: UnboundedSender<Event>,
    before_gate: Option<mpsc::Receiver<()>>,
    gate: Option<mpsc::Receiver<()>>,
    deny: bool,
}

// A Mutex keeps the channel on the provider's callback thread.
struct ObserverGuard(Mutex<Observer>);

impl LaunchLifecycle for Probe {
    fn prepare(&self, _: &LaunchView, _: Instant) -> Result<Box<dyn PreparedStart>, Decision> {
        self.events.send(Event::Prepare).unwrap();
        if let Some(gate) = &self.prepare_gate {
            gate.lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(8))
                .unwrap();
        }
        if self.deny_prepare {
            return Err(Decision::refuse("Cannot start."));
        }
        let gate = self.attach_gate.lock().unwrap().take();
        Ok(Box::new(ObserverGuard(Mutex::new(Observer {
            events: self.events.clone(),
            before_gate: self.before_gate.lock().unwrap().take(),
            gate,
            deny: self.deny_attach,
        }))))
    }
}

impl PreparedStart for ObserverGuard {
    fn before_spawn(&self, _: Instant) -> Result<(), Decision> {
        let observer = self.0.lock().unwrap();
        if let Some(gate) = &observer.before_gate {
            observer.events.send(Event::BeforeSpawn).unwrap();
            gate.recv_timeout(Duration::from_secs(8)).unwrap();
            return Err(Decision::refuse("Check again.").transient());
        }
        Ok(())
    }
    fn attach(&self, process: EngineProcess, _: Instant) -> Result<(), Decision> {
        let observer = self.0.lock().unwrap();
        observer.events.send(Event::Attach(process)).unwrap();
        if let Some(gate) = &observer.gate {
            gate.recv_timeout(Duration::from_secs(8)).unwrap();
        }
        if observer.deny {
            return Err(Decision::refuse("Cannot attach."));
        }
        Ok(())
    }
    fn finished(self: Box<Self>, end: LaunchEnd) {
        self.0
            .lock()
            .unwrap()
            .events
            .send(Event::Finish(end))
            .unwrap();
    }
}

fn command(linger: bool) -> Admitted {
    let mut cmd = tokio::process::Command::new(std::env::current_exe().unwrap());
    cmd.args(["--exact", "launch_policy::lifecycle::tests::engine_fixture"]);
    if linger {
        cmd.env("ION_LIFECYCLE_TEST_CHILD", "linger");
    }
    cmd.stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    Admitted::for_test(cmd)
}

#[test]
fn engine_fixture() {
    if std::env::var("ION_LIFECYCLE_TEST_CHILD").as_deref() == Ok("linger") {
        std::thread::sleep(Duration::from_secs(30));
    }
}

async fn event(receiver: &mut UnboundedReceiver<Event>) -> Event {
    tokio::time::timeout(Duration::from_secs(8), receiver.recv())
        .await
        .unwrap()
        .unwrap()
}

async fn attached(receiver: &mut UnboundedReceiver<Event>) -> EngineProcess {
    assert_eq!(event(receiver).await, Event::Prepare);
    let Event::Attach(process) = event(receiver).await else {
        panic!("expected attachment")
    };
    assert!(process.pid > 0);
    #[cfg(windows)]
    assert!(process.windows_creation_time.is_some_and(|t| t > 0));
    process
}

#[tokio::test]
async fn authentic_child_is_attached_before_start_returns_and_finished_on_exit() {
    let _forking = crate::commands::server::FORKS.read().await;
    let (p, mut events) = probe("example.follow");
    let extensions = Extensions::none().with_lifecycle(Arc::new(p));
    assert!(extensions.extension_ids().contains("example.follow"));
    let mut child = start(&extensions, command(false)).await.ok().unwrap();
    let process = attached(&mut events).await;
    assert_eq!(child.id(), Some(process.pid));
    assert!(child.wait().await.unwrap().success());
    child.finish().await;
    assert_eq!(
        event(&mut events).await,
        Event::Finish(LaunchEnd::Exited(process))
    );
    drop(child);
    assert!(events.try_recv().is_err());
}

#[tokio::test]
async fn another_provider_refusing_and_missing_program_finish_unspawned_guards() {
    let _forking = crate::commands::server::FORKS.read().await;
    let (p, mut events) = probe("example.first");
    let (mut denied, _events) = probe("example.second");
    denied.deny_prepare = true;
    let ext = Extensions::none()
        .with_lifecycle(Arc::new(p))
        .with_lifecycle(Arc::new(denied));
    assert!(matches!(
        start(&ext, command(true)).await,
        Err(StartError::Refused(_))
    ));
    assert_eq!(event(&mut events).await, Event::Prepare);
    assert_eq!(
        event(&mut events).await,
        Event::Finish(LaunchEnd::NeverStarted)
    );

    let (p, mut events) = probe("example.missing");
    let missing = std::env::current_exe().unwrap().join("missing-engine");
    let result = start(
        &Extensions::none().with_lifecycle(Arc::new(p)),
        Admitted::for_test(tokio::process::Command::new(missing)),
    )
    .await;
    assert!(matches!(result, Err(StartError::Process(_))));
    assert_eq!(event(&mut events).await, Event::Prepare);
    assert_eq!(
        event(&mut events).await,
        Event::Finish(LaunchEnd::NeverStarted)
    );
}

#[tokio::test]
async fn failed_attach_reaps_the_real_child_before_reporting_a_refusal() {
    let _forking = crate::commands::server::FORKS.read().await;
    let (mut p, mut events) = probe("example.attach");
    p.deny_attach = true;
    let result = start(
        &Extensions::none().with_lifecycle(Arc::new(p)),
        command(true),
    )
    .await;
    assert!(matches!(result, Err(StartError::Refused(_))));
    let process = attached(&mut events).await;
    assert_eq!(
        event(&mut events).await,
        Event::Finish(LaunchEnd::Exited(process))
    );
}

#[tokio::test]
async fn cancelled_prepare_finishes_late_guard_without_a_spawn() {
    let _forking = crate::commands::server::FORKS.read().await;
    let (mut p, mut events) = probe("example.late");
    let (wake, gate) = mpsc::channel();
    p.prepare_gate = Some(Mutex::new(gate));
    let ext = Extensions::none().with_lifecycle(Arc::new(p));
    let worker = tokio::spawn(async move { start(&ext, command(true)).await });
    assert_eq!(event(&mut events).await, Event::Prepare);
    worker.abort();
    assert!(worker.await.is_err());
    wake.send(()).unwrap();
    assert_eq!(
        event(&mut events).await,
        Event::Finish(LaunchEnd::NeverStarted)
    );
}

#[tokio::test]
async fn cancelled_attach_finishes_after_the_callback_and_real_child_exit() {
    let _forking = crate::commands::server::FORKS.read().await;
    let (mut p, mut events) = probe("example.cancel");
    let (wake, gate) = mpsc::channel();
    p.attach_gate = Mutex::new(Some(gate));
    let ext = Extensions::none().with_lifecycle(Arc::new(p));
    let worker = tokio::spawn(async move { start(&ext, command(true)).await });
    let process = attached(&mut events).await;
    worker.abort();
    assert!(worker.await.is_err());
    wake.send(()).unwrap();
    assert_eq!(
        event(&mut events).await,
        Event::Finish(LaunchEnd::Exited(process))
    );
}

#[tokio::test]
async fn replacement_preview_and_save_do_not_prepare_a_start() {
    use crate::launch_policy::{
        pipeline::{check_detailed, Request},
        Purpose, ReplacedServer,
    };
    let (p, mut events) = probe("example.preview");
    let ext = Extensions::none()
        .with_lifecycle(Arc::new(p))
        .without_machine_policy();
    for purpose in [Purpose::Check, Purpose::Save] {
        let request = Request {
            config: LaunchView::for_test().config,
            purpose,
            replacing: Some(ReplacedServer::new(4, Some(10), None)),
            confirmed: Default::default(),
        };
        let decision = check_detailed(
            &ext,
            Arc::new(crate::engine::launch::test_resolved()),
            request,
        )
        .await
        .decision;
        assert!(!decision.is_refusal());
    }
    assert!(events.try_recv().is_err());
}

#[test]
fn blocked_finalizer_does_not_hold_runtime_shutdown_and_blocks_a_conflicting_start() {
    struct SlowFinish {
        gate: Mutex<Option<mpsc::Receiver<()>>>,
    }
    impl Provider for SlowFinish {
        fn extension_id(&self) -> &str {
            "example.cleanup"
        }
        fn surface_version(&self) -> u32 {
            SURFACE_VERSION
        }
    }
    struct SlowGuard(mpsc::Receiver<()>);
    struct Synchronized(Mutex<SlowGuard>);
    impl PreparedStart for Synchronized {
        fn attach(&self, _: EngineProcess, _: Instant) -> Result<(), Decision> {
            unreachable!()
        }
        fn finished(self: Box<Self>, _: LaunchEnd) {
            let _ = self
                .0
                .lock()
                .unwrap()
                .0
                .recv_timeout(Duration::from_secs(8));
        }
    }
    impl LaunchLifecycle for SlowFinish {
        fn prepare(&self, _: &LaunchView, _: Instant) -> Result<Box<dyn PreparedStart>, Decision> {
            Ok(Box::new(Synchronized(Mutex::new(SlowGuard(
                self.gate.lock().unwrap().take().unwrap(),
            )))))
        }
    }
    let (wake, gate) = mpsc::channel();
    let (sent, done) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let ext = Extensions::none().with_lifecycle(Arc::new(SlowFinish {
                gate: Mutex::new(Some(gate)),
            }));
            let by = tokio::time::Instant::now() + Duration::from_secs(3);
            drop(prepare(&ext, command(false), by).await.unwrap());
            assert!(
                matches!(prepare(&ext, command(false), by).await, Err(reason) if reason.transient)
            );
        });
        drop(runtime);
        sent.send(()).unwrap();
    });
    let timely = done.recv_timeout(Duration::from_secs(3));
    let _ = wake.send(());
    thread.join().unwrap();
    timely.unwrap();
}

#[tokio::test]
async fn sign_in_stop_reaps_the_owned_engine_before_a_blocked_attachment_returns() {
    let _forking = crate::commands::server::FORKS.read().await;
    let (mut p, mut events) = probe("example.stop");
    let (wake, gate) = mpsc::channel();
    p.attach_gate = Mutex::new(Some(gate));
    let ext = Extensions::none().with_lifecycle(Arc::new(p));
    let prepared = prepare(
        &ext,
        command(true),
        tokio::time::Instant::now() + PROVIDER_TIMEOUT,
    )
    .await
    .unwrap();
    let (sender, mut stop) = tokio::sync::watch::channel(false);
    let worker = tokio::spawn(async move { spawn_prepared(prepared, Some(&mut stop)).await });
    let process = attached(&mut events).await;
    sender.send(true).unwrap();
    let result = tokio::time::timeout(Duration::from_secs(3), worker)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(result, Ok(None)));
    wake.send(()).unwrap();
    assert_eq!(
        event(&mut events).await,
        Event::Finish(LaunchEnd::Exited(process))
    );
}

#[tokio::test]
async fn refusal_or_cancellation_before_spawn_finishes_every_prepared_guard() {
    for cancel in [false, true] {
        let (mut first, mut first_events) = probe("example.first");
        let (second, mut second_events) = probe("example.second");
        let (resume, gate) = mpsc::channel();
        first.before_gate = Mutex::new(Some(gate));
        let ext = Extensions::none()
            .with_lifecycle(Arc::new(first))
            .with_lifecycle(Arc::new(second));
        let worker = tokio::spawn(async move { start(&ext, command(true)).await });
        assert_eq!(event(&mut first_events).await, Event::Prepare);
        assert_eq!(event(&mut first_events).await, Event::BeforeSpawn);
        assert_eq!(event(&mut second_events).await, Event::Prepare);
        if cancel {
            worker.abort();
            assert!(worker.await.is_err());
            resume.send(()).unwrap();
        } else {
            resume.send(()).unwrap();
            assert!(matches!(worker.await.unwrap(), Err(StartError::Refused(d)) if d.transient));
        }
        assert_eq!(
            event(&mut first_events).await,
            Event::Finish(LaunchEnd::NeverStarted)
        );
        assert_eq!(
            event(&mut second_events).await,
            Event::Finish(LaunchEnd::NeverStarted)
        );
    }
}

/// tokio's `wait` on Windows panics when it is called again after an error.
#[cfg(windows)]
#[tokio::test]
async fn a_stop_after_a_failed_wait_reports_what_ion_could_establish() {
    use crate::process::failed_wait::{isolated, Unreadable};
    let name = "launch_policy::lifecycle::tests::a_stop_after_a_failed_wait_reports_what_ion_could_establish";
    if !isolated(name) {
        return;
    }
    for passing in [true, false] {
        let (provider, mut events) = probe("example.lifecycle");
        let ext = Extensions::none().with_lifecycle(Arc::new(provider));
        let Ok(mut engine) = start(&ext, command(true)).await else {
            panic!("the engine did not start")
        };
        let process = attached(&mut events).await;
        let unreadable = Unreadable::end(&mut engine).await;
        engine.wait().await.unwrap_err();
        if passing {
            unreadable.restore(&engine);
        }
        engine.stop(true).await;
        drop(engine);
        let end = if passing {
            LaunchEnd::Exited(process)
        } else {
            LaunchEnd::Unconfirmed(Some(process))
        };
        assert_eq!(event(&mut events).await, Event::Finish(end));
    }
}
