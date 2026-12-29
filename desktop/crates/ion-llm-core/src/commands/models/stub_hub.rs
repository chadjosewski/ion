//! A local stand-in for Hugging Face, and an ion folder to download into,
//! for the download tests. Nothing here leaves 127.0.0.1.

use std::collections::BTreeMap;
use std::future::Future;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use super::test_dirs::TempDir;
use super::verify::blob_id;
use super::{do_download, DownloadOutcome, Env, WholeRepoPlan};
use crate::events::EventSink;
use crate::state::AppState;
use crate::{Extensions, IonResult};

/// An HTTP server whose answer to each request is `respond(its head)`,
/// sent on its own connection; None holds the connection unanswered.
pub(super) async fn serve_requests(
    respond: impl Fn(&str) -> Option<String> + Send + Sync + 'static,
) -> String {
    let respond = move |head: &str| match respond(head) {
        Some(answer) => Answer::sent(answer.into_bytes()),
        None => Answer::stalled(Vec::new()),
    };
    serve_answers(respond, |_| {}).await + "/file"
}

/// The bytes sent, and whether the connection then stays open in silence.
struct Answer {
    bytes: Vec<u8>,
    stall: bool,
}

impl Answer {
    fn sent(bytes: Vec<u8>) -> Self {
        Self {
            bytes,
            stall: false,
        }
    }

    fn stalled(bytes: Vec<u8>) -> Self {
        Self { bytes, stall: true }
    }
}

type Respond = Arc<dyn Fn(&str) -> Answer + Send + Sync>;
/// Hears what went wrong with a connection.
type Note = Arc<dyn Fn(String) + Send + Sync>;

/// Serves `respond` on a new port of 127.0.0.1 and gives its origin. `note`
/// hears each failed accept and each request it could not read or answer.
async fn serve_answers(
    respond: impl Fn(&str) -> Answer + Send + Sync + 'static,
    note: impl Fn(String) + Send + Sync + 'static,
) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(answer_each(listener, Arc::new(respond), Arc::new(note)));
    origin
}

/// Where the stub's connections come from.
trait Connections: Send + 'static {
    fn next(&mut self) -> impl Future<Output = io::Result<TcpStream>> + Send;
}

impl Connections for TcpListener {
    async fn next(&mut self) -> io::Result<TcpStream> {
        self.accept().await.map(|(sock, _)| sock)
    }
}

/// Answers each connection on its own task. A failed accept is noted and
/// the next one tried: one bad connection does not end the stub.
async fn answer_each(mut connections: impl Connections, respond: Respond, note: Note) {
    loop {
        match connections.next().await {
            Ok(sock) => {
                tokio::spawn(answer_one(sock, Arc::clone(&respond), Arc::clone(&note)));
            }
            Err(error) => {
                note(format!("accept failed: {error}"));
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
    }
}

async fn answer_one(mut sock: TcpStream, respond: Respond, note: Note) {
    let mut head = Vec::new();
    let mut buf = [0u8; 1024];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let ended = match sock.read(&mut buf).await {
            Ok(0) => "the connection ended".to_string(),
            Err(error) => format!("reading failed: {error}"),
            Ok(n) => {
                head.extend_from_slice(&buf[..n]);
                continue;
            }
        };
        let read = String::from_utf8_lossy(&head);
        note(format!("unreadable request, {ended} after {read:?}"));
        break;
    }
    let head = String::from_utf8_lossy(&head);
    let answer = respond(&head);
    if let Err(error) = sock.write_all(&answer.bytes).await {
        let request = head.lines().next().unwrap_or_default();
        note(format!("answering {request:?} failed: {error}"));
    }
    if answer.stall {
        tokio::time::sleep(Duration::from_secs(30)).await;
    }
    let _ = sock.shutdown().await;
}

/// The value of header `name` in a request head.
pub(super) fn header_value<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.eq_ignore_ascii_case(name).then(|| value.trim())
    })
}

/// The path in a request head's first line.
pub(super) fn request_path(head: &str) -> &str {
    head.split(' ').nth(1).unwrap_or_default()
}

pub(super) fn reply(status: &str, headers: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n{headers}\r\n{body}",
        body.len()
    )
}

