//! Authenticated Windows probes use the exact TCP connection whose peer PID
//! was verified. Reconnecting after checking a listener would disclose the
//! key if another process acquired that port in between.
use std::ffi::OsString;
use std::future::Future;
use std::io;
use std::mem::{offset_of, size_of};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::TcpStream;
use tokio::sync::Mutex;
use windows_sys::Win32::Foundation::{
    ERROR_INSUFFICIENT_BUFFER, ERROR_NO_MORE_FILES, INVALID_HANDLE_VALUE, WAIT_TIMEOUT,
};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCP6TABLE_OWNER_PID, MIB_TCPROW_OWNER_PID,
    MIB_TCPTABLE_OWNER_PID, MIB_TCP_STATE_ESTAB, MIB_TCP_STATE_LISTEN, TCP_TABLE_CLASS,
    TCP_TABLE_OWNER_PID_CONNECTIONS, TCP_TABLE_OWNER_PID_LISTENER,
};
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, WaitForSingleObject, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
};

use crate::state::ServerSlot;

const PROBE_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_TABLE_BYTES: usize = 16 * 1024 * 1024;

pub(super) use super::pinned_http::Reply;
use super::pinned_http::{send_target, Target};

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

/// An open handle to one process: while ion holds it, that process's id is
/// not given to another process.
pub(super) struct ProcessPin(OwnedHandle);

impl ProcessPin {
    pub(super) fn open(pid: u32) -> Option<Self> {
        // Keep the original process object for exit checks; never reopen a PID
        // after connecting and mistake a replacement process for that object.
        let handle = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                pid,
            )
        };
        if handle.is_null() {
            return None;
        }
        // SAFETY: OpenProcess returned a new owned process handle.
        Some(Self(unsafe { OwnedHandle::from_raw_handle(handle) }))
    }

    pub(super) fn running(&self) -> bool {
        // SAFETY: the owned handle is live and was opened for synchronization.
        unsafe { WaitForSingleObject(self.0.as_raw_handle(), 0) == WAIT_TIMEOUT }
    }

    /// The process's creation time, in FILETIME ticks.
    pub(super) fn birth(&self) -> Option<u64> {
        use windows_sys::Win32::{Foundation::FILETIME, System::Threading::GetProcessTimes};
        let [mut birth, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
        let ok = unsafe {
            GetProcessTimes(
                self.0.as_raw_handle(),
                &mut birth,
                &mut end,
                &mut kernel,
                &mut user,
            )
        };
        (ok != 0).then(|| (u64::from(birth.dwHighDateTime) << 32) | u64::from(birth.dwLowDateTime))
    }

    /// The process's program, as a Win32 path.
    pub(super) fn image(&self) -> Option<PathBuf> {
        let mut buffer = vec![0u16; 32_768];
        let mut size = buffer.len() as u32;
        // SAFETY: the owned handle is live and was opened for limited queries;
        // the buffer holds `size` UTF-16 units.
        let ok = unsafe {
            QueryFullProcessImageNameW(
                self.0.as_raw_handle(),
                PROCESS_NAME_WIN32,
                buffer.as_mut_ptr(),
                &mut size,
            )
        };
        let name = buffer.get(..size as usize).filter(|_| ok != 0)?;
        Some(PathBuf::from(OsString::from_wide(name)))
    }
}

/// The process listening on `host`'s address at `port`: the owner of the
/// first LISTEN row whose port matches and whose address is one `host` names
/// or that family's unspecified address. `localhost` names 127.0.0.1 and ::1,
/// an IP literal names itself, and any other name names none, with no lookup.
pub(super) fn listener_owner(host: &str, port: u16) -> io::Result<Option<u32>> {
    let host = super::bare_host(host);
    let addresses: Vec<IpAddr> = if host.eq_ignore_ascii_case("localhost") {
        vec![Ipv4Addr::LOCALHOST.into(), Ipv6Addr::LOCALHOST.into()]
    } else {
        match host.parse::<IpAddr>() {
            Ok(ip) => vec![ip],
            Err(_) => return Ok(None),
        }
    };
    if addresses.iter().any(IpAddr::is_ipv4) {
        let table = tcp_table(AF_INET as u32, TCP_TABLE_OWNER_PID_LISTENER)?;
        let rows =
            table_rows::<MIB_TCPROW_OWNER_PID>(&table, offset_of!(MIB_TCPTABLE_OWNER_PID, table))?;
        if let Some(pid) = owner_in(rows.iter().map(Listener::from), &addresses, port) {
            return Ok(Some(pid));
        }
    }
    if addresses.iter().any(IpAddr::is_ipv6) {
        let table = tcp_table(AF_INET6 as u32, TCP_TABLE_OWNER_PID_LISTENER)?;
        let rows = table_rows::<MIB_TCP6ROW_OWNER_PID>(
            &table,
            offset_of!(MIB_TCP6TABLE_OWNER_PID, table),
        )?;
        if let Some(pid) = owner_in(rows.iter().map(Listener::from), &addresses, port) {
            return Ok(Some(pid));
        }
    }
    Ok(None)
}

