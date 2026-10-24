use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::env;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};
use tokio::process::Command;

use super::InferenceEngine;
use crate::commands::models::{split_shard, CatalogEntry, LocalModel, ModelEntry};
use crate::commands::server::ServerConfig;
use crate::commands::settings::{self, Settings};
use crate::{HerdError, HerdResult};

pub struct LlamaCpp;

const SERVER_EXE: &str = if cfg!(windows) {
    "llama-server.exe"
} else {
    "llama-server"
};

// ========================================================================
// Locating llama-server
// ========================================================================

/// Llama-Manager build trees below a root: the current layout (setup.sh
/// builds into Linux-AMD/build), then the legacy one.
const LLAMA_MANAGER_BUILDS: [&str; 2] = ["Linux-AMD/build/bin", "Linux-AMD/llama.cpp/build/bin"];

/// Where a resolved llama-server binary came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerSource {
    /// The path set in Settings.
    Settings,
    /// A Llama-Manager build: Linux-AMD/build/bin or the legacy
    /// Linux-AMD/llama.cpp/build/bin.
    LlamaManager,
    /// The first llama-server on PATH.
    Path,
    /// ~/llama.cpp/build/bin, a manual upstream build.
    HomeBuild,
}

impl ServerSource {
    pub fn label(self) -> &'static str {
        match self {
            ServerSource::Settings => "set in Settings",
            ServerSource::LlamaManager => "Llama-Manager build",
            ServerSource::Path => "found on PATH",
            ServerSource::HomeBuild => "~/llama.cpp build",
        }
    }
}

/// The llama-server binary Start launches.
#[derive(Debug, Clone)]
pub struct ServerBinary {
    pub path: PathBuf,
    pub source: ServerSource,
    /// Binaries passed over on the way, as "<binary>: <reason>", e.g. a
    /// build in a world-writable folder.
    pub skipped: Vec<String>,
}

/// "<path> (<source>)", then any skipped binaries.
impl fmt::Display for ServerBinary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.path.display(), self.source.label())?;
        for note in &self.skipped {
            write!(f, "; skipped {note}")?;
        }
        Ok(())
    }
}

/// Resolve the llama-server binary, in this order:
/// 1. the Settings path, which must be an executable file (an error if not);
/// 2. Llama-Manager's own builds, Linux-AMD/build/bin then the legacy
///    Linux-AMD/llama.cpp/build/bin, under ~/Llama-Manager and then the
///    folders above the executable and the working directory;
/// 3. PATH;
/// 4. ~/llama.cpp/build/bin.
///
/// The builds come before PATH because Fedora 43/44 ship an old llama-server
/// (b5904/b6153) in /usr/bin. A build is skipped when its root, a folder
/// below it on the way, or the binary is world-writable or owned by another
/// user, so a binary planted under /tmp (where an AppImage mounts) is never
/// picked.
pub fn resolve_llama_server(configured: Option<&str>) -> HerdResult<ServerBinary> {
    resolve_in(configured, &SearchEnv::current())
}

/// The path `resolve_llama_server` finds, or None (also for a bad Settings path).
pub fn find_llama_server(configured: Option<&str>) -> Option<PathBuf> {
    resolve_llama_server(configured).ok().map(|b| b.path)
}

/// What the search looks at, so tests can point it at temp folders.
struct SearchEnv {
    home: Option<PathBuf>,
    exe: Option<PathBuf>,
    cwd: Option<PathBuf>,
    path_var: Option<OsString>,
}

impl SearchEnv {
    fn current() -> Self {
        Self {
            home: dirs::home_dir(),
            exe: env::current_exe().ok(),
            cwd: env::current_dir().ok(),
            path_var: env::var_os("PATH"),
        }
    }

    /// ~/Llama-Manager, then every folder above the executable and the
    /// working directory, nearest first.
    fn build_roots(&self) -> Vec<PathBuf> {
        let mut roots: Vec<PathBuf> = Vec::new();
        let mut add = |dir: &Path| {
            if !roots.iter().any(|r| r == dir) {
                roots.push(dir.to_path_buf());
            }
        };
        if let Some(home) = &self.home {
            add(&home.join("Llama-Manager"));
        }
        let starts = [self.exe.as_deref().and_then(Path::parent), self.cwd.as_deref()];
        for start in starts.into_iter().flatten() {
            for dir in start.ancestors() {
                add(dir);
            }
        }
        roots
    }
}

fn resolve_in(configured: Option<&str>, search: &SearchEnv) -> HerdResult<ServerBinary> {
    if let Some(p) = configured.map(str::trim).filter(|s| !s.is_empty()) {
        let path = PathBuf::from(p);
        if !path.is_file() {
            return Err(HerdError::Server(format!(
                "llama-server not found at {p} (set in Settings)."
            )));
        }
        if !is_executable(&path) {
            return Err(HerdError::Server(format!(
                "{p} (set in Settings) is not executable. Run chmod +x on it, or pick the \
                 llama-server binary."
            )));
        }
        return Ok(ServerBinary {
            path,
            source: ServerSource::Settings,
            skipped: Vec::new(),
        });
    }

    let mut skipped = Vec::new();
    for root in search.build_roots() {
        for rel in LLAMA_MANAGER_BUILDS {
            if let Some(path) = trusted_build(&root, rel, &mut skipped) {
                return Ok(ServerBinary {
                    path,
                    source: ServerSource::LlamaManager,
                    skipped,
                });
            }
        }
    }
    if let Some(path) = search.path_var.as_deref().and_then(find_on_path) {
        return Ok(ServerBinary {
            path,
            source: ServerSource::Path,
            skipped,
        });
    }
    if let Some(home) = &search.home {
        if let Some(path) = trusted_build(home, "llama.cpp/build/bin", &mut skipped) {
            return Ok(ServerBinary {
                path,
                source: ServerSource::HomeBuild,
                skipped,
            });
        }
    }

    let mut msg = String::from(
        "llama-server not found. Build it via Linux-AMD/llama-manager.sh → setup, or set its \
         path in Settings.",
    );
    if !skipped.is_empty() {
        msg.push_str(&format!(
            " Passed over: {}. To use one of them anyway, set its path in Settings.",
            skipped.join("; ")
        ));
    }
    Err(HerdError::Server(msg))
}

