//! Linux credentials are sent only on the established stream proven to belong
//! to the retained process identity. A PID/listening port alone is insufficient.
pub(super) use super::pinned_http::Reply;
use super::pinned_http::{send_target, Target};
use crate::state::ServerSlot;
use std::fs::{self, File};
use std::future::Future;
use std::io::{self, Read};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::sync::Mutex;

const PROBE_TIMEOUT: Duration = Duration::from_secs(2);
const PROC_LIMIT: u64 = 4 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Identity {
    generation: u64,
    pid: u32,
}

fn identity(slot: &ServerSlot, host: &str, port: u16) -> Option<Identity> {
    let current = slot.current.as_ref()?;
    if *current.exited.borrow()
        || current.exited.has_changed().is_err()
        || !super::managed_probe_matches(&slot.snapshot(), host, port)
    {
        return None;
    }
    Some(Identity {
        generation: current.id,
        pid: current.pid?,
    })
}

pub(crate) struct ProcessPin {
    fd: OwnedFd,
    pid: u32,
    start: u64,
}
impl ProcessPin {
    pub(crate) fn open(pid: u32) -> Option<Self> {
        // A pidfd remains tied to one process even after a numeric PID is reused.
        // Unsupported kernels fail closed and retain the anonymous status probe.
        let raw = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
        if raw < 0 {
            return None;
        }
        let fd = unsafe { OwnedFd::from_raw_fd(raw as i32) };
        let pin = Self {
            fd,
            pid,
            start: process_start(pid)?,
        };
        pin.running().then_some(pin)
    }
    fn running(&self) -> bool {
        let mut descriptor = libc::pollfd {
            fd: self.fd.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        (unsafe { libc::poll(&mut descriptor, 1, 0) == 0 })
            && process_start(self.pid) == Some(self.start)
    }
    /// Whether the process has ended, reaped or not. False when the pidfd
    /// cannot be read, unlike `!running()`.
    pub(crate) fn ended(&self) -> bool {
        let mut descriptor = libc::pollfd {
            fd: self.fd.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        (unsafe { libc::poll(&mut descriptor, 1, 0) == 1 })
            && descriptor.revents & libc::POLLIN != 0
    }
    /// Signals this process and never a later one with its pid.
    pub(crate) fn signal(&self, signal: i32) -> io::Result<()> {
        let sent = unsafe {
            libc::syscall(
                libc::SYS_pidfd_send_signal,
                self.fd.as_raw_fd(),
                signal,
                std::ptr::null::<libc::siginfo_t>(),
                0,
            )
        };
        let error = io::Error::last_os_error();
        if sent == 0 || error.raw_os_error() == Some(libc::ESRCH) {
            Ok(())
        } else {
            Err(error)
        }
    }
}

fn bounded_text(path: impl AsRef<std::path::Path>) -> io::Result<String> {
    let file = File::open(path)?;
    let mut text = String::new();
    file.take(PROC_LIMIT + 1).read_to_string(&mut text)?;
    if text.len() as u64 > PROC_LIMIT {
        return Err(io::Error::other("process evidence exceeded its limit"));
    }
    Ok(text)
}

fn stat_start(text: &str) -> Option<u64> {
    // comm may contain spaces or closing parentheses; fields after its final
    // ')' begin at field3. starttime is field22, hence index19 in this suffix.
    text.rsplit_once(')')?
        .1
        .split_whitespace()
        .nth(19)?
        .parse()
        .ok()
}
pub(crate) fn process_start(pid: u32) -> Option<u64> {
    stat_start(&bounded_text(format!("/proc/{pid}/stat")).ok()?)
}

fn loopback_addresses(host: &str, port: u16) -> Vec<SocketAddr> {
    let host = super::probe_host(host);
    if host.eq_ignore_ascii_case("localhost") {
        return vec![
            SocketAddr::new(Ipv6Addr::LOCALHOST.into(), port),
            SocketAddr::new(Ipv4Addr::LOCALHOST.into(), port),
        ];
    }
    host.parse::<IpAddr>()
        .ok()
        .filter(IpAddr::is_loopback)
        .map(|ip| vec![SocketAddr::new(ip, port)])
        .unwrap_or_default()
}

fn proc_address(text: &str) -> Option<SocketAddr> {
    let (address, port) = text.split_once(':')?;
    let port = u16::from_str_radix(port, 16).ok()?;
    let ip = match address.len() {
        8 => IpAddr::V4(Ipv4Addr::from(
            u32::from_str_radix(address, 16).ok()?.to_ne_bytes(),
        )),
        32 => {
            let mut bytes = [0u8; 16];
            for (index, chunk) in address.as_bytes().chunks_exact(8).enumerate() {
                let word = u32::from_str_radix(std::str::from_utf8(chunk).ok()?, 16).ok()?;
                bytes[index * 4..index * 4 + 4].copy_from_slice(&word.to_ne_bytes());
            }
            IpAddr::V6(Ipv6Addr::from(bytes))
        }
        _ => return None,
    };
    Some(SocketAddr::new(ip, port))
}

fn established_inode(text: &str, local: SocketAddr, peer: SocketAddr) -> Option<u64> {
    let mut found = None;
    for row in text.lines().skip(1) {
        let fields: Vec<_> = row.split_whitespace().collect();
        if fields.len() < 10 || fields[3] != "01" {
            continue;
        }
        if proc_address(fields[1]) == Some(peer) && proc_address(fields[2]) == Some(local) {
            let inode = fields[9].parse::<u64>().ok().filter(|n| *n != 0)?;
            if found.replace(inode).is_some() {
                return None;
            }
        }
    }
    found
}

fn owns_connection(pid: u32, local: SocketAddr, peer: SocketAddr) -> bool {
    let table = if local.is_ipv4() && peer.is_ipv4() {
        "tcp"
    } else if local.is_ipv6() && peer.is_ipv6() {
        "tcp6"
    } else {
        return false;
    };
    let Ok(text) = bounded_text(format!("/proc/{pid}/net/{table}")) else {
        return false;
    };
    let Some(inode) = established_inode(&text, local, peer) else {
        return false;
    };
    let Ok(entries) = fs::read_dir(format!("/proc/{pid}/fd")) else {
        return false;
    };
    let expected = format!("socket:[{inode}]");
    for (index, entry) in entries.enumerate() {
        if index >= 65_536 {
            return false;
        }
        let Ok(entry) = entry else {
            return false;
        };
        if fs::read_link(entry.path())
            .ok()
            .is_some_and(|link| link.as_os_str() == std::ffi::OsStr::new(&expected))
        {
            return true;
        }
    }
    false
}

pub(super) async fn probe(
    root: &crate::paths::DataRoot,
    host: &str,
    port: u16,
    slot: Arc<Mutex<ServerSlot>>,
) -> Option<Reply> {
    let root = root.clone();
    probe_with_key_source(host, port, slot, async {
        tokio::task::spawn_blocking(move || crate::engine_key::read_existing_key(&root))
            .await
            .ok()
            .and_then(Result::ok)
            .flatten()
    })
    .await
}

async fn probe_with_key_source(
    host: &str,
    port: u16,
    slot: Arc<Mutex<ServerSlot>>,
    key_source: impl Future<Output = Option<String>>,
) -> Option<Reply> {
    probe_target_with_key_source(host, port, slot, None, Target::Models, key_source).await
}

pub(super) async fn observe_slots(
    root: &crate::paths::DataRoot,
    host: &str,
    port: u16,
    slot: Arc<Mutex<ServerSlot>>,
    server_id: u64,
) -> Option<Reply> {
    let root = root.clone();
    probe_target_with_key_source(host, port, slot, Some(server_id), Target::Slots, async {
        tokio::task::spawn_blocking(move || crate::engine_key::read_existing_key(&root))
            .await
            .ok()?
            .ok()
            .flatten()
    })
    .await
}

async fn probe_target_with_key_source(
    host: &str,
    port: u16,
    slot: Arc<Mutex<ServerSlot>>,
    server_id: Option<u64>,
    target: Target,
    key_source: impl Future<Output = Option<String>>,
) -> Option<Reply> {
    tokio::time::timeout(PROBE_TIMEOUT, async {
        let (expected, process) = {
            let guard = slot.lock().await;
            (
                identity(&guard, host, port)?,
                guard.current.as_ref()?.process_pin.clone()?,
            )
        };
        if server_id.is_some_and(|id| id != expected.generation) {
            return None;
        }
        if process.pid != expected.pid || !process.running() {
            return None;
        }
        let mut connected = None;
        for address in loopback_addresses(host, port) {
            if let Ok(stream) = TcpStream::connect(address).await {
                connected = Some(stream);
                break;
            }
        }
        let stream = connected?;
        let local = stream.local_addr().ok()?;
        let peer = stream.peer_addr().ok()?;
        if !local.ip().is_loopback() || !peer.ip().is_loopback() {
            return None;
        }
        // A completed TCP handshake can precede accept(), at which point Linux
        // has not assigned the accepted socket an inode/fd yet. Retry evidence
        // briefly on this same stream; never reconnect or relax ownership.
        let mut owned = false;
        for attempt in 0..6 {
            if !process.running() || identity(&*slot.lock().await, host, port) != Some(expected) {
                return None;
            }
            if tokio::task::spawn_blocking(move || owns_connection(expected.pid, local, peer))
                .await
                .ok()?
            {
                owned = true;
                break;
            }
            if attempt < 5 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
        if !owned {
            return None;
        }
        if !process.running() || identity(&*slot.lock().await, host, port) != Some(expected) {
            return None;
        }
        // The credential is not even read until the exact retained TCP
        // connection's reverse tuple/inode is owned by our retained process.
        let key = key_source.await?;
        if !process.running() || identity(&*slot.lock().await, host, port) != Some(expected) {
            return None;
        }
        let reply = send_target(stream, host, port, &key, target).await?;
        if !process.running() || identity(&*slot.lock().await, host, port) != Some(expected) {
            return None;
        }
        Some(reply)
    })
    .await
    .ok()
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::server::ServerConfig;
    use crate::state::{ServerHandle, ServerPhase};
    use std::process::{Child, Stdio};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Instant;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpSocket};
    use tokio::sync::{mpsc, watch, Notify};

    fn serving(pid: u32, address: SocketAddr) -> (Arc<Mutex<ServerSlot>>, watch::Sender<bool>) {
        let (kill, _) = mpsc::unbounded_channel();
        let (exited, receiver) = watch::channel(false);
        let slot = ServerSlot {
            last_id: 1,
            next_generation: 0,
            last_stop: None,
            current: Some(ServerHandle {
                id: 1,
                pid: Some(pid),
                windows_creation_time: None,
                process_pin: ProcessPin::open(pid).map(Arc::new),
                phase: ServerPhase::Ready,
                stop_error: None,
                kill_tx: Some(kill),
                stop_requested: false,
                stop_reason: None,
                exited: receiver,
                readiness: Default::default(),
                launch: None,
                model_files: Vec::new(),
                config: ServerConfig {
                    preset_id: None,
                    model_path: "fixture.gguf".into(),
                    host: address.ip().to_string(),
                    port: address.port(),
                    ctx_size: None,
                    n_gpu_layers: None,
                    threads: None,
                    extra_args: None,
                    advanced: None,
                    extensions: crate::launch_policy::ExtensionValues::new(),
                },
            }),
        };
        (Arc::new(Mutex::new(slot)), exited)
    }

    async fn capture(mut stream: TcpStream, response: Vec<u8>) -> String {
        let mut bytes = Vec::new();
        while !bytes.ends_with(b"\r\n\r\n") && bytes.len() < 8192 {
            let mut byte = [0u8];
            match stream.read(&mut byte).await {
                Ok(1) => bytes.push(byte[0]),
                _ => break,
            }
        }
        if !bytes.is_empty() {
            let _ = stream.write_all(&response).await;
        }
        String::from_utf8(bytes).unwrap()
    }

    fn response(body: &str) -> Vec<u8> {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }

    #[tokio::test]
    async fn verified_ipv4_and_ipv6_connections_receive_the_fixture_key() {
        for bind in ["127.0.0.1:0", "[::1]:0"] {
            let listener = TcpListener::bind(bind).await.unwrap();
            let address = listener.local_addr().unwrap();
            let (slot, _alive) = serving(std::process::id(), address);
            let task = tokio::spawn(async move {
                let (stream, _) = listener.accept().await.unwrap();
                capture(stream, response(r#"{"data":[{"id":"fixture-alias"}]}"#)).await
            });
            let reply =
                probe_with_key_source(&address.ip().to_string(), address.port(), slot, async {
                    Some("fixture-secret".into())
                })
                .await
                .unwrap();
            assert_eq!(reply.status, 200);
            assert_eq!(
                super::super::model_id_from_bytes(&reply.body)
                    .unwrap()
                    .as_deref(),
                Some("fixture-alias")
            );
            let request = task.await.unwrap().to_ascii_lowercase();
            assert!(request.contains("authorization: bearer fixture-secret\r\n"));
            assert!(request.starts_with("get /v1/models http/1.1\r\n"));
        }
    }

    struct Sleeper(Child);
    impl Drop for Sleeper {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn other_process() -> Sleeper {
        Sleeper(
            std::process::Command::new("/bin/sleep")
                .arg("15")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        )
    }
    #[tokio::test]
    async fn a_different_live_pid_cannot_receive_or_trigger_a_key_read() {
        let _forks = super::super::FORKS.read().await;
        let sleeper = other_process();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (slot, _alive) = serving(sleeper.0.id(), address);
        let task = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            capture(stream, response("{}")).await
        });
        let read = Arc::new(AtomicBool::new(false));
        let attempted = read.clone();
        assert!(
            probe_with_key_source("127.0.0.1", address.port(), slot, async move {
                attempted.store(true, Ordering::SeqCst);
                Some("fixture-secret".into())
            })
            .await
            .is_none()
        );
        assert!(!read.load(Ordering::SeqCst));
        assert_eq!(task.await.unwrap(), "");
    }

    #[tokio::test]
    async fn changing_generation_after_owner_proof_sends_no_request() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (slot, _alive) = serving(std::process::id(), address);
        let changed = slot.clone();
        let task = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            capture(stream, response("{}")).await
        });
        assert!(
            probe_with_key_source("127.0.0.1", address.port(), slot, async move {
                changed.lock().await.current.as_mut().unwrap().id += 1;
                Some("fixture-secret".into())
            })
            .await
            .is_none()
        );
        assert_eq!(task.await.unwrap(), "");
    }

