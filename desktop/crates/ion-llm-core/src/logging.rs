use std::cell::Cell;
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::panic::PanicHookInfo;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::LocalKey;

use chrono::{DateTime, NaiveDate, Utc};
use serde::Serialize;
use tracing::callsite::DefaultCallsite;
use tracing::{Event, Level, Metadata, Subscriber};
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::filter::filter_fn;
use tracing_subscriber::fmt::format::{FormatEvent, FormatFields, Writer};
use tracing_subscriber::fmt::FmtContext;
use tracing_subscriber::prelude::*;
use tracing_subscriber::registry::LookupSpan;

use crate::{
    launch_policy::{Provenance, RecordedArgs},
    IonError, IonResult,
};

#[cfg(test)]
pub(crate) mod tests;

pub(crate) struct LogOptions {
    pub dir: PathBuf,
    pub stdout: bool,
    pub level: Level,
}

pub struct LogGuard {
    sinks: Arc<Mutex<Sinks>>,
}

impl Drop for LogGuard {
    fn drop(&mut self) {
        let Some(_held) = ThreadGuard::enter(&SINK_HELD) else {
            return;
        };
        match self.sinks.lock() {
            Ok(mut sinks) => {
                let active = std::mem::take(&mut *sinks);
                if let Some(mut file) = active.file {
                    let _ = file.writer.flush();
                }
                if let Some(mut stdout) = active.stdout {
                    let _ = stdout.flush();
                }
            }
            Err(poisoned) => {
                // Close poisoned resources without trying to flush them again.
                *poisoned.into_inner() = Sinks::default();
            }
        }
    }
}

struct ThreadGuard(&'static LocalKey<Cell<bool>>);

impl ThreadGuard {
    fn enter(key: &'static LocalKey<Cell<bool>>) -> Option<Self> {
        match key.try_with(|flag| flag.replace(true)) {
            Ok(false) => Some(Self(key)),
            _ => None,
        }
    }
}

impl Drop for ThreadGuard {
    fn drop(&mut self) {
        let _ = self.0.try_with(|flag| flag.set(false));
    }
}

thread_local! {
    static SINK_HELD: Cell<bool> = const { Cell::new(false) };
    static IN_PANIC: Cell<bool> = const { Cell::new(false) };
}

fn with_sinks<T>(
    sinks: &Mutex<Sinks>,
    action: impl FnOnce(&mut Sinks) -> io::Result<T>,
) -> io::Result<T> {
    let _held = ThreadGuard::enter(&SINK_HELD)
        .ok_or_else(|| io::Error::other("ion log sink already held"))?;
    let mut sinks = sinks
        .lock()
        .map_err(|_| io::Error::other("ion log sink unavailable"))?;
    action(&mut sinks)
}

struct LogState {
    dir: PathBuf,
    sinks: Arc<Mutex<Sinks>>,
}

static INIT: Mutex<()> = Mutex::new(());
static STATE: OnceLock<LogState> = OnceLock::new();

pub(crate) fn init(opts: LogOptions) -> IonResult<LogGuard> {
    let _init = INIT
        .lock()
        .map_err(|_| IonError::internal("Could not initialize ion logging.".into()))?;
    if STATE.get().is_some() {
        return Err(IonError::conflict(
            "ion logging is already initialized.".into(),
        ));
    }

    // Claim the subscriber before creating files or pruning retention. If a
    // foreign subscriber wins, this empty sink and its writer handles drop.
    let sinks = Arc::new(Mutex::new(Sinks::default()));
    tracing::subscriber::set_global_default(subscriber(opts.level, sinks.clone(), Utc::now))
        .map_err(|_| IonError::conflict("A tracing subscriber is already initialized.".into()))?;

    let stdout = opts
        .stdout
        .then(|| Box::new(io::stdout()) as Box<dyn Write + Send>);
    with_sinks(&sinks, |sinks| {
        *sinks = Sinks::new(&opts.dir, stdout);
        Ok(())
    })
    .map_err(|_| IonError::internal("Could not initialize ion logging.".into()))?;
    let _ = STATE.set(LogState {
        dir: opts.dir,
        sinks: sinks.clone(),
    });
    // The default hook can print the panic payload. Claim the hook even when
    // the file sink could not be opened.
    std::panic::set_hook(Box::new(record_panic));
    Ok(LogGuard { sinks })
}

pub(crate) fn log_dir() -> PathBuf {
    STATE
        .get()
        .map_or_else(default_log_dir, |state| state.dir.clone())
}

pub(crate) fn file_log() -> bool {
    STATE.get().is_some_and(|state| {
        with_sinks(&state.sinks, |sinks| Ok(sinks.file.is_some())).unwrap_or(false)
    })
}

enum Platform {
    Windows,
    Macos,
    Linux,
}

/// `%LOCALAPPDATA%` when it is set to an absolute path, else the Local
/// AppData known folder, which is where `DataRoot::KnownFolders` keeps
/// `autostart.log`. An unset or relative variable no longer disables the
/// file log. The variable still wins when set, so a deliberately overridden
/// environment, as tests use, keeps its own folder.
fn windows_local_root(
    variable: Option<PathBuf>,
    known_folder: impl FnOnce() -> Option<PathBuf>,
) -> Option<PathBuf> {
    variable
        .filter(|path| path.is_absolute())
        .or_else(known_folder)
}

pub(crate) fn default_log_dir() -> PathBuf {
    crate::paths::deny_known_folders();
    if cfg!(windows) {
        let local = windows_local_root(
            std::env::var_os("LOCALAPPDATA").map(PathBuf::from),
            dirs::config_local_dir,
        );
        resolve_log_dir(Platform::Windows, None, None, local.as_deref())
    } else if cfg!(target_os = "macos") {
        resolve_log_dir(Platform::Macos, dirs::home_dir().as_deref(), None, None)
    } else if cfg!(target_os = "linux") {
        let state = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from);
        resolve_log_dir(
            Platform::Linux,
            dirs::home_dir().as_deref(),
            state.as_deref(),
            None,
        )
    } else {
        PathBuf::new()
    }
}