/// `root/rel/llama-server` when it is an executable file and neither `root`,
/// nor a folder below it on the way, nor the binary is world-writable or
/// owned by another user (root counts as trusted). A binary passed over is
/// noted in `skipped`.
fn trusted_build(root: &Path, rel: &str, skipped: &mut Vec<String>) -> Option<PathBuf> {
    let candidate = root.join(rel).join(SERVER_EXE);
    if !candidate.is_file() {
        return None;
    }
    let mut dir = root.to_path_buf();
    let mut chain = vec![dir.clone()];
    for part in Path::new(rel).components() {
        dir.push(part);
        chain.push(dir.clone());
    }
    chain.push(candidate.clone());

    let problem = chain
        .iter()
        .find_map(|p| untrusted(p))
        .or_else(|| (!is_executable(&candidate)).then(|| "it is not executable".to_string()));
    match problem {
        Some(why) => {
            skipped.push(format!("{}: {why}", candidate.display()));
            None
        }
        None => Some(candidate),
    }
}

/// Why another user could swap out `path` (a folder on the way to the binary,
/// or the binary): it is world-writable, or owned by someone other than this
/// user or root.
#[cfg(unix)]
fn untrusted(path: &Path) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    match fs::metadata(path) {
        Ok(meta) => owner_mode_problem(meta.uid(), meta.mode(), current_uid())
            .map(|why| format!("{} {why}", path.display())),
        Err(e) => Some(format!("{} cannot be checked ({e})", path.display())),
    }
}

#[cfg(not(unix))]
fn untrusted(_path: &Path) -> Option<String> {
    None
}

#[cfg(unix)]
fn owner_mode_problem(owner: u32, mode: u32, me: u32) -> Option<&'static str> {
    if mode & 0o002 != 0 {
        Some("is world-writable")
    } else if owner != me && owner != 0 {
        Some("is owned by another user")
    } else {
        None
    }
}

#[cfg(unix)]
fn current_uid() -> u32 {
    // Minimal libc shim — avoid adding the libc crate for one call.
    extern "C" {
        fn geteuid() -> u32;
    }
    unsafe { geteuid() }
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

/// The first executable llama-server in an absolute PATH entry. Empty and
/// relative entries, which would mean the working directory, are ignored.
fn find_on_path(path_var: &OsStr) -> Option<PathBuf> {
    env::split_paths(path_var)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(SERVER_EXE))
        .find(|candidate| is_executable(candidate))
}

// ========================================================================
// Launch arguments
// ========================================================================

/// Flags Herd sets itself from the server config.
const MANAGED_FLAGS: [&str; 4] = ["--host", "--port", "-m", "--model"];

/// Split an extra-arguments string shell-style: quotes group words and are
/// removed, and a backslash escapes the next character. Unbalanced quotes
/// and the flags Herd manages (also as `--flag=value`) are refused.
pub(crate) fn parse_extra_args(value: &str, source: &str) -> HerdResult<Vec<String>> {
    let words = shlex::split(value).ok_or_else(|| {
        HerdError::Server(format!(
            "Extra arguments in {source} have an unclosed quote or a trailing backslash: {value}"
        ))
    })?;
    if let Some(flag) = words.iter().find_map(|w| managed_flag(w)) {
        return Err(HerdError::Server(format!(
            "Extra arguments in {source} set {flag}, which Herd manages. Choose the model, \
             host and port in the server config instead."
        )));
    }
    Ok(words)
}

fn managed_flag(word: &str) -> Option<&'static str> {
    MANAGED_FLAGS.into_iter().find(|flag| {
        word.strip_prefix(flag)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('='))
    })
}

/// The Settings extra arguments, then the per-launch (preset) ones.
fn extra_args(settings: &Settings, config: &ServerConfig) -> HerdResult<Vec<String>> {
    let mut args = parse_extra_args(settings.extra_args.as_deref().unwrap_or(""), "Settings")?;
    args.extend(parse_extra_args(
        config.extra_args.as_deref().unwrap_or(""),
        "the Server page or preset",
    )?);
    Ok(args)
}

/// Arguments after the program. llama.cpp lets a later flag override an
/// earlier one, so they go from general to specific: Herd's own (model,
/// host, port, then context, GPU layers and threads), the recommended flags,
/// then `extra` (Settings first, then the preset).
fn launch_args(
    config: &ServerConfig,
    settings: &Settings,
    recommended: &[String],
    extra: Vec<String>,
) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "--model".into(),
        config.model_path.clone(),
        "--host".into(),
        config.host.clone(),
        "--port".into(),
        config.port.to_string(),
    ];
    // Per-launch values win; Settings supply the defaults.
    if let Some(ctx) = config.ctx_size.or(settings.ctx_size) {
        args.extend(["--ctx-size".to_string(), ctx.to_string()]);
    }
    if let Some(ngl) = config.n_gpu_layers.or(settings.n_gpu_layers) {
        args.extend(["--n-gpu-layers".to_string(), ngl.to_string()]);
    }
    if let Some(threads) = config.threads.or(settings.threads) {
        args.extend(["--threads".to_string(), threads.to_string()]);
    }
    args.extend_from_slice(recommended);
    args.extend(extra);
    args
}

