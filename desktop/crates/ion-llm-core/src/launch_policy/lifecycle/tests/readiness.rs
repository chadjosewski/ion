use super::*;
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::Path,
};
use tokio::sync::mpsc::UnboundedSender;

/// Only ends a test that hangs: a busy machine can take many seconds to start
/// the fixture and to answer it.
const PATIENT: Duration = Duration::from_secs(60);

#[test]
fn http_fixture() {
    let Some(dir) = std::env::var_os("ION_TEST_READY_DIR") else {
        return;
    };
    let dir = Path::new(&dir);
    let until = Instant::now() + 2 * PATIENT;
    while !dir.join("bind").exists() {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(10));
    }
    let port = std::env::var("ION_TEST_READY_PORT").unwrap();
    let listener = TcpListener::bind(format!("127.0.0.1:{port}")).unwrap();
    listener.set_nonblocking(true).unwrap();
    while !dir.join("finish").exists() {
        assert!(Instant::now() < until);
        let Ok((mut peer, _)) = listener.accept() else {
            std::thread::sleep(Duration::from_millis(10));
            continue;
        };
        // On Windows an accepted socket inherits the listener's non-blocking
        // mode. ion's probe looks up the connection's owner before it sends
        // its request, so a read that did not wait would find nothing yet
        // and close the connection under it.
        peer.set_nonblocking(false).unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut buf = [0; 1024];
        let n = peer.read(&mut buf).unwrap_or(0);
        if n == 0 {
            continue;
        }
        assert!(buf[..n].starts_with(b"GET /health HTTP/1.1\r\n"));
        assert!(!String::from_utf8_lossy(&buf[..n])
            .to_ascii_lowercase()
            .contains("authorization"));
        let status = if dir.join("healthy").exists() {
            "200 OK"
        } else {
            "503 Unavailable"
        };
        // On a busy machine ion's probe may have given up and closed by now.
        let answered = write!(
            peer,
            "HTTP/1.1 {status}\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
        );
        if answered.is_err() {
            continue;
        }
        fs::write(dir.join("last_status"), status).unwrap();
    }
}

#[derive(Clone)]
struct Record(UnboundedSender<Event>);
impl Provider for Record {
    fn extension_id(&self) -> &str {
        "example.health"
    }
    fn surface_version(&self) -> u32 {
        SURFACE_VERSION
    }
}
impl LaunchLifecycle for Record {
    fn prepare(&self, _: &LaunchView, _: Instant) -> Result<Box<dyn PreparedStart>, Decision> {
        Ok(Box::new(RecordGuard {
            events: self.0.clone(),
            tries: AtomicBool::new(false),
        }))
    }
}
struct RecordGuard {
    events: UnboundedSender<Event>,
    tries: AtomicBool,
}
#[derive(Debug, PartialEq)]
enum Event {
    Attach(EngineProcess),
    Ready(EngineProcess),
    Finish(LaunchEnd),
}
impl PreparedStart for RecordGuard {
    fn observes_readiness(&self) -> bool {
        true
    }
    fn attach(&self, p: EngineProcess, _: Instant) -> Result<(), Decision> {
        self.events.send(Event::Attach(p)).unwrap();
        Ok(())
    }
    fn ready(&self, p: EngineProcess, _: Instant) -> bool {
        self.events.send(Event::Ready(p)).unwrap();
        self.tries.swap(true, Ordering::SeqCst)
    }
    fn finished(self: Box<Self>, end: LaunchEnd) {
        self.events.send(Event::Finish(end)).unwrap();
    }
}

#[tokio::test]
async fn only_a_healthy_owned_connection_notifies_the_attached_guard() {
    let dir = crate::commands::models::test_dirs::TempDir::new("owned-readiness");
    let unrelated = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut cmd = tokio::process::Command::new(std::env::current_exe().unwrap());
    cmd.args([
        "--exact",
        "launch_policy::lifecycle::tests::readiness::http_fixture",
    ])
    .env("ION_TEST_READY_DIR", dir.path())
    .env("ION_TEST_READY_PORT", port.to_string());
    let mut view = LaunchView::for_test();
    view.engine = "llamacpp".into();
    view.config.port = port;
    let (events, mut observed) = unbounded_channel();
    let ext = Extensions::none().with_lifecycle(Arc::new(Record(events)));
    let mut child = start(&ext, Admitted::for_test_with_view(cmd, view))
        .await
        .unwrap_or_else(|_| panic!("fixture engine did not start"));
    async fn next(rx: &mut UnboundedReceiver<Event>) -> Event {
        tokio::time::timeout(PATIENT, rx.recv())
            .await
            .unwrap()
            .unwrap()
    }
    let Event::Attach(identity) = next(&mut observed).await else {
        panic!("missing attached engine")
    };
    let unrelated_port = unrelated.local_addr().unwrap().port();
    let wrong_probe = tokio::spawn(async move {
        crate::commands::server::owned_windows_health("127.0.0.1", unrelated_port, identity).await
    });
    let (mut peer, _) = tokio::time::timeout(PATIENT, unrelated.accept())
        .await
        .unwrap()
        .unwrap();
    let mut byte = [0u8];
    use tokio::io::AsyncReadExt;
    assert_eq!(
        tokio::time::timeout(PATIENT, peer.read(&mut byte))
            .await
            .unwrap()
            .unwrap(),
        0
    );
    drop(peer);
    drop(unrelated);
    assert_eq!(wrong_probe.await.unwrap(), Some(false));
    assert!(observed.try_recv().is_err());
    fs::write(dir.path().join("bind"), []).unwrap();
    tokio::time::timeout(PATIENT, async {
        while fs::read_to_string(dir.path().join("last_status"))
            .ok()
            .as_deref()
            != Some("503 Unavailable")
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert!(observed.try_recv().is_err());
    let mut wrong = identity;
    wrong.windows_creation_time = identity.windows_creation_time.map(|t| t + 1);
    assert_eq!(
        crate::commands::server::owned_windows_health("127.0.0.1", port, wrong).await,
        None
    );
    fs::write(dir.path().join("healthy"), []).unwrap();
    for _ in 0..2 {
        assert_eq!(next(&mut observed).await, Event::Ready(identity));
    }
    fs::write(dir.path().join("finish"), []).unwrap();
    assert!(tokio::time::timeout(PATIENT, child.wait())
        .await
        .unwrap()
        .unwrap()
        .success());
    child.finish().await;
    assert_eq!(
        next(&mut observed).await,
        Event::Finish(LaunchEnd::Exited(identity))
    );
}