/// What goes wrong with a file's answers until the test takes it away.
/// Offsets count from the start of the file.
#[derive(Clone, Copy)]
pub(super) enum Fault {
    /// The connection ends before this byte.
    Cut(usize),
    /// Nothing more comes from this byte on.
    Stall(usize),
    /// This byte is sent changed.
    Flip(usize),
    /// As Flip, and the connection stays open after the last byte.
    FlipAndHold(usize),
    /// This many bytes too many are sent; with `declared` the length says so.
    Oversize { extra: usize, declared: bool },
    /// A Range is answered with the whole file.
    IgnoreRange,
    /// A Range is answered with the whole file and this many bytes too
    /// many, with no length.
    IgnoreRangeOversize(usize),
}

#[derive(Clone)]
struct HubFile {
    body: Vec<u8>,
    /// The tree entry without its path and size.
    listing: serde_json::Value,
    fault: Option<Fault>,
}

#[derive(Default)]
struct HubState {
    /// Where `main` points; `files` is what it holds.
    commit: String,
    files: BTreeMap<String, HubFile>,
    /// What the commits `main` has left hold.
    earlier: BTreeMap<String, BTreeMap<String, HubFile>>,
    /// Files a tree page lists; 0 lists all of them on one.
    page: usize,
    /// The tree page that answers 500, from 0.
    broken_page: Option<usize>,
    /// The path and query of every request, in order.
    requests: Vec<String>,
    /// "<path> <range>" of each request for a file, in order.
    fetched: Vec<String>,
    /// The commit each request for a file named, in order.
    fetched_at: Vec<String>,
    /// What went wrong with connections: failed accepts, requests that
    /// could not be read, answers that could not be sent.
    trouble: Vec<String>,
}

/// One repo, `owner/repo`, served as Hugging Face serves it.
pub(super) struct Hub {
    pub origin: String,
    state: Arc<Mutex<HubState>>,
}

pub(super) const REPO: &str = "owner/repo";

impl Hub {
    pub async fn start() -> Self {
        let state = Arc::new(Mutex::new(HubState {
            commit: "a".repeat(40),
            ..HubState::default()
        }));
        let (shared, noted) = (Arc::clone(&state), Arc::clone(&state));
        let origin = serve_answers(
            move |head| answer(&mut shared.lock().unwrap(), head),
            move |trouble| noted.lock().unwrap().trouble.push(trouble),
        )
        .await;
        Self { origin, state }
    }

    /// List `path` with `body`, stored in git.
    pub fn put(&self, path: &str, body: &[u8]) {
        let listing = serde_json::json!({ "oid": blob_id(body) });
        self.put_listed(path, body, listing);
    }

    /// List `path` with `body` under the tree fields `listing`.
    pub fn put_listed(&self, path: &str, body: &[u8], listing: serde_json::Value) {
        let file = HubFile {
            body: body.to_vec(),
            listing,
            fault: None,
        };
        self.state.lock().unwrap().files.insert(path.into(), file);
    }

    /// No longer list `path`.
    pub fn remove(&self, path: &str) {
        self.state.lock().unwrap().files.remove(path);
    }

    /// `main` moves on to `commit`, with the same files until they change.
    pub fn move_main(&self, commit: &str) {
        let mut state = self.state.lock().unwrap();
        let (left, files) = (state.commit.clone(), state.files.clone());
        state.earlier.insert(left, files);
        state.commit = commit.into();
    }

    pub fn fault(&self, path: &str, fault: impl Into<Option<Fault>>) {
        let mut state = self.state.lock().unwrap();
        state.files.get_mut(path).unwrap().fault = fault.into();
    }

    pub fn pages(&self, page: usize, broken: Option<usize>) {
        let mut state = self.state.lock().unwrap();
        (state.page, state.broken_page) = (page, broken);
    }

    /// The file requests since the last call, as "<path> <range>".
    pub fn take_fetched(&self) -> Vec<String> {
        std::mem::take(&mut self.state.lock().unwrap().fetched)
    }

    /// Every request since the last call, with its query.
    pub fn take_requests(&self) -> Vec<String> {
        std::mem::take(&mut self.state.lock().unwrap().requests)
    }

    /// The commits the file requests since the last call named.
    pub fn take_fetched_at(&self) -> Vec<String> {
        std::mem::take(&mut self.state.lock().unwrap().fetched_at)
    }

    /// What went wrong with connections so far. Faults and cancelled
    /// downloads leave some too: it explains a failure, it is no check.
    pub fn trouble(&self) -> Vec<String> {
        self.state.lock().unwrap().trouble.clone()
    }
}