/// Refuse a split GGUF unless all its shards sit next to it; llama.cpp would
/// fail part-way through loading it.
fn check_split_complete(model: &Path) -> HerdResult<()> {
    let Some(shard) = model
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(split_shard)
    else {
        return Ok(());
    };
    let Some(Ok(entries)) = model.parent().map(fs::read_dir) else {
        return Ok(());
    };
    let present: BTreeSet<u32> = entries
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| {
            let name = e.file_name();
            let other = split_shard(name.to_str()?)?;
            (other.base == shard.base && other.total == shard.total).then_some(other.index)
        })
        .collect();
    let missing: Vec<u32> = (1..=shard.total)
        .filter(|i| !present.contains(i))
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    Err(HerdError::Server(format!(
        "{} is incomplete ({}). Finish its download on the Models page, or delete it there.",
        shard.base,
        describe_missing(&missing, shard.total)
    )))
}

/// "missing shard 2 of 3", "missing shards 1, 3-5 of 9".
fn describe_missing(missing: &[u32], total: u32) -> String {
    let mut runs: Vec<String> = Vec::new();
    let mut i = 0;
    while i < missing.len() {
        let start = missing[i];
        let mut end = start;
        while i + 1 < missing.len() && missing[i + 1] == end + 1 {
            i += 1;
            end = missing[i];
        }
        runs.push(if start == end {
            start.to_string()
        } else {
            format!("{start}-{end}")
        });
        i += 1;
    }
    let shown = if runs.len() > 5 {
        format!("{}, …", runs[..5].join(", "))
    } else {
        runs.join(", ")
    };
    let noun = if missing.len() == 1 { "shard" } else { "shards" };
    format!("missing {noun} {shown} of {total}")
}

// ========================================================================
// Recommended flags
// ========================================================================

/// How long `llama-server --help` may take; it loads the GPU backends first.
const HELP_TIMEOUT: Duration = Duration::from_secs(15);

/// `--help` results per binary, with the mtime and size they were read at.
type FlagCache = HashMap<PathBuf, (Option<SystemTime>, u64, Vec<String>)>;

static FLAG_CACHE: OnceLock<Mutex<FlagCache>> = OnceLock::new();

/// The recommended flags for `bin`, read from its `--help` once per binary
/// and again only when its mtime or size changes. A probe that fails or
/// times out gives none, so the server's own defaults apply.
fn recommended_flags(bin: &Path) -> Vec<String> {
    let meta = fs::metadata(bin).ok();
    let mtime = meta.as_ref().and_then(|m| m.modified().ok());
    let size = meta.as_ref().map_or(0, |m| m.len());
    let cache = FLAG_CACHE.get_or_init(Default::default);
    let lock = || cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((cached_mtime, cached_size, flags)) = lock().get(bin) {
        if *cached_mtime == mtime && *cached_size == size {
            return flags.clone();
        }
    }
    let flags = blocking(|| help_text(bin, HELP_TIMEOUT))
        .map(|help| recommended_flags_from_help(&help))
        .unwrap_or_default();
    lock().insert(bin.to_path_buf(), (mtime, size, flags.clone()));
    flags
}

/// Run blocking work from sync code that may be on a tokio worker (Start
/// builds the command inside an async command) without stalling that
/// worker's other tasks.
fn blocking<T>(work: impl FnOnce() -> T) -> T {
    use tokio::runtime::{Handle, RuntimeFlavor};
    match Handle::try_current() {
        Ok(handle) if handle.runtime_flavor() == RuntimeFlavor::MultiThread => {
            tokio::task::block_in_place(work)
        }
        _ => work(),
    }
}

/// ETXTBSY on Linux and macOS: the binary is still open for writing, e.g.
/// right after a rebuild.
const TEXT_FILE_BUSY: i32 = 26;

/// stdout and stderr of `bin --help`, or None if it cannot run or takes
/// longer than `timeout` (it is killed then).
fn help_text(bin: &Path, timeout: Duration) -> Option<String> {
    let mut cmd = std::process::Command::new(bin);
    cmd.arg("--help")
        .env("AMD_VULKAN_ICD", "RADV")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut busy_retries = 5;
    let mut child = loop {
        let spawned = cmd.spawn();
        let busy = matches!(&spawned, Err(e) if cfg!(unix) && e.raw_os_error() == Some(TEXT_FILE_BUSY));
        if busy && busy_retries > 0 {
            busy_retries -= 1;
            std::thread::sleep(Duration::from_millis(50));
            continue;
        }
        break spawned.ok()?;
    };
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            bytes
        })
    };
    let out = drain(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let err = drain(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));

    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut text = String::from_utf8_lossy(&out.join().ok()?).into_owned();
    text.push_str(&String::from_utf8_lossy(&err.join().ok()?));
    Some(text)
}

/// Option definitions in llama.cpp `--help` text, as their names and the
/// value hint after them. A definition starts in the first columns, names
/// joined by ", " ("-fa,   --flash-attn [on|off|auto]   set Flash ..."). The
/// hint is the word one space after the last name: llama.cpp pads the
/// description to column 40 or wraps it onto indented lines, which are
/// skipped here.
fn help_options(help: &str) -> Vec<(Vec<&str>, Option<&str>)> {
    let mut out = Vec::new();
    for line in help.lines() {
        let mut rest = line.trim_start_matches(' ');
        if line.len() - rest.len() > 4 {
            continue;
        }
        let mut names = Vec::new();
        while let Some(name) = flag_name(rest) {
            names.push(name);
            rest = &rest[name.len()..];
            match rest.strip_prefix(',') {
                Some(more) => rest = more.trim_start_matches(' '),
                None => break,
            }
        }
        if names.is_empty() {
            continue;
        }
        let hint = rest
            .strip_prefix(' ')
            .filter(|r| !r.starts_with(' '))
            .and_then(|r| r.split(' ').next())
            .filter(|h| !h.is_empty());
        out.push((names, hint));
    }
    out
}