fn resolve_log_dir(
    platform: Platform,
    home: Option<&Path>,
    state: Option<&Path>,
    local: Option<&Path>,
) -> PathBuf {
    let home = home.filter(|path| path.is_absolute());
    match platform {
        Platform::Windows => local
            .filter(|path| path.is_absolute())
            .map(|path| path.join("com.ion-llm.app").join("logs")),
        Platform::Macos => {
            home.map(|path| path.join("Library").join("Logs").join("com.ion-llm.app"))
        }
        Platform::Linux => state
            .filter(|path| path.is_absolute())
            .map(Path::to_path_buf)
            .or_else(|| home.map(|path| path.join(".local").join("state")))
            .map(|path| path.join("com.ion-llm.app").join("logs")),
    }
    .unwrap_or_default()
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Component {
    App,
    Server,
    Models,
    Presets,
    Settings,
    #[allow(dead_code, reason = "Reserved component in the FR-13 JSON schema")]
    Doctor,
    Launcher,
    System,
}

#[derive(Serialize)]
#[serde(untagged)]
enum Fields {
    Arguments {
        args: Vec<&'static str>,
        /// The source of each word in `args`, in the same order.
        sources: Vec<&'static str>,
    },
    Refusal {
        stage: RefusalStage,
        /// Whether the decision names one launch policy extension as its
        /// source: it came from that extension, or ion made it about that
        /// extension's answer. Never which one. Registration and
        /// machine-policy refusals name none.
        extension: bool,
        transient: bool,
        /// Distinct sources the refusal's findings name, sorted.
        sources: Vec<&'static str>,
    },
    Exit {
        #[serde(skip_serializing_if = "Option::is_none")]
        exit_code: Option<i32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        signal: Option<i32>,
    },
    Panic {
        panic_message: &'static str,
        location: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        stop_record: Option<ProviderPanicOutcome>,
    },
}

struct Record {
    level: Level,
    component: Component,
    message: &'static str,
    server_id: Option<u64>,
    fields: Option<Fields>,
}

impl Record {
    fn json(&self, now: DateTime<Utc>) -> serde_json::Result<String> {
        #[derive(Serialize)]
        struct JsonRecord<'a> {
            ts: String,
            level: &'static str,
            component: Component,
            message: &'static str,
            #[serde(skip_serializing_if = "Option::is_none")]
            server_id: Option<u64>,
            #[serde(skip_serializing_if = "Option::is_none")]
            fields: Option<&'a Fields>,
        }

        serde_json::to_string(&JsonRecord {
            ts: now.to_rfc3339(),
            level: self.level.as_str(),
            component: self.component,
            message: self.message,
            server_id: self.server_id,
            fields: self.fields.as_ref(),
        })
    }
}