    #[tokio::test]
    async fn a_reaped_identity_cannot_authorize_a_live_replacement_pid() {
        let _forks = super::super::FORKS.read().await;
        let mut sleeper = other_process();
        let original = Arc::new(ProcessPin::open(sleeper.0.id()).unwrap());
        sleeper.0.kill().unwrap();
        sleeper.0.wait().unwrap();
        assert!(!original.running());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (slot, _alive) = serving(std::process::id(), address);
        // Model a stale slot/replacement: the retained spawn identity must win
        // over a currently live PID and listening port. Never reopen that PID.
        slot.lock().await.current.as_mut().unwrap().process_pin = Some(original);
        let read = AtomicBool::new(false);
        assert!(
            probe_with_key_source("127.0.0.1", address.port(), slot, async {
                read.store(true, Ordering::SeqCst);
                Some("fixture-secret".into())
            })
            .await
            .is_none()
        );
        assert!(!read.load(Ordering::SeqCst));
        assert!(
            tokio::time::timeout(Duration::from_millis(50), listener.accept())
                .await
                .is_err()
        );
    }

    fn reusable_listener(address: SocketAddr) -> TcpListener {
        let socket = TcpSocket::new_v4().unwrap();
        socket.set_reuseaddr(true).unwrap();
        socket.bind(address).unwrap();
        socket.listen(1).unwrap()
    }