fn answer(hub: &mut HubState, head: &str) -> Answer {
    hub.requests.push(request_path(head).into());
    let (path, query) = request_path(head)
        .split_once('?')
        .unwrap_or((request_path(head), ""));
    let plain = |status: &str, body: &str| Answer::sent(reply(status, "", body).into_bytes());
    if path == format!("/api/models/{REPO}/revision/main") {
        return plain("200 OK", &format!(r#"{{"sha":"{}"}}"#, hub.commit));
    }
    if path == format!("/api/models/{REPO}/tree/{}", hub.commit) {
        return tree_page(hub, head, query);
    }
    let asked = path.strip_prefix(&format!("/{REPO}/resolve/"));
    let Some((commit, name)) = asked.and_then(|asked| asked.split_once('/')) else {
        return plain("404 Not Found", "");
    };
    let range = header_value(head, "range").unwrap_or_default();
    hub.fetched.push(format!("{name} {range}").trim().into());
    hub.fetched_at.push(commit.into());
    let files = match commit == hub.commit {
        true => Some(&hub.files),
        false => hub.earlier.get(commit),
    };
    match files.and_then(|files| files.get(name)) {
        Some(file) => file_answer(file, range),
        None => plain("404 Not Found", ""),
    }
}

fn tree_page(hub: &HubState, head: &str, query: &str) -> Answer {
    let number = query
        .split('&')
        .find_map(|part| part.strip_prefix("cursor="))
        .map_or(0, |cursor| cursor.parse().unwrap());
    if hub.broken_page == Some(number) {
        return Answer::sent(reply("500 Internal Server Error", "", "").into_bytes());
    }
    let size = if hub.page == 0 {
        hub.files.len().max(1)
    } else {
        hub.page
    };
    let entries: Vec<serde_json::Value> = hub
        .files
        .iter()
        .skip(number * size)
        .take(size)
        .map(|(path, file)| {
            let mut entry = serde_json::json!({
                "type": "file", "path": path, "size": file.body.len()
            });
            let listing = file.listing.as_object().unwrap().clone();
            entry.as_object_mut().unwrap().extend(listing);
            entry
        })
        .collect();
    let mut link = String::new();
    if (number + 1) * size < hub.files.len() {
        link = format!(
            "Link: <http://{}{}?recursive=true&cursor={}>; rel=\"next\"\r\n",
            header_value(head, "host").unwrap(),
            request_path(head).split('?').next().unwrap(),
            number + 1
        );
    }
    let body = serde_json::to_string(&entries).unwrap();
    Answer::sent(reply("200 OK", &link, &body).into_bytes())
}

fn file_answer(file: &HubFile, range: &str) -> Answer {
    let total = file.body.len();
    let mut body = file.body.clone();
    let mut length = Some(total);
    let mut stall = false;
    let from = match file.fault {
        Some(Fault::IgnoreRange | Fault::IgnoreRangeOversize(_)) => 0,
        _ => range
            .strip_prefix("bytes=")
            .and_then(|r| r.strip_suffix('-'))
            .map_or(0, |from| from.parse().unwrap()),
    };
    match file.fault {
        Some(Fault::Cut(at)) => body.truncate(at),
        Some(Fault::Stall(at)) => {
            body.truncate(at);
            stall = true;
        }
        Some(Fault::Flip(at)) => body[at] ^= 1,
        Some(Fault::FlipAndHold(at)) => {
            body[at] ^= 1;
            length = None;
            stall = true;
        }
        Some(Fault::Oversize { extra, declared }) => {
            body.extend(vec![b'!'; extra]);
            length = declared.then_some(body.len());
        }
        Some(Fault::IgnoreRangeOversize(extra)) => {
            body.extend(vec![b'!'; extra]);
            length = None;
        }
        Some(Fault::IgnoreRange) | None => {}
    }
    let mut head = if from > 0 {
        format!(
            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {from}-{}/{total}\r\n",
            total - 1
        )
    } else {
        "HTTP/1.1 200 OK\r\n".to_string()
    };
    if let Some(length) = length {
        head += &format!("Content-Length: {}\r\n", length - from);
    }
    head += "Connection: close\r\n\r\n";
    let mut bytes = head.into_bytes();
    bytes.extend(body.get(from..).unwrap_or_default());
    Answer { bytes, stall }
}

/// ion's state on a temporary data folder whose models folder is `models`
/// below it.
pub(super) struct Home {
    pub dir: TempDir,
    pub state: AppState,
}

impl Home {
    pub fn new(tag: &str) -> Self {
        let dir = TempDir::new(tag);
        let root = crate::paths::root_tests::fixed(dir.path());
        std::fs::create_dir(dir.path().join("models")).unwrap();
        let config = root.config_dir().unwrap();
        std::fs::create_dir_all(&config).unwrap();
        let at = |name: &str| dir.path().join(name);
        let paths = serde_json::json!({
            "models_dir": at("models"),
            "venv_path": null,
            "llama_server_path": null,
            "presets_path": config.join("presets.json"),
            "settings_path": config.join("settings.json"),
        });
        std::fs::write(config.join("paths.json"), paths.to_string()).unwrap();
        let state = AppState::with_data_root(Extensions::none(), root);
        Self { dir, state }
    }

    /// The folder `REPO` downloads into.
    pub fn target(&self) -> PathBuf {
        self.dir.path().join("models/owner__repo")
    }

    pub fn env<'a>(&'a self, hub: &'a Hub) -> Env<'a> {
        Env {
            state: &self.state,
            hub: &hub.origin,
            token: None,
            whole_folder: false,
            available: |_| Ok(u64::MAX / 2),
            picture: None,
        }
    }

    /// Download the files of `REPO` tagged Q4_K_M, with their metadata.
    pub async fn download(&self, hub: &Hub, sink: &dyn EventSink) -> IonResult<DownloadOutcome> {
        let cancel = Arc::new(AtomicBool::new(false));
        let env = self.env(hub);
        do_download(&env, sink, REPO, Some("Q4_K_M"), None, None, &cancel).await
    }

    /// Download every file of `REPO` on llama.cpp, confirming `confirm`.
    pub async fn download_all(
        &self,
        hub: &Hub,
        sink: &dyn EventSink,
        confirm: Option<&WholeRepoPlan>,
    ) -> IonResult<DownloadOutcome> {
        let cancel = Arc::new(AtomicBool::new(false));
        let env = self.env(hub);
        do_download(&env, sink, REPO, None, confirm, None, &cancel).await
    }

    /// Download `REPO` as an MLX model.
    pub async fn download_mlx(
        &self,
        hub: &Hub,
        sink: &dyn EventSink,
    ) -> IonResult<DownloadOutcome> {
        let cancel = Arc::new(AtomicBool::new(false));
        let env = Env {
            whole_folder: true,
            ..self.env(hub)
        };
        do_download(&env, sink, REPO, None, None, None, &cancel).await
    }
}

/// The longest a test here waits for the stub.
const PATIENT: Duration = Duration::from_secs(60);

#[tokio::test]
async fn the_hub_keeps_serving_after_an_accept_error() {
    struct FailsFirst {
        failed: bool,
        listener: TcpListener,
    }
    impl Connections for FailsFirst {
        async fn next(&mut self) -> io::Result<TcpStream> {
            if !std::mem::replace(&mut self.failed, true) {
                return Err(io::Error::other("injected accept failure"));
            }
            self.listener.next().await
        }
    }
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let trouble = Arc::new(Mutex::new(Vec::new()));
    let noted = Arc::clone(&trouble);
    let connections = FailsFirst {
        failed: false,
        listener,
    };
    tokio::spawn(answer_each(
        connections,
        Arc::new(|_: &str| Answer::sent(reply("200 OK", "", "answered").into_bytes())),
        Arc::new(move |line| noted.lock().unwrap().push(line)),
    ));
    let mut client = TcpStream::connect(address).await.unwrap();
    client.write_all(b"GET / HTTP/1.1\r\n\r\n").await.unwrap();
    let mut answer = String::new();
    let read = tokio::time::timeout(PATIENT, client.read_to_string(&mut answer)).await;
    assert!(
        matches!(read, Ok(Ok(_))) && answer.ends_with("answered"),
        "{read:?} {answer:?}"
    );
    let trouble = trouble.lock().unwrap().clone();
    assert!(
        trouble.len() == 1 && trouble[0].contains("injected accept failure"),
        "{trouble:?}"
    );
}

#[tokio::test]
async fn a_failed_answer_is_recorded_as_trouble() {
    let hub = Hub::start().await;
    let address = hub.origin.trim_start_matches("http://");
    let mut client = TcpStream::connect(address).await.unwrap();
    // The connection ends before the head does.
    client.write_all(b"GET /api/models/").await.unwrap();
    drop(client);
    let deadline = std::time::Instant::now() + PATIENT;
    while hub.trouble().is_empty() {
        assert!(
            std::time::Instant::now() < deadline,
            "no trouble was recorded"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let trouble = hub.trouble();
    assert!(trouble[0].contains("GET /api/models/"), "{trouble:?}");
}