/// Record a reviewed application message literal.
pub fn event(level: Level, component: Component, message: &'static str, server_id: Option<u64>) {
    emit(Record {
        level,
        component,
        message,
        server_id,
        fields: None,
    });
}

pub(crate) fn launch_arguments(
    component: Component,
    server_id: Option<u64>,
    groups: &[RecordedArgs],
) {
    const OPTION_NAMES: [&str; 7] = [
        "--api-key",
        "--api-key-file",
        "--hf-token",
        "--hf_token",
        "--port",
        "--host",
        "--ctx-size",
    ];

    const REDACTED: &str = "[redacted]";

    let mut value_pending = false;
    let mut ambiguous = false;
    let args = groups
        .iter()
        .flat_map(|group| &group.words)
        .map(|word| {
            if ambiguous || std::mem::take(&mut value_pending) {
                return REDACTED;
            }
            let (name, inline_value) = word
                .split_once('=')
                .map_or((word.as_str(), false), |(name, _)| (name, true));
            if let Some(option) = OPTION_NAMES.into_iter().find(|option| *option == name) {
                value_pending = !inline_value;
                return if inline_value { REDACTED } else { option };
            }
            // These options each consume one value. Unknown syntax ends the
            // projection because later option-shaped words could be values.
            if matches!(name, "--model" | "--prompt") {
                value_pending = !inline_value;
            } else {
                ambiguous = true;
            }
            REDACTED
        })
        .collect();
    let sources = groups
        .iter()
        .flat_map(|group| {
            group
                .words
                .iter()
                .map(|_| provenance_name(group.provenance))
        })
        .collect();
    emit(Record {
        level: Level::INFO,
        component,
        message: "Engine launch arguments.",
        server_id,
        fields: Some(Fields::Arguments { args, sources }),
    });
}

/// The ion check that refused a launch.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RefusalStage {
    /// A launch policy provider failed registration.
    Registration,
    /// This computer's launch policy refused, or could not be read in time.
    MachinePolicy,
    /// The policy-stop record latches this launch.
    PolicyStop,
    /// Admission refused the launch, including proposals ion cannot apply.
    Admission,
    /// The final command failed ion's key check.
    KeyCheck,
    /// The final command turns on options that nobody confirmed
    /// (`option_guard`).
    Options,
    /// A lifecycle provider refused while the engine was prepared or
    /// started.
    Start,
}

/// Record a refused launch with a reviewed message literal. Only the
/// stage, whether the decision names an extension as its source, the
/// decision's transient flag and the set of its findings' sources are
/// recorded: never its headline, finding text, values, limits or provider
/// id.
pub(crate) fn launch_refused(
    component: Component,
    server_id: Option<u64>,
    message: &'static str,
    stage: RefusalStage,
    decision: Option<&crate::launch_policy::Decision>,
) {
    let sources: std::collections::BTreeSet<&'static str> = decision
        .into_iter()
        .flat_map(|decision| &decision.findings)
        .filter_map(|finding| finding.provenance)
        .map(provenance_name)
        .collect();
    emit(Record {
        level: Level::WARN,
        component,
        message,
        server_id,
        fields: Some(Fields::Refusal {
            stage,
            extension: decision.is_some_and(|decision| decision.source.is_some()),
            transient: decision.is_some_and(|decision| decision.transient),
            sources: sources.into_iter().collect(),
        }),
    });
}

/// A closed name for each argument or finding source.
fn provenance_name(provenance: Provenance) -> &'static str {
    match provenance {
        Provenance::Ion => "ion",
        Provenance::Launch => "launch",
        Provenance::Settings => "settings",
        Provenance::IonDefault => "ion_default",
        Provenance::Recommended => "recommended",
        Provenance::Extension => "extension",
        Provenance::ExtraArgsSettings => "extra_args_settings",
        Provenance::ExtraArgsLaunch => "extra_args_launch",
        Provenance::Environment => "environment",
        Provenance::ConfigIni => "config_ini",
        Provenance::EngineDefault => "engine_default",
    }
}