    #[tokio::test]
    async fn replacing_a_verified_listener_cannot_receive_a_reconnected_key() {
        let _forks = super::super::FORKS.write().await;
        let listener = reusable_listener("127.0.0.1:0".parse().unwrap());
        let address = listener.local_addr().unwrap();
        let (slot, _alive) = serving(std::process::id(), address);
        let verified = Arc::new(Notify::new());
        let resume = Arc::new(Notify::new());
        let (ready, proceed) = (verified.clone(), resume.clone());
        let task = tokio::spawn(async move {
            probe_with_key_source("127.0.0.1", address.port(), slot, async move {
                ready.notify_one();
                proceed.notified().await;
                Some("fixture-secret".into())
            })
            .await
        });
        let (stream, _) = listener.accept().await.unwrap();
        tokio::time::timeout(Duration::from_secs(1), verified.notified())
            .await
            .unwrap();
        drop(stream);
        drop(listener);
        let replacement = reusable_listener(address);
        resume.notify_one();
        assert!(task.await.unwrap().is_none());
        assert!(
            tokio::time::timeout(Duration::from_millis(100), replacement.accept())
                .await
                .is_err(),
            "The probe must never reconnect to the replacement listener"
        );
    }

    #[tokio::test]
    async fn an_oversized_authenticated_model_list_is_refused() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (slot, _alive) = serving(std::process::id(), address);
        let task = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            capture(
                stream,
                response(&"x".repeat(super::super::MODEL_LIST_LIMIT + 1)),
            )
            .await
        });
        assert!(
            probe_with_key_source("127.0.0.1", address.port(), slot, async {
                Some("fixture-secret".into())
            })
            .await
            .is_none()
        );
        assert!(task.await.unwrap().contains("fixture-secret"));
    }

    #[tokio::test]
    async fn the_probe_deadline_cancels_the_connection_without_detaching_it() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (slot, _alive) = serving(std::process::id(), address);
        let task = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut data = Vec::new();
            // Deliberately never reply. A cancelled probe must close its end.
            stream.read_to_end(&mut data).await.unwrap();
            data
        });
        let started = Instant::now();
        assert!(
            probe_with_key_source("127.0.0.1", address.port(), slot, async {
                Some("fixture-secret".into())
            })
            .await
            .is_none()
        );
        // Without the deadline it would never end. A busy machine may be late.
        assert!(started.elapsed() < PROBE_TIMEOUT + Duration::from_secs(10));
        let bytes = tokio::time::timeout(Duration::from_secs(10), task)
            .await
            .unwrap()
            .unwrap();
        assert!(String::from_utf8(bytes).unwrap().contains("fixture-secret"));
    }

    #[test]
    fn proc_tables_require_the_exact_established_reverse_tuple() {
        let local = "127.0.0.1:40000".parse().unwrap();
        let peer = "127.0.0.1:8080".parse().unwrap();
        let row = "header\n0: 0100007F:1F90 0100007F:9C40 01 0:0 0:0 0 1000 0 4242\n";
        assert_eq!(established_inode(row, local, peer), Some(4242));
        assert_eq!(
            established_inode(&row.replace(" 01 ", " 0A "), local, peer),
            None
        );
        assert_eq!(established_inode(row, peer, local), None);
        assert_eq!(
            established_inode(&(row.to_owned() + row.lines().nth(1).unwrap()), local, peer),
            None
        );
        assert_eq!(
            proc_address("00000000000000000000000001000000:1F90"),
            Some("[::1]:8080".parse().unwrap())
        );
        assert!(loopback_addresses("example.com", 8080).is_empty());
        assert_eq!(loopback_addresses("LOCALHOST", 8080).len(), 2);
    }
    #[test]
    fn proc_start_parser_handles_spaces_and_parentheses_in_process_name() {
        let text = format!("123 (fixture (name)) S {} 98765", vec!["0"; 18].join(" "));
        assert_eq!(stat_start(&text), Some(98765));
        assert_eq!(stat_start("invalid"), None);
    }
    #[tokio::test]
    async fn slot_observation_requires_requested_generation_before_key_read() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (slot, _alive) = serving(std::process::id(), address);
        assert!(probe_target_with_key_source(
            "127.0.0.1",
            address.port(),
            slot,
            Some(999),
            Target::Slots,
            async { panic!("stale generation must not read a key") }
        )
        .await
        .is_none());
        assert!(
            tokio::time::timeout(Duration::from_millis(50), listener.accept())
                .await
                .is_err(),
            "a stale generation must be rejected before connecting"
        );
    }

    #[tokio::test]
    async fn slots_use_owned_connection_and_discard_generation_changed_during_response() {
        for change_generation in [false, true] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let (slot, _alive) = serving(std::process::id(), address);
            let changed = slot.clone();
            let server = tokio::spawn(async move {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut bytes = Vec::new();
                while !bytes.ends_with(b"\r\n\r\n") && bytes.len() < 8192 {
                    let mut byte = [0];
                    if stream.read(&mut byte).await.unwrap_or(0) != 1 {
                        break;
                    }
                    bytes.push(byte[0]);
                }
                if change_generation {
                    changed.lock().await.current.as_mut().unwrap().id += 1;
                }
                stream.write_all(&response("[]")).await.unwrap();
                String::from_utf8(bytes).unwrap()
            });
            let reply = probe_target_with_key_source(
                "127.0.0.1",
                address.port(),
                slot,
                Some(1),
                Target::Slots,
                async { Some("fixture-secret".into()) },
            )
            .await;
            let request = server.await.unwrap();
            assert!(request.starts_with("GET /slots HTTP/1.1"));
            assert!(request
                .to_lowercase()
                .contains("authorization: bearer fixture-secret"));
            assert_eq!(reply.is_some(), !change_generation);
        }
    }

    #[tokio::test]
    async fn slots_responses_enforce_size_and_never_follow_redirects() {
        let redirected = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let redirect_address = redirected.local_addr().unwrap();
        for payload in [
            response(&"x".repeat(super::super::pinned_http::SLOTS_LIMIT + 1)),
            format!("HTTP/1.1 302 Found\r\nLocation: http://{redirect_address}/slots\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").into_bytes(),
            b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let (slot, _alive) = serving(std::process::id(), address);
            let server = tokio::spawn(async move {
                let (stream, _) = listener.accept().await.unwrap();
                capture(stream, payload).await
            });
            let reply = probe_target_with_key_source("127.0.0.1", address.port(), slot, Some(1),
                Target::Slots, async { Some("fixture-secret".into()) }).await;
            assert!(reply.is_none_or(|r| r.status != 200 && r.body.is_empty()));
            assert!(server.await.unwrap().starts_with("GET /slots HTTP/1.1"));
        }
        assert!(
            tokio::time::timeout(Duration::from_millis(50), redirected.accept())
                .await
                .is_err(),
            "the authenticated probe must never connect to a redirect target"
        );
    }
}