/// One row of a TCP ownership table, decoded from its native record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Listener {
    state: u32,
    address: IpAddr,
    port: u16,
    pid: u32,
}

impl From<&MIB_TCPROW_OWNER_PID> for Listener {
    fn from(row: &MIB_TCPROW_OWNER_PID) -> Self {
        Self {
            state: row.dwState,
            address: Ipv4Addr::from(row.dwLocalAddr.to_ne_bytes()).into(),
            port: u16::from_be(row.dwLocalPort as u16),
            pid: row.dwOwningPid,
        }
    }
}

impl From<&MIB_TCP6ROW_OWNER_PID> for Listener {
    fn from(row: &MIB_TCP6ROW_OWNER_PID) -> Self {
        Self {
            state: row.dwState,
            address: Ipv6Addr::from(row.ucLocalAddr).into(),
            port: u16::from_be(row.dwLocalPort as u16),
            pid: row.dwOwningPid,
        }
    }
}

/// The owner of the first LISTEN row at `port` whose address is one of
/// `addresses` or its family's unspecified address, which covers them all.
fn owner_in(
    rows: impl IntoIterator<Item = Listener>,
    addresses: &[IpAddr],
    port: u16,
) -> Option<u32> {
    rows.into_iter()
        .find(|row| {
            row.state == MIB_TCP_STATE_LISTEN as u32
                && row.port == port
                && (row.address.is_unspecified() || addresses.contains(&row.address))
        })
        .map(|row| row.pid)
}