/// A flag at the start of `s`: dashes, then letters, digits and dashes.
fn flag_name(s: &str) -> Option<&str> {
    let end = s
        .find(|c: char| !(c == '-' || c.is_ascii_alphanumeric()))
        .unwrap_or(s.len());
    let name = &s[..end];
    let body = name.trim_start_matches('-');
    (name.starts_with('-') && body.starts_with(|c: char| c.is_ascii_alphanumeric())).then_some(name)
}

/// The flags Herd recommends, in the form this llama-server's `--help`
/// shows it accepts: mmap off as `--load-mode none` (b10105 and later) or
/// else `--no-mmap` (removed upstream on 2026-09-09, 14a9d09f75), and flash
/// attention as `--flash-attn on` or the bare `--flash-attn` of older builds.
/// A form it does not show is left out.
pub(crate) fn recommended_flags_from_help(help: &str) -> Vec<String> {
    let options = help_options(help);
    let hint_of = |flag: &'static str| {
        options
            .iter()
            .find(|(names, _)| names.contains(&flag))
            .map(|(_, hint)| *hint)
    };
    let mut flags: Vec<&str> = Vec::new();
    if let Some(Some(_)) = hint_of("--load-mode") {
        flags.extend(["--load-mode", "none"]);
    } else if hint_of("--no-mmap").is_some() {
        flags.push("--no-mmap");
    }
    match hint_of("--flash-attn") {
        Some(Some(hint)) if hint.contains("on") && hint.contains("off") => {
            flags.extend(["--flash-attn", "on"]);
        }
        Some(None) => flags.push("--flash-attn"),
        _ => {}
    }
    flags.into_iter().map(String::from).collect()
}

// ========================================================================
// Discovery and catalog
// ========================================================================

/// How deep to look below ~/models (repo dir → quant subfolder → file).
const SCAN_DEPTH: u32 = 3;

/// Split GGUF shards found by discovery:
/// (folder, base name, shard count) → shard number → (path, size).
type SplitSets = BTreeMap<(PathBuf, String, u32), BTreeMap<u32, (PathBuf, u64)>>;

fn is_gguf(path: &Path) -> bool {
    path.is_file()
        && path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("gguf"))
            .unwrap_or(false)
}

/// .gguf files up to `depth` folders down. Partial downloads (`.gguf.part`)
/// do not count.
fn collect_gguf(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if depth > 0 {
                collect_gguf(&path, depth - 1, out);
            }
        } else if is_gguf(&path) {
            out.push(path);
        }
    }
}

fn catalog_entry(repo_id: &str, name: &str, size: &str, desc: &str, quants: &[&str]) -> CatalogEntry {
    CatalogEntry {
        repo_id: repo_id.into(),
        display_name: name.into(),
        size_estimate: size.into(),
        description: desc.into(),
        quants: quants.iter().map(|q| q.to_string()).collect(),
    }
}

impl InferenceEngine for LlamaCpp {
    const KIND: &'static str = "llamacpp";

    fn build_command(config: &ServerConfig) -> HerdResult<Command> {
        let settings = settings::get_settings().unwrap_or_default();
        let bin = resolve_llama_server(settings.llama_server_path.as_deref())?.path;
        check_split_complete(Path::new(&config.model_path))?;
        let extra = extra_args(&settings, config)?;
        let recommended = if settings.recommended_flags {
            recommended_flags(&bin)
        } else {
            Vec::new()
        };

        let mut cmd = Command::new(&bin);
        cmd.args(launch_args(config, &settings, &recommended, extra));
        // RADV (Mesa) is the Vulkan driver the Linux-AMD build is tuned for.
        cmd.env("AMD_VULKAN_ICD", "RADV");
        Ok(cmd)
    }

    fn discover_models(dir: &Path) -> HerdResult<Vec<LocalModel>> {
        Ok(Self::discover_all(dir)?
            .into_iter()
            .filter(|m| m.incomplete.is_none())
            .map(|m| m.model)
            .collect())
    }

    /// GGUF models are .gguf files anywhere up to SCAN_DEPTH below the models
    /// dir. A split set (`-00001-of-0000N.gguf`) counts as one model whose
    /// size is the sum of its shards; its path is shard 1 when shards 1..N are
    /// all there, and otherwise the first shard present, marked incomplete.
    /// Vision projector files (mmproj*) are skipped.
    fn discover_all(dir: &Path) -> HerdResult<Vec<ModelEntry>> {
        let mut files = Vec::new();
        collect_gguf(dir, SCAN_DEPTH, &mut files);

        let mut out = Vec::new();
        let mut splits = SplitSets::new();

        for path in files {
            let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if file_name.to_ascii_lowercase().starts_with("mmproj") {
                continue;
            }
            let size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            if let Some(shard) = split_shard(file_name) {
                let folder = path.parent().map(Path::to_path_buf).unwrap_or_default();
                let key = (folder, shard.base.to_string(), shard.total);
                let index = shard.index;
                splits.entry(key).or_default().insert(index, (path, size));
            } else {
                let name = path
                    .file_stem()
                    .and_then(|n| n.to_str())
                    .unwrap_or("unknown")
                    .to_string();
                out.push(ModelEntry::ready(LocalModel {
                    name,
                    path: path.to_string_lossy().into_owned(),
                    size_bytes: size,
                }));
            }
        }

        for ((_, base, total), shards) in splits {
            let size_bytes: u64 = shards.values().map(|(_, size)| size).sum();
            let missing: Vec<u32> = (1..=total).filter(|i| !shards.contains_key(i)).collect();
            let Some((first, _)) = shards.into_values().next() else {
                continue;
            };
            out.push(ModelEntry {
                model: LocalModel {
                    name: base,
                    path: first.to_string_lossy().into_owned(),
                    size_bytes,
                },
                incomplete: (!missing.is_empty()).then(|| describe_missing(&missing, total)),
            });
        }
        Ok(out)
    }