pub(crate) fn engine_exit(
    component: Component,
    server_id: Option<u64>,
    exit_code: Option<i32>,
    signal: Option<i32>,
) {
    let signal = if cfg!(unix) { signal } else { None };
    let fields =
        (exit_code.is_some() || signal.is_some()).then_some(Fields::Exit { exit_code, signal });
    emit(Record {
        level: Level::INFO,
        component,
        message: "Engine exited.",
        server_id,
        fields,
    });
}

pub(crate) fn launcher_exit(exit_code: i32) {
    emit(Record {
        level: Level::INFO,
        component: Component::Launcher,
        message: "Launcher exited.",
        server_id: None,
        fields: Some(Fields::Exit {
            exit_code: Some(exit_code),
            signal: None,
        }),
    });
}

// This fieldless callsite is only a dispatch marker. A raw tracing event
// cannot supply either the private metadata address or a pending Record.
static CALLSITE: DefaultCallsite = DefaultCallsite::new(&METADATA);
static METADATA: Metadata<'static> = tracing::metadata! {
    name: "ion.record",
    target: "ion",
    level: Level::INFO,
    fields: &[],
    callsite: &CALLSITE,
    kind: tracing::metadata::Kind::EVENT,
};

thread_local! {
    static IN_EMIT: Cell<bool> = const { Cell::new(false) };
    static PENDING: Cell<Option<Record>> = const { Cell::new(None) };
}

fn emit(record: Record) {
    let mut record = Some(record);
    tracing::dispatcher::get_default(|dispatch| {
        let Some(formatter) = dispatch.downcast_ref::<Formatter>() else {
            return;
        };
        let Some(record) = record.take() else { return };
        if record.level > formatter.level {
            return;
        }

        IN_EMIT.with(|in_emit| {
            // The global dispatcher fast path can re-enter during a sink write.
            if in_emit.replace(true) {
                return;
            }
            struct ClearEmission<'a>(&'a Cell<bool>);
            impl Drop for ClearEmission<'_> {
                fn drop(&mut self) {
                    PENDING.with(|pending| pending.take());
                    self.0.set(false);
                }
            }
            let _clear = ClearEmission(in_emit);
            if dispatch.enabled(&METADATA) {
                PENDING.with(|pending| pending.set(Some(record)));
                let fields = METADATA.fields().value_set_all(&[]);
                dispatch.event(&Event::new(&METADATA, &fields));
            }
        });
    });
}

struct Formatter {
    level: Level,
    now: Box<dyn Fn() -> DateTime<Utc> + Send + Sync>,
}

impl<S, N> FormatEvent<S, N> for Formatter
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
{
    fn format_event(
        &self,
        _: &FmtContext<'_, S, N>,
        mut writer: Writer<'_>,
        event: &Event<'_>,
    ) -> fmt::Result {
        if !std::ptr::eq(event.metadata(), &METADATA) {
            return Err(fmt::Error);
        }
        let record = PENDING.with(Cell::take).ok_or(fmt::Error)?;
        let line = record.json((self.now)()).map_err(|_| fmt::Error)?;
        writeln!(writer, "{line}")
    }
}

const MAX_LOG_FILES: usize = 14;

type OpenFile = fn(&Path, NaiveDate) -> io::Result<Box<dyn Write + Send>>;

struct ActiveFile {
    dir: PathBuf,
    opened_on: NaiveDate,
    rebuild: bool,
    writer: Box<dyn Write + Send>,
    utc_day: Box<dyn Fn() -> NaiveDate + Send>,
    open: OpenFile,
}

#[derive(Default)]
struct Sinks {
    file: Option<ActiveFile>,
    stdout: Option<Box<dyn Write + Send>>,
}

impl Sinks {
    fn new(dir: &Path, stdout: Option<Box<dyn Write + Send>>) -> Self {
        Self::new_with_day(dir, stdout, || Utc::now().date_naive(), open_daily_appender)
    }