/// The id of the process that started `pid`, from a process snapshot; `None`
/// when no process in the snapshot has that id.
pub(super) fn parent_pid(pid: u32) -> io::Result<Option<u32>> {
    // SAFETY: a process snapshot takes no pointers.
    let handle = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: CreateToolhelp32Snapshot returned a new owned handle.
    let snapshot = unsafe { OwnedHandle::from_raw_handle(handle) };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: the snapshot handle is live and `entry` carries its own size.
    let mut found = unsafe { Process32FirstW(snapshot.as_raw_handle(), &mut entry) };
    while found != 0 {
        if entry.th32ProcessID == pid {
            return Ok(Some(entry.th32ParentProcessID));
        }
        // SAFETY: as above.
        found = unsafe { Process32NextW(snapshot.as_raw_handle(), &mut entry) };
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(ERROR_NO_MORE_FILES as i32) {
        Ok(None)
    } else {
        Err(error)
    }
}

/// Only built-in loopback addresses are resolved. A modified DNS/hosts entry
/// for localhost must not send the credential off this machine.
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
        let expected = identity(&*slot.lock().await, host, port)?;
        if server_id.is_some_and(|id| id != expected.generation) {
            return None;
        }
        let process = ProcessPin::open(expected.pid)?;
        if !process.running() || identity(&*slot.lock().await, host, port) != Some(expected) {
            return None;
        }
        let stream = owned_stream(host, port, expected.pid).await?;

        // No credential is read until a connection to the managed process is
        // proven. This exact stream is retained through the HTTP request.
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

async fn owned_stream(host: &str, port: u16, pid: u32) -> Option<TcpStream> {
    let mut connected = None;
    for address in loopback_addresses(host, port) {
        // TcpSocket creates a non-inheritable Windows handle before connecting.
        // Starting another child cannot keep a cancelled probe's socket open.
        let socket = match address {
            SocketAddr::V4(_) => tokio::net::TcpSocket::new_v4(),
            SocketAddr::V6(_) => tokio::net::TcpSocket::new_v6(),
        };
        let Ok(socket) = socket else {
            continue;
        };
        if let Ok(stream) = socket.connect(address).await {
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
    let owner = tokio::task::spawn_blocking(move || connection_owner(local, peer))
        .await
        .ok()?
        .ok()??;
    if owner != pid {
        return None;
    }

    Some(stream)
}

/// Only the same live Windows process and its established loopback connection
/// can supply the health response. No credentials or redirects are involved.
pub(crate) async fn owned_windows_health(
    host: &str,
    port: u16,
    child: crate::launch_policy::EngineProcess,
) -> Option<bool> {
    let birth = child.windows_creation_time?;
    let process = ProcessPin::open(child.pid)?;
    if process.birth() != Some(birth)
        || !process.running()
        || loopback_addresses(host, port).is_empty()
    {
        return None;
    }
    let healthy = tokio::time::timeout(PROBE_TIMEOUT, async {
        let Some(stream) = owned_stream(host, port, child.pid).await else {
            return false;
        };
        process.running() && super::pinned_http::healthy_on_stream(stream, host, port).await
    })
    .await
    .unwrap_or(false);
    process.running().then_some(healthy)
}

/// Query the server side of this established connection, not a reusable
/// listening port. Native rows use network-order address/port fields.
fn connection_owner(local: SocketAddr, peer: SocketAddr) -> io::Result<Option<u32>> {
    match (local, peer) {
        (SocketAddr::V4(local), SocketAddr::V4(peer)) => {
            let table = tcp_table(AF_INET as u32, TCP_TABLE_OWNER_PID_CONNECTIONS)?;
            Ok(table_rows::<MIB_TCPROW_OWNER_PID>(
                &table,
                offset_of!(MIB_TCPTABLE_OWNER_PID, table),
            )?
            .into_iter()
            .find(|row| {
                row.dwState == MIB_TCP_STATE_ESTAB as u32
                    && Ipv4Addr::from(row.dwLocalAddr.to_ne_bytes()) == *peer.ip()
                    && Ipv4Addr::from(row.dwRemoteAddr.to_ne_bytes()) == *local.ip()
                    && u16::from_be(row.dwLocalPort as u16) == peer.port()
                    && u16::from_be(row.dwRemotePort as u16) == local.port()
            })
            .map(|row| row.dwOwningPid))
        }
        (SocketAddr::V6(local), SocketAddr::V6(peer)) => {
            let table = tcp_table(AF_INET6 as u32, TCP_TABLE_OWNER_PID_CONNECTIONS)?;
            Ok(table_rows::<MIB_TCP6ROW_OWNER_PID>(
                &table,
                offset_of!(MIB_TCP6TABLE_OWNER_PID, table),
            )?
            .into_iter()
            .find(|row| {
                row.dwState == MIB_TCP_STATE_ESTAB as u32
                    && Ipv6Addr::from(row.ucLocalAddr) == *peer.ip()
                    && Ipv6Addr::from(row.ucRemoteAddr) == *local.ip()
                    && u32::from_be(row.dwLocalScopeId) == peer.scope_id()
                    && u32::from_be(row.dwRemoteScopeId) == local.scope_id()
                    && u16::from_be(row.dwLocalPort as u16) == peer.port()
                    && u16::from_be(row.dwRemotePort as u16) == local.port()
            })
            .map(|row| row.dwOwningPid))
        }
        _ => Ok(None),
    }
}

fn tcp_table(family: u32, class: TCP_TABLE_CLASS) -> io::Result<Vec<u8>> {
    let mut required = 0u32;
    // SAFETY: a null buffer requests the native byte count.
    let mut result =
        unsafe { GetExtendedTcpTable(std::ptr::null_mut(), &mut required, 0, family, class, 0) };
    for _ in 0..4 {
        if result != ERROR_INSUFFICIENT_BUFFER || required as usize > MAX_TABLE_BYTES {
            return Err(io::Error::other(
                "Cannot obtain bounded TCP ownership table",
            ));
        }
        // Native ABI alignment, including padding before the first row.
        let words = (required as usize).div_ceil(size_of::<usize>());
        let mut storage = vec![0usize; words];
        let capacity = storage.len() * size_of::<usize>();
        let mut used = capacity as u32;
        // SAFETY: storage is aligned, initialized and has the supplied capacity.
        result = unsafe {
            GetExtendedTcpTable(storage.as_mut_ptr().cast(), &mut used, 0, family, class, 0)
        };
        if result == 0 {
            if used as usize > capacity {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Invalid TCP table size",
                ));
            }
            // SAFETY: native output fits the initialized storage checked above.
            return Ok(unsafe {
                std::slice::from_raw_parts(storage.as_ptr().cast::<u8>(), used as usize)
            }
            .to_vec());
        }
        required = used;
    }
    Err(io::Error::other("TCP ownership table changed repeatedly"))
}

/// # Safety
///
/// Implementors are native ABI records for which every bit pattern is
/// valid. No references, bools or enums may be added to these records.
unsafe trait TcpRow: Copy {}
unsafe impl TcpRow for MIB_TCPROW_OWNER_PID {}
unsafe impl TcpRow for MIB_TCP6ROW_OWNER_PID {}

fn table_rows<T: TcpRow>(bytes: &[u8], offset: usize) -> io::Result<Vec<T>> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "Invalid TCP ownership table");
    let count = u32::from_ne_bytes(
        bytes
            .get(..4)
            .ok_or_else(invalid)?
            .try_into()
            .map_err(|_| invalid())?,
    ) as usize;
    let end = count
        .checked_mul(size_of::<T>())
        .and_then(|len| offset.checked_add(len))
        .ok_or_else(invalid)?;
    if end > bytes.len() || offset < 4 {
        return Err(invalid());
    }
    Ok((0..count)
        .map(|index| {
            // SAFETY: these Copy ABI rows have no invalid bit patterns; the count,
            // stride and range were checked. read_unaligned handles byte storage.
            unsafe {
                bytes
                    .as_ptr()
                    .add(offset + index * size_of::<T>())
                    .cast::<T>()
                    .read_unaligned()
            }
        })
        .collect())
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
    async fn an_owned_probe_socket_is_private_to_ion() {
        use std::os::windows::io::AsRawSocket;
        use windows_sys::Win32::Foundation::{GetHandleInformation, HANDLE_FLAG_INHERIT};
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (client, accepted) = tokio::join!(
            owned_stream("127.0.0.1", port, std::process::id()),
            listener.accept()
        );
        let _peer = accepted.unwrap();
        let client = client.unwrap();
        let mut flags = 0;
        assert_ne!(
            unsafe { GetHandleInformation(client.as_raw_socket() as _, &mut flags) },
            0
        );
        assert_eq!(flags & HANDLE_FLAG_INHERIT, 0);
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
        let mut cmd = std::process::Command::new(
            crate::process::system32("WindowsPowerShell/v1.0/powershell.exe").unwrap(),
        );
        crate::process::hide_console(&mut cmd);
        cmd.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Start-Sleep -Seconds 15",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
        Sleeper(cmd.spawn().unwrap())
    }

    #[tokio::test]
    async fn a_different_live_pid_cannot_receive_or_trigger_a_key_read() {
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

    fn reusable_listener(address: SocketAddr) -> TcpListener {
        let socket = TcpSocket::new_v4().unwrap();
        socket.set_reuseaddr(true).unwrap();
        socket.bind(address).unwrap();
        socket.listen(1).unwrap()
    }

    #[tokio::test]
    async fn replacing_a_verified_listener_cannot_receive_a_reconnected_key() {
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
            if let Err(error) = stream.read_to_end(&mut data).await {
                assert_eq!(error.kind(), io::ErrorKind::ConnectionReset);
            }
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
    fn table_parsing_checks_counts_and_loopback_resolution_never_uses_dns() {
        assert!(table_rows::<MIB_TCPROW_OWNER_PID>(&[], 4).is_err());
        assert!(table_rows::<MIB_TCPROW_OWNER_PID>(&u32::MAX.to_ne_bytes(), 4).is_err());
        assert!(table_rows::<MIB_TCPROW_OWNER_PID>(&0u32.to_ne_bytes(), 4)
            .unwrap()
            .is_empty());
        assert_eq!(loopback_addresses("LOCALHOST", 8080).len(), 2);
        assert_eq!(
            loopback_addresses("0.0.0.0", 8080),
            ["127.0.0.1:8080".parse().unwrap()]
        );
        assert!(loopback_addresses("example.com", 8080).is_empty());
        assert!(loopback_addresses("192.0.2.1", 8080).is_empty());
    }

    #[test]
    fn a_listener_on_every_address_covers_each_address_of_its_family() {
        let mut four: MIB_TCPROW_OWNER_PID = unsafe { std::mem::zeroed() };
        four.dwState = MIB_TCP_STATE_LISTEN as u32;
        four.dwLocalAddr = u32::from_ne_bytes([0, 0, 0, 0]);
        four.dwLocalPort = u32::from(8080u16.to_be());
        four.dwOwningPid = 41;
        let every = Listener::from(&four);
        assert_eq!(every.address, IpAddr::from(Ipv4Addr::UNSPECIFIED));
        assert_eq!(every.port, 8080);
        four.dwLocalAddr = u32::from_ne_bytes([127, 0, 0, 1]);
        // Windows does not promise that the port's upper 16 bits are zero.
        four.dwLocalPort |= 0xABCD_0000;
        four.dwOwningPid = 42;
        let loopback = Listener::from(&four);
        assert_eq!(loopback.address, IpAddr::from(Ipv4Addr::LOCALHOST));
        assert_eq!(loopback.port, 8080);
        let mut six: MIB_TCP6ROW_OWNER_PID = unsafe { std::mem::zeroed() };
        six.dwState = MIB_TCP_STATE_LISTEN as u32;
        six.dwLocalPort = u32::from(8080u16.to_be());
        six.dwOwningPid = 43;
        let every_six = Listener::from(&six);
        assert_eq!(every_six.address, IpAddr::from(Ipv6Addr::UNSPECIFIED));
        six.ucLocalAddr[15] = 1;
        six.dwOwningPid = 44;
        let loopback_six = Listener::from(&six);
        assert_eq!(loopback_six.address, IpAddr::from(Ipv6Addr::LOCALHOST));

        let v4 = |host: &str| [host.parse::<IpAddr>().unwrap()];
        assert_eq!(
            owner_in([every], &v4("0.0.0.0"), 8080),
            Some(41),
            "a preset on every address"
        );
        assert_eq!(
            owner_in([every], &v4("127.0.0.1"), 8080),
            Some(41),
            "every address covers loopback"
        );
        assert_eq!(
            owner_in([every], &v4("192.0.2.1"), 8080),
            Some(41),
            "and any other address"
        );
        assert_eq!(
            owner_in([every], &v4("127.0.0.1"), 8081),
            None,
            "on its own port only"
        );
        assert_eq!(owner_in([loopback], &v4("127.0.0.1"), 8080), Some(42));
        assert_eq!(
            owner_in([loopback], &v4("0.0.0.0"), 8080),
            None,
            "loopback is not every address"
        );
        assert_eq!(
            owner_in([loopback, every], &v4("127.0.0.1"), 8080),
            Some(42),
            "the first match wins"
        );
        assert_eq!(
            owner_in([every_six], &["::1".parse().unwrap()], 8080),
            Some(43)
        );
        assert_eq!(
            owner_in([loopback_six], &["::1".parse().unwrap()], 8080),
            Some(44)
        );
        let closed = Listener {
            state: MIB_TCP_STATE_LISTEN as u32 + 1,
            ..every
        };
        assert_eq!(
            owner_in([closed], &v4("127.0.0.1"), 8080),
            None,
            "only LISTEN rows"
        );
    }

    #[test]
    fn the_listener_table_and_the_process_pin_name_this_test_process() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        assert_eq!(
            listener_owner("127.0.0.1", port).unwrap(),
            Some(std::process::id())
        );
        assert_eq!(
            listener_owner("localhost", port).unwrap(),
            Some(std::process::id())
        );
        assert_eq!(
            listener_owner("example.invalid", port).unwrap(),
            None,
            "no DNS"
        );
        let pin = ProcessPin::open(std::process::id()).unwrap();
        assert!(pin.birth().is_some());
        assert_eq!(
            std::fs::canonicalize(pin.image().unwrap()).unwrap(),
            std::fs::canonicalize(std::env::current_exe().unwrap()).unwrap(),
        );
        let parent = parent_pid(std::process::id())
            .unwrap()
            .expect("the test runner has a parent");
        assert_ne!(parent, std::process::id());
        drop(listener);
        assert_eq!(listener_owner("127.0.0.1", port).unwrap(), None);
        // A listener on every address is covered by `owner_in`'s test with
        // table rows: opening one here would make Windows Firewall ask about
        // each new build of this test program.
        // The IPv6 table, for a computer with IPv6 loopback.
        if let Ok(six) = std::net::TcpListener::bind("[::1]:0") {
            let port = six.local_addr().unwrap().port();
            for host in ["::1", "[::1]", "localhost"] {
                assert_eq!(
                    listener_owner(host, port).unwrap(),
                    Some(std::process::id()),
                    "{host}"
                );
            }
            assert_eq!(
                listener_owner("127.0.0.1", port).unwrap(),
                None,
                "an IPv6 loopback listener is not on 127.0.0.1"
            );
        }
    }

    #[test]
    fn the_parent_of_a_child_is_this_process() {
        let _forks = crate::commands::server::FORKS.blocking_read();
        // `set /p` waits on its standard input, so the child runs until it closes.
        let mut child = std::process::Command::new(crate::process::system32("cmd.exe").unwrap())
            .args(["/D", "/C", "set /p _="])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let parent = parent_pid(child.id());
        drop(child.stdin.take());
        child.wait().unwrap();
        assert_eq!(
            parent.unwrap(),
            Some(std::process::id()),
            "a child names this process as its parent"
        );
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