    fn catalog() -> Vec<CatalogEntry> {
        vec![
            catalog_entry(
                "ggml-org/gpt-oss-120b-GGUF",
                "gpt-oss 120B",
                "~63 GB",
                "Primary target for 128 GB unified memory. Strong reasoning, MoE speed.",
                &["mxfp4"],
            ),
            catalog_entry(
                "bartowski/Llama-3.3-70B-Instruct-GGUF",
                "Llama 3.3 70B Instruct",
                "~43 GB (Q4_K_M)",
                "Broad instruction following, excellent general model.",
                &["Q4_K_M", "Q5_K_M", "Q6_K", "Q8_0"],
            ),
            catalog_entry(
                "unsloth/Qwen3-30B-A3B-GGUF",
                "Qwen3 30B A3B",
                "~19 GB (Q4_K_M)",
                "Fast MoE reasoning model. Good for quick iterations.",
                &["Q4_K_M", "Q6_K", "Q8_0"],
            ),
            catalog_entry(
                "ggml-org/gpt-oss-20b-GGUF",
                "gpt-oss 20B",
                "~12 GB",
                "Small sibling of gpt-oss 120B. Low latency.",
                &["mxfp4"],
            ),
            catalog_entry(
                "bartowski/Qwen2.5-Coder-14B-Instruct-GGUF",
                "Qwen 2.5 Coder 14B",
                "~9 GB (Q4_K_M)",
                "Code-specialized 14B model from Qwen (Nov 2024).",
                &["Q4_K_M", "Q6_K", "Q8_0"],
            ),
            catalog_entry(
                "bartowski/Meta-Llama-3.1-8B-Instruct-GGUF",
                "Llama 3.1 8B Instruct",
                "~5 GB (Q4_K_M)",
                "Fast 8B model, widely compatible. Smallest memory footprint.",
                &["Q4_K_M", "Q8_0"],
            ),
        ]
    }

    fn readiness_path() -> &'static str {
        "/health"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::models::test_dirs::{write_file, TempDir};

    // `llama-server --help` excerpts, rendered the way common_arg::to_string()
    // prints them, from the option definitions in common/arg.cpp at each tag:
    // master d327bf1f (b11869, 2026-10-24); b10874, the last build with both
    // --load-mode and --no-mmap; b8702, the local clone (2026-04-08); and
    // b6153, Fedora 44's package (b5904, Fedora 43's, defines them the same).
    const MASTER_HELP: &str = r#"----- common params -----

-fa,   --flash-attn [on|off|auto]       set Flash Attention use ('on', 'off', or 'auto', default: 'auto')
--mmproj-auto, --no-mmproj, --no-mmproj-auto
                                        whether to use multimodal projector file (if available), useful when
                                        using -hf (default: enabled)
-lm,   --load-mode MODE                 model loading mode (default: auto)
                                        - auto: mmap, unless a device does not support it
                                        - none: no special loading mode
                                        - mmap: memory-map model (if mmap disabled, slower load but may reduce
                                        pageouts if not using mlock)
                                        - mlock: force system to keep model in RAM rather than swapping or
                                        compressing
                                        - mmap+mlock: mmap + force system to keep model in RAM rather than
                                        swapping or compressing
                                        - dio: use DirectIO if available
"#;

    const B10874_HELP: &str = r#"----- common params -----

-fa,   --flash-attn [on|off|auto]       set Flash Attention use ('on', 'off', or 'auto', default: 'auto')
--mmap, --no-mmap                       DEPRECATED in favor of `--load-mode`: whether to memory-map model. (if
                                        mmap disabled, slower load but may reduce pageouts if not using mlock)
-lm,   --load-mode MODE                 model loading mode (default: auto)
                                        - auto: mmap, unless a device does not support it
                                        - none: no special loading mode
                                        - mmap: memory-map model (if mmap disabled, slower load but may reduce
                                        pageouts if not using mlock)
                                        - mlock: force system to keep model in RAM rather than swapping or
                                        compressing
                                        - mmap+mlock: mmap + force system to keep model in RAM rather than
                                        swapping or compressing
                                        - dio: use DirectIO if available
"#;

    const B8702_HELP: &str = r#"----- common params -----

-fa,   --flash-attn [on|off|auto]       set Flash Attention use ('on', 'off', or 'auto', default: 'auto')
--mlock                                 force system to keep model in RAM rather than swapping or compressing
--mmap, --no-mmap                       whether to memory-map model. (if mmap disabled, slower load but may
                                        reduce pageouts if not using mlock) (default: enabled)
"#;

    const B6153_HELP: &str = r#"----- common params -----

-fa,   --flash-attn                     enable Flash Attention (default: disabled)
--mlock                                 force system to keep model in RAM rather than swapping or compressing
--no-mmap                               do not memory-map model (slower load but may reduce pageouts if not
                                        using mlock)
"#;

    #[test]
    fn flags_follow_each_llama_server_version() {
        assert_eq!(
            recommended_flags_from_help(MASTER_HELP),
            ["--load-mode", "none", "--flash-attn", "on"]
        );
        assert_eq!(
            recommended_flags_from_help(B10874_HELP),
            ["--load-mode", "none", "--flash-attn", "on"]
        );
        assert_eq!(
            recommended_flags_from_help(B8702_HELP),
            ["--no-mmap", "--flash-attn", "on"]
        );
        assert_eq!(recommended_flags_from_help(B6153_HELP), ["--no-mmap", "--flash-attn"]);
    }