    fn new_with_day(
        dir: &Path,
        stdout: Option<Box<dyn Write + Send>>,
        utc_day: impl Fn() -> NaiveDate + Send + 'static,
        open: OpenFile,
    ) -> Self {
        let file = if dir.is_absolute() {
            let opened_on = utc_day();
            open(dir, opened_on).ok().map(|writer| ActiveFile {
                dir: dir.to_path_buf(),
                opened_on,
                rebuild: false,
                writer,
                utc_day: Box::new(utc_day),
                open,
            })
        } else {
            None
        };
        Self { file, stdout }
    }

    fn write_file(&mut self, line: &[u8]) -> io::Result<bool> {
        let Some(mut file) = self.file.take() else {
            return Ok(false);
        };
        let today = (file.utc_day)();
        // The upstream appender may retain the old handle after an internal
        // rollover-open failure. Reopen through the fallible Builder on an
        // observed UTC date change and retire the old handle on failure.
        if file.rebuild || today != file.opened_on {
            let ActiveFile {
                dir,
                mut writer,
                utc_day,
                open,
                ..
            } = file;
            writer.flush()?;
            drop(writer);
            file = ActiveFile {
                writer: open(&dir, today)?,
                dir,
                opened_on: today,
                rebuild: false,
                utc_day,
                open,
            };
        }
        file.writer.write_all(line)?;
        self.file = Some(file);
        Ok(true)
    }

    fn flush_file(&mut self) -> io::Result<()> {
        let result = self
            .file
            .as_mut()
            .map_or(Ok(()), |file| file.writer.flush());
        if result.is_err() {
            self.file = None;
        }
        result
    }
}

fn open_daily_appender(dir: &Path, day: NaiveDate) -> io::Result<Box<dyn Write + Send>> {
    // The appender creates files with the default mode and has no option for
    // one, so ion creates the day's file owner-only before the appender opens
    // it. ion first prunes to the slots the appender would leave (oldest
    // dates first, as for a panic record), and the appender then allows one
    // more file, so it prunes nothing and retention is unchanged. Its own
    // midnight rollover still creates the next file with the default mode;
    // ion reopens on the UTC day change it observes, which tightens that file
    // before ion's next write, so only a write racing midnight lands there.
    #[cfg(unix)]
    let created = create_private_daily(dir, &daily_path(dir, day));
    #[cfg(not(unix))]
    let created = {
        let _ = day;
        false
    };
    let appender = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix("ion-llm")
        .filename_suffix("jsonl")
        .max_log_files(MAX_LOG_FILES + usize::from(created))
        .build(dir)
        .map_err(|_| io::Error::other("Cannot open the ion log file"))?;
    // Also tightens the day's file if ion could not create it first (a
    // missing folder the appender created) and earlier days' logs that an
    // older ion left readable.
    #[cfg(unix)]
    tighten_daily_logs(dir);
    Ok(Box::new(appender))
}

/// Reserve a retention slot and create the day's log owner-only, without
/// following a link. True only when this call created it; an existing file is
/// tightened instead, and a failure leaves the file to the appender.
#[cfg(unix)]
fn create_private_daily(dir: &Path, path: &Path) -> bool {
    use std::os::unix::fs::OpenOptionsExt;
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        _ => {
            tighten_log(path);
            return false;
        }
    }
    if reserve_panic_slot(dir, path, path, |old| fs::remove_file(old)).is_err() {
        return false;
    }
    let mut options = fs::OpenOptions::new();
    options
        .append(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    match options.open(path) {
        Ok(_) => true,
        Err(error) => {
            if error.kind() == io::ErrorKind::AlreadyExists {
                tighten_log(path);
            }
            false
        }
    }
}

/// Make one of ion's regular log files owner-only, through a handle that
/// never follows a link. Best effort: logging never fails over a mode.
#[cfg(unix)]
pub(crate) fn tighten_log(path: &Path) {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path);
    if let Ok(file) = file {
        if file
            .metadata()
            .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o077 != 0)
        {
            let _ = file.set_permissions(fs::Permissions::from_mode(0o600));
        }
    }
}

/// Tighten every regular `ion-llm.YYYY-MM-DD.jsonl` file in the log folder.
#[cfg(unix)]
fn tighten_daily_logs(dir: &Path) {
    const MAX_DIRECTORY_ENTRIES: usize = 1024;
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.take(MAX_DIRECTORY_ENTRIES).flatten() {
        if entry.file_name().to_str().is_some_and(daily_name)
            && entry.file_type().is_ok_and(|kind| kind.is_file())
        {
            tighten_log(&entry.path());
        }
    }
}

struct SinkWriter(Arc<Mutex<Sinks>>);

impl Write for SinkWriter {
    fn write(&mut self, line: &[u8]) -> io::Result<usize> {
        with_sinks(&self.0, |sinks| {
            let _ = sinks.write_file(line);
            if let Some(stdout) = &mut sinks.stdout {
                let _ = stdout.write_all(line);
            }
            Ok(line.len())
        })
    }

    fn flush(&mut self) -> io::Result<()> {
        with_sinks(&self.0, |sinks| {
            let file = sinks.flush_file();
            let stdout = sinks
                .stdout
                .as_mut()
                .map_or(Ok(()), |stdout| stdout.flush());
            file.and(stdout)
        })
    }
}

fn subscriber(
    level: Level,
    sinks: Arc<Mutex<Sinks>>,
    now: impl Fn() -> DateTime<Utc> + Send + Sync + 'static,
) -> impl Subscriber {
    let formatter = Formatter {
        level,
        now: Box::new(now),
    };
    tracing_subscriber::registry().with(
        tracing_subscriber::fmt::layer()
            .event_format(formatter)
            .with_ansi(false)
            .with_writer(move || SinkWriter(sinks.clone()))
            .with_filter(filter_fn(|metadata| std::ptr::eq(metadata, &METADATA))),
    )
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ProviderPanicOutcome {
    Persisted,
    Failed,
    Stale,
}

struct PanicRecord(Record);

impl PanicRecord {
    fn general(location: Option<(&str, u32, u32)>) -> Self {
        Self::new("ion panicked.", panic_location(location), None)
    }

    fn new(
        message: &'static str,
        location: String,
        stop_record: Option<ProviderPanicOutcome>,
    ) -> Self {
        Self(Record {
            level: Level::ERROR,
            component: Component::System,
            message,
            server_id: None,
            fields: Some(Fields::Panic {
                panic_message: "[redacted]",
                location,
                stop_record,
            }),
        })
    }
}

fn panic_location(location: Option<(&str, u32, u32)>) -> String {
    let Some((path, line, column)) = location else {
        return "[unknown]".into();
    };
    let basename = path.rsplit(['/', '\\']).next().unwrap_or_default();
    let safe = basename.strip_suffix(".rs").is_some_and(|stem| {
        !stem.is_empty()
            && stem.len() <= 64
            && stem
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
    });
    if safe {
        format!("{basename}:{line}:{column}")
    } else {
        "[redacted]".into()
    }
}

fn panic_guard() -> Option<ThreadGuard> {
    if SINK_HELD.try_with(Cell::get).unwrap_or(true) {
        return None;
    }
    ThreadGuard::enter(&IN_PANIC)
}

pub(crate) fn record_panic(info: &PanicHookInfo<'_>) {
    let Some(_guard) = panic_guard() else {
        return;
    };
    let location = info
        .location()
        .map(|loc| (loc.file(), loc.line(), loc.column()));
    let _ = append_panic(&PanicRecord::general(location));
}

pub(crate) fn record_provider_panic(outcome: ProviderPanicOutcome) {
    let Some(_guard) = panic_guard() else {
        return;
    };
    let _ = append_panic(&PanicRecord::new(
        "Launch policy extension panicked.",
        "[redacted]".into(),
        Some(outcome),
    ));
}

fn append_panic(record: &PanicRecord) -> io::Result<()> {
    if let Some(state) = STATE.get() {
        append_panic_with(record, state, Utc::now(), open_panic_file)
    } else {
        Ok(())
    }
}

trait PanicFile: Write {
    fn sync_data(&self) -> io::Result<()>;
}

impl PanicFile for fs::File {
    fn sync_data(&self) -> io::Result<()> {
        fs::File::sync_data(self)
    }
}

fn append_panic_with<F: PanicFile>(
    record: &PanicRecord,
    state: &LogState,
    now: DateTime<Utc>,
    open: impl FnOnce(&mut ActiveFile, NaiveDate) -> io::Result<F>,
) -> io::Result<()> {
    let mut line = record
        .0
        .json(now)
        .map_err(|_| io::Error::other("Cannot serialize ion panic record"))?;
    line.push('\n');
    let line = line.as_bytes();
    with_sinks(&state.sinks, |sinks| {
        let file = sinks.file.as_mut().map_or(Ok(()), |active| {
            // The stock appender can print diagnostics even during Write.
            // During a panic use a fallible open and sync the actual handle.
            let mut target = open(active, now.date_naive())?;
            let written = target.write_all(line);
            let flushed = target.flush();
            let synced = target.sync_data();
            written.and(flushed).and(synced)
        });
        if file.is_err() {
            sinks.file = None;
        }
        let stdout = sinks.stdout.as_mut().map_or(Ok(()), |stdout| {
            stdout.write_all(line)?;
            stdout.flush()
        });
        file.and(stdout)
    })
}

fn daily_name(name: &str) -> bool {
    let Some(date) = name
        .strip_prefix("ion-llm.")
        .and_then(|name| name.strip_suffix(".jsonl"))
    else {
        return false;
    };
    let bytes = date.as_bytes();
    bytes.len() == 10
        && bytes.iter().enumerate().all(|(index, byte)| {
            if matches!(index, 4 | 7) {
                *byte == b'-'
            } else {
                byte.is_ascii_digit()
            }
        })
        && NaiveDate::parse_from_str(date, "%Y-%m-%d").is_ok()
}

fn open_panic_file(active: &mut ActiveFile, day: NaiveDate) -> io::Result<fs::File> {
    open_panic_file_with(active, day, |path| fs::remove_file(path))
}

fn daily_path(dir: &Path, day: NaiveDate) -> PathBuf {
    dir.join(format!("ion-llm.{day}.jsonl"))
}

fn open_panic_file_with(
    active: &mut ActiveFile,
    day: NaiveDate,
    remove: impl FnMut(&Path) -> io::Result<()>,
) -> io::Result<fs::File> {
    let path = daily_path(&active.dir, day);
    match open_panic_target(&path, false) {
        Ok(file) => return Ok(file),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let ordinary = daily_path(&active.dir, active.opened_on);
    active.rebuild |= reserve_panic_slot(&active.dir, &path, &ordinary, remove)?;
    open_panic_target(&path, true)
}

fn reserve_panic_slot(
    dir: &Path,
    current: &Path,
    ordinary: &Path,
    mut remove: impl FnMut(&Path) -> io::Result<()>,
) -> io::Result<bool> {
    const MAX_DIRECTORY_ENTRIES: usize = 1024;
    let mut files = Vec::new();
    for (index, entry) in fs::read_dir(dir)?.enumerate() {
        if index == MAX_DIRECTORY_ENTRIES {
            return Err(io::Error::other(
                "Too many entries in the ion log directory",
            ));
        }
        let entry = entry?;
        if !entry.file_name().to_str().is_some_and(daily_name) {
            continue;
        }
        let path = entry.path();
        if path != current && regular_panic_file(&fs::symlink_metadata(&path)?) {
            files.push(path);
        }
    }
    // Reserve a slot before creating the target. The exact dated names sort
    // in chronological order.
    let prune = files.len().saturating_sub(MAX_LOG_FILES - 1);
    files.sort_unstable();
    let mut pruned_ordinary = false;
    for path in files.into_iter().take(prune) {
        remove(&path)?;
        pruned_ordinary |= path == ordinary;
    }
    Ok(pruned_ordinary)
}

fn open_panic_target(path: &Path, create: bool) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.append(true).create_new(create);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        // ion's logs are owner-only, as its settings and presets.
        options.mode(0o600);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path)?;
    if !regular_panic_file(&file.metadata()?) {
        return Err(io::Error::other(
            "ion panic log target is not a regular file",
        ));
    }
    Ok(file)
}

fn regular_panic_file(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return false;
        }
    }
    metadata.is_file()
}