    #[test]
    fn unknown_or_missing_forms_give_no_flags() {
        assert!(recommended_flags_from_help("").is_empty());
        assert!(recommended_flags_from_help(
            "llama-server: error while loading shared libraries: libvulkan.so.1"
        )
        .is_empty());
        // Mentions inside descriptions are not definitions.
        let prose = "--mlock                                 keep the model in RAM\n\
                     \x20                                       see --load-mode none or --no-mmap\n";
        assert!(recommended_flags_from_help(prose).is_empty());
        // --no-mmproj is not --no-mmap.
        let without_load_mode = MASTER_HELP.replace("--load-mode", "--lazy-thing");
        assert_eq!(
            recommended_flags_from_help(&without_load_mode),
            ["--flash-attn", "on"]
        );
        // A flash-attention value Herd does not know: pass nothing rather than guess.
        let odd = "-fa,   --flash-attn MODE                set Flash Attention mode\n";
        assert!(recommended_flags_from_help(odd).is_empty());
    }

    #[test]
    fn help_option_names_and_value_hints() {
        assert_eq!(
            help_options(MASTER_HELP),
            vec![
                (vec!["-fa", "--flash-attn"], Some("[on|off|auto]")),
                (vec!["--mmproj-auto", "--no-mmproj", "--no-mmproj-auto"], None),
                (vec!["-lm", "--load-mode"], Some("MODE")),
            ]
        );
        assert_eq!(
            help_options(B6153_HELP)[0],
            (vec!["-fa", "--flash-attn"], None)
        );
        assert_eq!(
            help_options("  -mmp, --mmap <0|1>  (deprecated)\r\n"),
            vec![(vec!["-mmp", "--mmap"], Some("<0|1>"))]
        );
    }

    #[test]
    fn extra_args_split_shell_style() {
        let parse = |s: &str| parse_extra_args(s, "Settings").unwrap();
        assert_eq!(
            parse(r#"--alias "Llama 3 70B" -b 512"#),
            ["--alias", "Llama 3 70B", "-b", "512"]
        );
        assert_eq!(
            parse(r#"--chat-template-kwargs '{"enable_thinking":false}'"#),
            ["--chat-template-kwargs", r#"{"enable_thinking":false}"#]
        );
        assert_eq!(parse(r"--mmproj /m/a\ b.gguf"), ["--mmproj", "/m/a b.gguf"]);
        assert_eq!(parse("  "), Vec::<String>::new());
        // Flags that merely start like a managed one are fine.
        assert_eq!(
            parse("--model-draft d.gguf -md d.gguf -mg 0 --models-dir x --hostname y"),
            ["--model-draft", "d.gguf", "-md", "d.gguf", "-mg", "0", "--models-dir", "x", "--hostname", "y"]
        );
    }

    #[test]
    fn extra_args_refuse_bad_quotes_and_managed_flags() {
        let err = |s: &str| parse_extra_args(s, "Settings").unwrap_err().to_string();
        assert!(err(r#"--alias "Llama"#).contains("unclosed quote"));
        assert!(err("--alias it's").contains("unclosed quote"));
        assert!(err(r"-b 512 \").contains("trailing backslash"));
        for (args, flag) in [
            ("--port 9000", "--port"),
            ("--port=9000", "--port"),
            ("--host 0.0.0.0", "--host"),
            ("--host=::", "--host"),
            ("-m x.gguf", "-m"),
            ("-m=x.gguf", "-m"),
            ("--model x.gguf", "--model"),
            ("-b 512 --model=x.gguf", "--model"),
        ] {
            let e = err(args);
            assert!(e.contains(&format!("set {flag},")), "{args}: {e}");
            assert!(e.contains("in Settings"), "{args}: {e}");
        }
    }

    fn server_config(extra: Option<&str>) -> ServerConfig {
        serde_json::from_value(serde_json::json!({
            "model_path": "/m/x.gguf",
            "host": "127.0.0.1",
            "port": 8080,
            "ctx_size": 8192,
            "threads": 8,
            "extra_args": extra,
        }))
        .unwrap()
    }

    #[test]
    fn launch_args_order_herd_recommended_settings_preset() {
        let settings = Settings {
            ctx_size: Some(32768),
            n_gpu_layers: Some(999),
            threads: None,
            extra_args: Some("--parallel 2 --alias 'From Settings'".into()),
            ..Settings::default()
        };
        let config = server_config(Some("--parallel 4"));
        let extra = extra_args(&settings, &config).unwrap();
        let recommended: Vec<String> = ["--load-mode", "none", "--flash-attn", "on"]
            .map(String::from)
            .to_vec();
        assert_eq!(
            launch_args(&config, &settings, &recommended, extra),
            [
                "--model", "/m/x.gguf", "--host", "127.0.0.1", "--port", "8080",
                "--ctx-size", "8192", "--n-gpu-layers", "999", "--threads", "8",
                "--load-mode", "none", "--flash-attn", "on",
                "--parallel", "2", "--alias", "From Settings",
                "--parallel", "4",
            ]
        );
        // A bad preset string is named as such.
        let err = extra_args(&settings, &server_config(Some("--port 1")))
            .unwrap_err()
            .to_string();
        assert!(err.contains("the Server page or preset"), "{err}");
    }

    #[test]
    fn recommended_flags_default_on_for_older_settings_files() {
        let old: Settings = serde_json::from_str(r#"{"default_port": 8080}"#).unwrap();
        assert!(old.recommended_flags);
        let off: Settings = serde_json::from_str(r#"{"recommended_flags": false}"#).unwrap();
        assert!(!off.recommended_flags);
    }

    #[test]
    fn missing_shards_are_described_compactly() {
        assert_eq!(describe_missing(&[2], 3), "missing shard 2 of 3");
        assert_eq!(describe_missing(&[2, 3], 3), "missing shards 2-3 of 3");
        assert_eq!(describe_missing(&[1, 3, 4, 5, 9], 9), "missing shards 1, 3-5, 9 of 9");
        assert_eq!(
            describe_missing(&[1, 3, 5, 7, 9, 11, 13], 13),
            "missing shards 1, 3, 5, 7, 9, … of 13"
        );
    }

    #[test]
    fn launching_an_incomplete_split_set_is_refused() {
        let dir = TempDir::new("launch-split");
        let first = dir.path().join("m-00001-of-00002.gguf");
        write_file(&first, 1);
        // A shard of another split of the same name does not count.
        write_file(&dir.path().join("m-00002-of-00003.gguf"), 1);
        let err = check_split_complete(&first).unwrap_err().to_string();
        assert!(err.contains("missing shard 2 of 2"), "{err}");
        write_file(&dir.path().join("m-00002-of-00002.gguf"), 1);
        assert!(check_split_complete(&first).is_ok());
        assert!(check_split_complete(&dir.path().join("single.gguf")).is_ok());
    }

    #[test]
    fn discovery_groups_split_sets_and_ignores_partials() {
        let dir = TempDir::new("discover");
        let models = dir.path();
        write_file(&models.join("o__r/single-Q4_K_M.gguf"), 5);
        write_file(&models.join("o__r/single-Q8_0.gguf.part"), 5);
        write_file(&models.join("o__r/mmproj-model-f16.gguf"), 5);
        write_file(&models.join("o__r/Q4_K_M/big-Q4_K_M-00001-of-00002.gguf"), 3);
        write_file(&models.join("o__r/Q4_K_M/big-Q4_K_M-00002-of-00002.gguf"), 4);
        write_file(&models.join("o__r/Q8_0/big-Q8_0-00001-OF-00003.GGUF"), 1);
        write_file(&models.join("o__r/Q8_0/big-Q8_0-00003-of-00003.gguf.part"), 1);

        let mut all = LlamaCpp::discover_all(models).unwrap();
        all.sort_by(|a, b| a.name.cmp(&b.name));
        let summary: Vec<(&str, u64, Option<&str>)> = all
            .iter()
            .map(|m| (m.name.as_str(), m.size_bytes, m.incomplete.as_deref()))
            .collect();
        assert_eq!(
            summary,
            [
                ("big-Q4_K_M", 7, None),
                ("big-Q8_0", 1, Some("missing shards 2-3 of 3")),
                ("single-Q4_K_M", 5, None),
            ]
        );
        assert!(all[0].path.ends_with("big-Q4_K_M-00001-of-00002.gguf"));
        assert!(all[1].path.ends_with("big-Q8_0-00001-OF-00003.GGUF"));
        assert_eq!(LlamaCpp::discover_models(models).unwrap().len(), 2);
    }

    /// An executable stand-in for llama-server.
    fn plant(path: &Path) {
        write_file(path, 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    fn search_from(home: &Path) -> SearchEnv {
        SearchEnv {
            home: Some(home.to_path_buf()),
            exe: None,
            cwd: None,
            path_var: None,
        }
    }

    #[test]
    fn resolver_order_settings_builds_path_home() {
        let dir = TempDir::new("resolve");
        let home = dir.path().join("home");
        let lm = home.join("Llama-Manager/Linux-AMD");
        let usr_bin = dir.path().join("usr/bin");
        let mut search = search_from(&home);
        search.path_var = Some(env::join_paths([&usr_bin]).unwrap());

        let err = resolve_in(None, &search).unwrap_err().to_string();
        assert!(err.contains("llama-server not found"), "{err}");

        plant(&home.join("llama.cpp/build/bin").join(SERVER_EXE));
        assert_eq!(resolve_in(None, &search).unwrap().source, ServerSource::HomeBuild);

        // Fedora's /usr/bin/llama-server beats ~/llama.cpp ...
        plant(&usr_bin.join(SERVER_EXE));
        let found = resolve_in(None, &search).unwrap();
        assert_eq!(found.source, ServerSource::Path);
        assert_eq!(found.path, usr_bin.join(SERVER_EXE));

        // ... but a Llama-Manager build beats PATH, the current layout first.
        let legacy = lm.join("llama.cpp/build/bin").join(SERVER_EXE);
        plant(&legacy);
        let found = resolve_in(None, &search).unwrap();
        assert_eq!((found.source, &found.path), (ServerSource::LlamaManager, &legacy));
        let current = lm.join("build/bin").join(SERVER_EXE);
        plant(&current);
        let found = resolve_in(None, &search).unwrap();
        assert_eq!(found.path, current);
        assert_eq!(
            found.to_string(),
            format!("{} (Llama-Manager build)", found.path.display())
        );

        // The Settings path wins, and a bad one is an error, not a fallback.
        let custom = dir.path().join("custom").join(SERVER_EXE);
        plant(&custom);
        let found = resolve_in(Some(custom.to_str().unwrap()), &search).unwrap();
        assert_eq!((found.source, found.path), (ServerSource::Settings, custom));
        let missing = dir.path().join("nope").join(SERVER_EXE);
        let err = resolve_in(Some(missing.to_str().unwrap()), &search)
            .unwrap_err()
            .to_string();
        assert!(err.contains("not found at"), "{err}");
        assert_eq!(resolve_in(Some("  "), &search).unwrap().path, current);
    }

    #[test]
    fn resolver_searches_above_the_executable_after_home() {
        let dir = TempDir::new("exe-roots");
        let repo = dir.path().join("data/Llama-Manager");
        let mut search = search_from(&dir.path().join("home"));
        search.exe = Some(repo.join("desktop/src-tauri/target/release/herd"));
        let built = repo.join("Linux-AMD/build/bin").join(SERVER_EXE);
        plant(&built);
        assert_eq!(resolve_in(None, &search).unwrap().path, built);

        let in_home = dir.path().join("home/Llama-Manager/Linux-AMD/build/bin").join(SERVER_EXE);
        plant(&in_home);
        assert_eq!(resolve_in(None, &search).unwrap().path, in_home);
    }

    #[test]
    fn relative_path_entries_are_ignored() {
        let dir = TempDir::new("relpath");
        let abs = dir.path().join("bin");
        plant(&abs.join(SERVER_EXE));
        assert_eq!(find_on_path(OsStr::new("bin")), None);
        assert_eq!(find_on_path(OsStr::new("")), None);
        let var = env::join_paths([&abs]).unwrap();
        assert_eq!(find_on_path(&var), Some(abs.join(SERVER_EXE)));
    }

    #[test]
    fn blocking_runs_inline_without_a_runtime() {
        assert_eq!(blocking(|| 7), 7);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn blocking_moves_off_a_multi_thread_worker() {
        assert_eq!(blocking(|| 7), 7);
    }

    #[tokio::test]
    async fn blocking_runs_inline_on_a_current_thread_runtime() {
        assert_eq!(blocking(|| 7), 7);
    }

    #[cfg(unix)]
    mod unix {
        use super::*;
        use std::os::unix::fs::PermissionsExt;

        fn chmod(path: &Path, mode: u32) {
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        }

        /// A shell script standing in for llama-server.
        fn fake_server(path: &Path, body: &str) {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
            chmod(path, 0o755);
        }

        #[test]
        fn probe_runs_once_per_binary_version() {
            let dir = TempDir::new("probe");
            let runs = dir.path().join("runs");
            let help = dir.path().join("help.txt");
            fs::write(&help, MASTER_HELP).unwrap();
            let bin = dir.path().join("bin").join(SERVER_EXE);
            let script = format!("echo run >> '{}'\ncat '{}'", runs.display(), help.display());
            fake_server(&bin, &script);
            let run_count = || fs::read_to_string(&runs).unwrap().lines().count();

            assert_eq!(recommended_flags(&bin), ["--load-mode", "none", "--flash-attn", "on"]);
            assert_eq!(recommended_flags(&bin), ["--load-mode", "none", "--flash-attn", "on"]);
            assert_eq!(run_count(), 1);

            // A rebuilt binary (another size) is probed again.
            fs::write(&help, B6153_HELP).unwrap();
            fake_server(&bin, &format!("{script}\n# rebuilt"));
            assert_eq!(recommended_flags(&bin), ["--no-mmap", "--flash-attn"]);
            assert_eq!(run_count(), 2);
        }

        #[test]
        fn a_hanging_help_times_out() {
            let dir = TempDir::new("hang");
            let bin = dir.path().join(SERVER_EXE);
            fake_server(&bin, "exec sleep 30");
            let started = Instant::now();
            assert_eq!(help_text(&bin, Duration::from_millis(300)), None);
            assert!(started.elapsed() < Duration::from_secs(10));
        }

        #[test]
        fn trust_rules_for_owner_and_mode() {
            assert_eq!(owner_mode_problem(1000, 0o40755, 1000), None);
            assert_eq!(owner_mode_problem(0, 0o40755, 1000), None);
            assert_eq!(owner_mode_problem(1000, 0o40775, 1000), None);
            assert_eq!(owner_mode_problem(1001, 0o40755, 1000), Some("is owned by another user"));
            assert_eq!(owner_mode_problem(1000, 0o41777, 1000), Some("is world-writable"));
            assert_eq!(owner_mode_problem(0, 0o40777, 1000), Some("is world-writable"));
        }

        #[test]
        fn a_build_planted_under_a_world_writable_folder_is_never_picked() {
            let dir = TempDir::new("planted");
            // Stands in for /tmp, where an AppImage mounts.
            let tmp = dir.path().join("tmp");
            fs::create_dir_all(&tmp).unwrap();
            chmod(&tmp, 0o1777);
            plant(&tmp.join("Linux-AMD/build/bin").join(SERVER_EXE));
            let home = dir.path().join("home");
            let mut search = search_from(&home);
            search.exe = Some(tmp.join(".mount_Herd/usr/bin/herd"));
            search.cwd = Some(tmp.clone());

            let err = resolve_in(None, &search).unwrap_err().to_string();
            assert!(err.contains(&format!("{} is world-writable", tmp.display())), "{err}");

            plant(&home.join("llama.cpp/build/bin").join(SERVER_EXE));
            let found = resolve_in(None, &search).unwrap();
            assert_eq!(found.source, ServerSource::HomeBuild);
            assert_eq!(found.skipped.len(), 1, "{found}");
            assert!(found.to_string().contains("; skipped "), "{found}");
            chmod(&tmp, 0o755);
        }

        #[test]
        fn a_world_writable_folder_below_the_root_also_counts() {
            let dir = TempDir::new("loose-bin");
            let home = dir.path().join("home");
            let bin_dir = home.join("Llama-Manager/Linux-AMD/build/bin");
            plant(&bin_dir.join(SERVER_EXE));
            chmod(&bin_dir, 0o777);
            let err = resolve_in(None, &search_from(&home)).unwrap_err().to_string();
            assert!(err.contains("is world-writable"), "{err}");
            chmod(&bin_dir, 0o755);
            assert!(resolve_in(None, &search_from(&home)).is_ok());
        }

        #[test]
        fn non_executable_binaries_are_refused_or_skipped() {
            let dir = TempDir::new("noexec");
            let home = dir.path().join("home");
            let bin = home.join("Llama-Manager/Linux-AMD/build/bin").join(SERVER_EXE);
            plant(&bin);
            chmod(&bin, 0o644);
            let err = resolve_in(Some(bin.to_str().unwrap()), &search_from(&home))
                .unwrap_err()
                .to_string();
            assert!(err.contains("is not executable"), "{err}");
            let err = resolve_in(None, &search_from(&home)).unwrap_err().to_string();
            assert!(err.contains("it is not executable"), "{err}");
        }
    }
}
