use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::env;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use super::launch::{
    flatten, inherited_env, llama_config_files, router_child_notes, ArgGroup, EnvChange, KeyPlan,
    ProposalRule, ResolveMode, ResolveOptions, Resolved, ROUTER_CHILD_VARS,
};
use super::option_grammar::{definition, OptionGrammar};
use super::{origins, InferenceEngine, Readiness};
use crate::commands::models::model_files::{model_id, ModelId};
use crate::commands::models::{
    is_delete_staging, is_downloading, is_partial_projector, is_whole_projector, model_file_name,
    split_shard, with_suffix, CatalogEntry, LocalModel, ModelEntry,
};
use crate::commands::server::ServerConfig;
use crate::commands::settings::{self, Settings};
use crate::launch_policy::Provenance;
use crate::paths::DataRoot;
use crate::{IonError, IonResult};

pub struct LlamaCpp;

/// The environment of every llama-server ion runs, the `--help` probe and
/// Doctor's `--version` included: RADV, which is specific to the Linux-AMD
/// backend, never the Windows CUDA engine; and neither router-child
/// variable: the port variable makes llama-server a router child, and the
/// role variable sets that child's role.
fn platform_env() -> Vec<EnvChange> {
    let mut env = Vec::new();
    #[cfg(target_os = "linux")]
    env.push(EnvChange::Set("AMD_VULKAN_ICD".into(), "RADV".into()));
    env.extend(ROUTER_CHILD_VARS.map(|name| EnvChange::Remove(name.into())));
    env
}

/// `platform_env` on a run of llama-server that is not a launch.
pub(crate) fn apply_platform_env(cmd: &mut std::process::Command) {
    for change in platform_env() {
        change.apply(cmd);
    }
}

const SERVER_EXE: &str = if cfg!(windows) {
    "llama-server.exe"
} else {
    "llama-server"
};

/// The llama.cpp build ion is accepted with, and the first choice in its
/// engines folder. On Windows, Doctor checks the executable's version, not
/// merely the folder name returned by discovery.
pub const PINNED_BUILD: u32 = 12110;

/// ion's engines folder for llama.cpp, below its local data folder. It holds
/// one folder per build.
const ENGINES_DIR: &str = "engines/llama.cpp";

/// The end of the names of llama.cpp's ready-made CUDA files for this system,
/// and of the documented build folder they are unpacked into.
const CUDA_FILES: &str = if cfg!(windows) {
    "win-cuda-13.4-x64"
} else {
    "ubuntu-cuda-13.4-x64"
};

// ========================================================================
// Locating llama-server
// ========================================================================

/// Legacy build trees below a root: the current layout (setup.sh builds
/// into Linux-AMD/build), then the older one.
#[cfg(not(windows))]
const LLAMA_MANAGER_BUILDS: [&str; 2] = ["Linux-AMD/build/bin", "Linux-AMD/llama.cpp/build/bin"];

/// Where a resolved llama-server binary came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerSource {
    /// The path set in Settings.
    Settings,
    /// A versioned installation under ion's local engines folder.
    Engines { build: u32 },
    /// A legacy build tree: Linux-AMD/build/bin or the older
    /// Linux-AMD/llama.cpp/build/bin.
    #[cfg_attr(windows, allow(dead_code))] // Windows never searches legacy trees.
    LlamaManager,
    /// ~/.local/bin, which a login shell puts on PATH and a desktop
    /// launcher's environment may not.
    #[cfg_attr(windows, allow(dead_code))] // Windows has no ~/.local/bin.
    LocalBin,
    /// The first llama-server on PATH.
    Path,
    /// ~/llama.cpp/build/bin, a manual upstream build.
    HomeBuild,
}

impl ServerSource {
    pub fn label(self) -> &'static str {
        match self {
            ServerSource::Settings => "set in Settings",
            ServerSource::Engines { .. } => "ion engines folder",
            ServerSource::LlamaManager => "legacy build tree",
            ServerSource::LocalBin => "~/.local/bin",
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
    /// What ion's engines folder holds that cannot be used as it is, as
    /// "<path>: <reason>". Setting such a path in Settings is no way out.
    pub unusable: Vec<String>,
}

/// "<path> (<source>)", then what cannot be used and any skipped binaries.
impl fmt::Display for ServerBinary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.path.display(), self.source.label())?;
        for note in self.unusable.iter().chain(&self.skipped) {
            write!(f, "; skipped {note}")?;
        }
        Ok(())
    }
}

/// Resolve the llama-server binary, in this order:
/// 1. the Settings path, which must be an executable file (an error if not);
/// 2. engines/llama.cpp in ion's local data folder, pinned build first,
///    otherwise the highest numbered build;
/// 3. On Linux, the legacy build trees, Linux-AMD/build/bin then the
///    older Linux-AMD/llama.cpp/build/bin, in the folders above the executable
///    and the working directory;
/// 4. On Linux, ~/.local/bin, unless PATH names it;
/// 5. PATH;
/// 6. ~/llama.cpp/build/bin.
///
/// The builds come before PATH because Fedora 43/44 ship an old llama-server
/// (b5904/b6153) in /usr/bin. ~/.local/bin comes before PATH because a login
/// shell puts it first, while ion started from the applications menu or by
/// systemd gets a PATH without it; a PATH that names it keeps its own order.
/// A build is skipped when its root, a folder
/// below it on the way, or the binary is world-writable or owned by another
/// user, so a binary planted under /tmp (where an AppImage mounts) is never
/// picked.
pub fn resolve_llama_server(root: &DataRoot, configured: Option<&str>) -> IonResult<ServerBinary> {
    resolve_in(configured, &SearchEnv::current(root))
}

/// The path `resolve_llama_server` finds, or None (also for a bad Settings path).
pub fn find_llama_server(root: &DataRoot, configured: Option<&str>) -> Option<PathBuf> {
    resolve_llama_server(root, configured).ok().map(|b| b.path)
}

/// What the search looks at, so tests can point it at temp folders.
struct SearchEnv {
    home: Option<PathBuf>,
    /// ion's local data folder, whose engines folder is searched.
    local_data: Option<PathBuf>,
    #[cfg_attr(windows, allow(dead_code))]
    exe: Option<PathBuf>,
    #[cfg_attr(windows, allow(dead_code))]
    cwd: Option<PathBuf>,
    path_var: Option<OsString>,
}

impl SearchEnv {
    fn current(root: &DataRoot) -> Self {
        Self {
            home: dirs::home_dir(),
            local_data: root.local_data_dir().ok(),
            exe: env::current_exe().ok(),
            cwd: env::current_dir().ok(),
            path_var: env::var_os("PATH"),
        }
    }

    /// Every folder above the executable, then above the working directory,
    /// nearest first.
    #[cfg(not(windows))]
    fn build_roots(&self) -> Vec<PathBuf> {
        let mut roots: Vec<PathBuf> = Vec::new();
        let mut add = |dir: &Path| {
            if !roots.iter().any(|r| r == dir) {
                roots.push(dir.to_path_buf());
            }
        };
        let starts = [
            self.exe.as_deref().and_then(Path::parent),
            self.cwd.as_deref(),
        ];
        for start in starts.into_iter().flatten() {
            for dir in start.ancestors() {
                add(dir);
            }
        }
        roots
    }
}

fn resolve_in(configured: Option<&str>, search: &SearchEnv) -> IonResult<ServerBinary> {
    if let Some(p) = configured.map(str::trim).filter(|s| !s.is_empty()) {
        let path = PathBuf::from(p);
        let metadata = fs::metadata(&path).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                IonError::dependency(format!(
                    "llama-server not found at {p} (set in Settings). Install the engine or correct its path in Settings."
                ))
            } else {
                IonError::io(&path, error)
            }
        })?;
        if !metadata.is_file() {
            return Err(IonError::validation(format!(
                "The llama-server path in Settings points to {p}. Select the llama-server binary file."
            )));
        }
        if !is_executable_file(&metadata) {
            return Err(IonError::validation(format!(
                "{p} (set in Settings) is not executable. Run chmod +x on it, or pick the \
                 llama-server binary."
            )));
        }
        return Ok(ServerBinary {
            path,
            source: ServerSource::Settings,
            skipped: Vec::new(),
            unusable: Vec::new(),
        });
    }

    let engines = match &search.local_data {
        Some(local) => installed_engine(local),
        None if cfg!(windows) => {
            return Err(IonError::upstream("Cannot locate LocalAppData for ion's engine search. Set an explicit engine path in Settings.".into(), false));
        }
        None => EnginesFolder::default(),
    };
    let unusable = engines.unusable;
    let mut skipped = engines.passed_over;
    if let Some((path, build)) = engines.found {
        return Ok(ServerBinary {
            path,
            source: ServerSource::Engines { build },
            skipped,
            unusable,
        });
    }
    #[cfg(not(windows))]
    for root in search.build_roots() {
        for rel in LLAMA_MANAGER_BUILDS {
            if let Some(path) = trusted_build(&root, rel, &mut skipped) {
                return Ok(ServerBinary {
                    path,
                    source: ServerSource::LlamaManager,
                    skipped,
                    unusable,
                });
            }
        }
    }
    #[cfg(not(windows))]
    if let Some(home) = search.home.as_ref().filter(|home| {
        let local_bin = home.join(".local/bin");
        !search
            .path_var
            .as_deref()
            .is_some_and(|path| env::split_paths(path).any(|dir| dir == local_bin))
    }) {
        if let Some(path) = trusted_build(home, ".local/bin", &mut skipped) {
            return Ok(ServerBinary {
                path,
                source: ServerSource::LocalBin,
                skipped,
                unusable,
            });
        }
    }
    if let Some(path) = search.path_var.as_deref().and_then(find_on_path) {
        return Ok(ServerBinary {
            path,
            source: ServerSource::Path,
            skipped,
            unusable,
        });
    }
    if let Some(home) = &search.home {
        if let Some(path) = trusted_build(home, "llama.cpp/build/bin", &mut skipped) {
            return Ok(ServerBinary {
                path,
                source: ServerSource::HomeBuild,
                skipped,
                unusable,
            });
        }
    }
    // Elsewhere an engines folder that cannot be read is only noted: most
    // Linux engines are in one of the other places.
    #[cfg(windows)]
    if let Some(error) = engines.error {
        return Err(error);
    }

    #[cfg(not(windows))]
    let mut msg = String::from(
        "llama-server not found. Build it as docs/install.md describes, or set its path in \
         Settings.",
    );
    #[cfg(not(windows))]
    msg.push_str(&ready_made_files(search.local_data.as_deref()));
    #[cfg(windows)]
    let mut msg = format!(
        "llama-server not found. Extract llama-b{PINNED_BUILD}-bin-win-cuda-13.4-x64.zip and \
         cudart-llama-bin-win-cuda-13.4-x64.zip together into \
         %LOCALAPPDATA%\\com.ion-llm.app\\engines\\llama.cpp\\b{PINNED_BUILD}-win-cuda-13.4-x64, \
         or set the executable path in Settings."
    );
    if !unusable.is_empty() {
        msg.push_str(&format!(" Not usable: {}.", unusable.join("; ")));
    }
    if !skipped.is_empty() {
        msg.push_str(&format!(
            " Passed over: {}. To use one of them anyway, set its path in Settings.",
            skipped.join("; ")
        ));
    }
    Err(IonError::dependency(msg))
}

/// Where the ready-made files for NVIDIA cards go, for the text that says no
/// llama-server was found.
#[cfg(not(windows))]
fn ready_made_files(local: Option<&Path>) -> String {
    let folder = local
        .unwrap_or(Path::new("~/.local/share/com.ion-llm.app"))
        .join(ENGINES_DIR)
        .join(documented_folder());
    format!(
        " For NVIDIA cards, llama.cpp's release b{PINNED_BUILD} has ready-made files: unpack \
         llama-b{PINNED_BUILD}-bin-{CUDA_FILES}.tar.gz and \
         cudart-llama-b{PINNED_BUILD}-bin-{CUDA_FILES}.tar.gz, both with \
         tar --strip-components=1, into the one folder {}.",
        folder.display()
    )
}

/// The documented folder name of the pinned build.
fn documented_folder() -> String {
    format!("b{PINNED_BUILD}-{CUDA_FILES}")
}

/// What ion's engines folder gave.
#[derive(Default)]
struct EnginesFolder {
    /// The binary to use and the build its folder names.
    found: Option<(PathBuf, u32)>,
    /// Notes about what cannot be used as it is: a folder that cannot be
    /// read, or files unpacked one folder too deep.
    unusable: Vec<String>,
    /// Notes about builds that `trusted_build` passed over.
    passed_over: Vec<String>,
    /// The first error while reading the folder.
    #[cfg_attr(not(windows), allow(dead_code))] // Only Windows stops on it.
    error: Option<IonError>,
}

/// A build in the engines folder.
struct InstalledBuild {
    build: u32,
    folder: String,
    /// Its llama-server, when that is one folder deeper than ion looks.
    too_deep: Option<PathBuf>,
}

/// The build to use from the engines folder below `local`: the pinned one,
/// else the highest number; among equal numbers the documented folder name,
/// then the first by name. A build that cannot be used is noted, and the next
/// one is tried.
fn installed_engine(local: &Path) -> EnginesFolder {
    let mut result = EnginesFolder::default();
    let root = local.join(ENGINES_DIR);
    let entries = match fs::read_dir(&root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return result,
        Err(e) => {
            result.unusable.push(format!(
                "{}: cannot inspect engines folder: {e}",
                root.display()
            ));
            result.error = Some(IonError::io(&root, e));
            return result;
        }
    };
    let mut builds = Vec::new();
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                result.unusable.push(format!(
                    "{}: cannot inspect build entry: {e}",
                    root.display()
                ));
                result.error.get_or_insert_with(|| IonError::io(&root, e));
                continue;
            }
        };
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let build = build_folder(name);
        let too_deep = if build.is_some() && entry.path().join(SERVER_EXE).is_file() {
            None
        } else if cfg!(windows) {
            continue; // The Windows archives have no top folder.
        } else {
            match unpacked_too_deep(&entry.path()) {
                Some(path) => Some(path),
                None => continue,
            }
        };
        if let Some(build) = build.or_else(|| archive_folder(name)) {
            builds.push(InstalledBuild {
                build,
                folder: name.to_string(),
                too_deep,
            });
        }
    }
    let documented = documented_folder();
    builds.sort_by(|a, b| {
        (b.build == PINNED_BUILD)
            .cmp(&(a.build == PINNED_BUILD))
            .then_with(|| b.build.cmp(&a.build))
            .then_with(|| a.too_deep.is_some().cmp(&b.too_deep.is_some()))
            .then_with(|| (b.folder == documented).cmp(&(a.folder == documented)))
            .then_with(|| a.folder.cmp(&b.folder))
    });
    for InstalledBuild {
        build,
        folder,
        too_deep,
    } in builds
    {
        if let Some(path) = too_deep {
            // The archives for other graphics cards have the same top folder.
            let cuda = path.with_file_name("libggml-cuda.so").is_file();
            let why = if cuda {
                " With the CUDA libraries in another folder it would run without the graphics \
                 cards."
            } else {
                ""
            };
            let target = if build_folder(&folder).is_some() {
                folder
            } else if cuda && build == PINNED_BUILD {
                documented.clone()
            } else {
                format!("b{build}")
            };
            result.unusable.push(format!(
                "{}: it was unpacked one folder too deep.{why} Unpack its files again with \
                 tar --strip-components=1 into {}",
                path.display(),
                root.join(target).display()
            ));
            continue;
        }
        let rel = Path::new(ENGINES_DIR).join(folder);
        if let Some(path) = trusted_build(local, rel, &mut result.passed_over) {
            result.found = Some((path, build));
            break;
        }
    }
    result
}

/// The build number of an engines folder named `b<number>` or
/// `b<number>-<anything>`.
fn build_folder(name: &str) -> Option<u32> {
    let tail = name.strip_prefix('b')?;
    let digits = tail.split_once('-').map_or(tail, |(digits, _)| digits);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// The build number of a folder named as llama.cpp's Linux archives name
/// their top folder, `llama-b<number>`, or as the archive itself.
fn archive_folder(name: &str) -> Option<u32> {
    build_folder(name.strip_prefix("llama-")?)
}

/// The llama-server that unpacking an archive with its top folder left in or
/// below `dir`, an entry of the engines folder: in `dir` when that is the top
/// folder, else in a top folder inside `dir`.
fn unpacked_too_deep(dir: &Path) -> Option<PathBuf> {
    let is_top = |path: &Path| {
        path.file_name()
            .and_then(OsStr::to_str)
            .is_some_and(|name| archive_folder(name).is_some())
    };
    let inside = fs::read_dir(dir).ok()?.flatten().map(|entry| entry.path());
    std::iter::once(dir.to_path_buf())
        .chain(inside)
        .filter(|path| is_top(path))
        .map(|path| path.join(SERVER_EXE))
        .filter(|path| path.is_file())
        .min()
}

/// `root/rel/llama-server` when it is an executable file and neither `root`,
/// nor a folder below it on the way, nor the binary is world-writable or
/// owned by another user (root counts as trusted). A binary passed over is
/// noted in `skipped`.
fn trusted_build(root: &Path, rel: impl AsRef<Path>, skipped: &mut Vec<String>) -> Option<PathBuf> {
    let rel = rel.as_ref();
    let candidate = root.join(rel).join(SERVER_EXE);
    if !candidate.is_file() {
        return None;
    }
    let mut dir = root.to_path_buf();
    let mut chain = vec![dir.clone()];
    for part in rel.components() {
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

fn is_executable(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|metadata| is_executable_file(&metadata))
}

fn is_executable_file(metadata: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    metadata.is_file()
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

/// Flags ion sets itself from the server config.
pub(crate) use super::arguments::{extra_args_words, parse_extra_args, resplit};
#[cfg(test)]
use super::arguments::{split_posix, split_windows};

/// The Extra arguments in Settings and those of this launch (Home's Options
/// or a saved setup), each parsed on its own, so an error names where it was set.
pub(super) fn extra_lists(
    settings: &Settings,
    config: &ServerConfig,
) -> IonResult<(Vec<String>, Vec<String>)> {
    Ok((
        parse_extra_args(settings.extra_args.as_deref().unwrap_or(""), "Settings")?,
        parse_extra_args(
            config.extra_args.as_deref().unwrap_or(""),
            "Home's Options or a saved setup",
        )?,
    ))
}

/// Both lists of `extra_lists`, Settings first.
#[cfg(test)]
fn extra_args(settings: &Settings, config: &ServerConfig) -> IonResult<Vec<String>> {
    let (settings_extra, launch_extra) = extra_lists(settings, config)?;
    Ok([settings_extra, launch_extra].concat())
}

/// What a launch passes to `bin`, grouped by source, and `bin`'s option
/// grammar when the launch reads one: `launch_groups` with the flags the
/// Recommended flags toggle adds (`probe_for`). Blocking: the first probe of
/// a binary runs its `--help`.
fn server_groups(
    config: &ServerConfig,
    settings: &Settings,
    bin: &Path,
    want_grammar: bool,
) -> IonResult<(Vec<ArgGroup>, Option<Arc<OptionGrammar>>)> {
    let (settings_extra, launch_extra) = extra_lists(settings, config)?;
    let advanced = config
        .advanced
        .as_deref()
        .filter(|o| **o != super::advanced::AdvancedOptions::default());
    let mut probe = probe_for(settings, config, bin, want_grammar || advanced.is_some());
    let mut typed = Vec::new();
    if let Some(options) = advanced {
        if probe.grammar.is_none() {
            return Err(probe.options_error());
        }
        typed = options.words(&probe.catalog, [&settings_extra, &launch_extra])?;
        // A typed value owns its option. Remove just that recommended option
        // and its value, respecting bare switches on older builds.
        if let Some(grammar) = &probe.grammar {
            let mut keep = Vec::new();
            let mut it = probe.flags.recommended.into_iter();
            while let Some(flag) = it.next() {
                let arity = grammar.lookup(&flag).map_or(0, |spec| spec.arity) as usize;
                let values = it.by_ref().take(arity);
                if (options.flash_attention.is_some() && flag == "--flash-attn")
                    || (options.load_mode.is_some()
                        && matches!(flag.as_str(), "--load-mode" | "--no-mmap"))
                {
                    values.for_each(drop);
                } else {
                    keep.push(flag);
                    keep.extend(values);
                }
            }
            probe.flags.recommended = keep;
        }
    }
    let mut groups = launch_groups(config, settings, &probe.flags, settings_extra, launch_extra);
    if !typed.is_empty() {
        let at = extra_at(&groups);
        groups.insert(
            at,
            ArgGroup {
                provenance: Provenance::Launch,
                words: typed,
                shown: None,
                note: None,
            },
        );
    }
    Ok((groups, probe.grammar))
}

/// Where the first group of Extra arguments is in `groups`, or would be.
fn extra_at(groups: &[ArgGroup]) -> usize {
    groups
        .iter()
        .position(|group| {
            matches!(
                group.provenance,
                Provenance::ExtraArgsSettings | Provenance::ExtraArgsLaunch
            )
        })
        .unwrap_or(groups.len())
}

/// llama-server's option for the usage figures at `/metrics`.
const METRICS: &str = "--metrics";

/// Adds `--metrics` to the launch in `groups`, for the Settings switch, unless
/// its arguments already give it. An engine refuses to start with an option it
/// does not know, so without it in the `grammar` read from its `--help`
/// nothing is added, and the note for the server log is returned.
fn add_metrics(groups: &mut Vec<ArgGroup>, grammar: Option<&OptionGrammar>) -> Option<String> {
    if origins::llama_sets(&flatten(groups), &[METRICS], grammar) {
        return None;
    }
    if grammar
        .and_then(|grammar| grammar.lookup(METRICS))
        .is_none()
    {
        return Some("warning: Usage figures is on in Settings, but ion did not find --metrics in this llama-server's --help, so it starts without them.".into());
    }
    groups.insert(
        extra_at(groups),
        ArgGroup {
            provenance: Provenance::Settings,
            words: vec![METRICS.into()],
            shown: None,
            note: Some("usage figures at /metrics, read with the API key".into()),
        },
    );
    None
}

/// Keeps web pages other than those Settings names (`named`) from reading the
/// answers of the launch in `groups`, unless its arguments, a variable or a
/// config.ini of llama.cpp already set the pages (`origins::limit`). With
/// tools or MCP servers on, which llama-server itself keeps to pages of this
/// computer, not even the named ones are allowed. Returns the warning for the
/// log when ion cannot limit them, or when it or this llama-server does not
/// take the pages named. It reads `bin`'s `--help` (`probed`) also when the launch
/// itself reads none, so the limit does not depend on Recommended flags.
fn limit_pages(
    groups: &mut Vec<ArgGroup>,
    port: u16,
    bin: &Path,
    inherited: &[(String, String)],
    config_files: &[(PathBuf, bool)],
    named: Option<&str>,
) -> Option<&'static str> {
    if origins::PAGES.in_config(config_files) {
        return None;
    }
    let grammar = probed(bin).grammar;
    let given = |options: &origins::LlamaOptions| {
        options.given(&flatten(groups), grammar.as_deref(), inherited)
    };
    if given(&origins::PAGES) {
        return None;
    }
    let left_out = origins::names_pages(named)
        && (given(&origins::TOOLS) || origins::TOOLS.in_config(config_files));
    let named = named.filter(|_| !left_out);
    let takes = grammar.map(|grammar| grammar.lookup(origins::LLAMA.name).is_some());
    // Only for several pages does the build matter, so only then is it read.
    let several = || origins::several_warning(blocking(|| super::devices::engine_build(bin)).ok());
    origins::limit(groups, &origins::LLAMA, takes, port, named, several)
        .or(left_out.then_some(origins::TOOLS_WARNING))
}

/// The words of `server_groups`.
#[cfg(test)]
fn server_args(config: &ServerConfig, settings: &Settings, bin: &Path) -> IonResult<Vec<String>> {
    server_groups(config, settings, bin, false).map(|(groups, _)| flatten(&groups))
}

/// The words of `launch_groups`, with `extra` in place of both Extra-argument lists.
#[cfg(test)]
fn launch_args(
    config: &ServerConfig,
    settings: &Settings,
    added: &HelpFlags,
    extra: Vec<String>,
) -> Vec<String> {
    flatten(&launch_groups(config, settings, added, extra, Vec::new()))
}

/// `launch_groups` with no added flags and no Extra arguments, for tests
/// outside this module.
#[cfg(test)]
pub(crate) fn plain_launch_groups(config: &ServerConfig, settings: &Settings) -> Vec<ArgGroup> {
    launch_groups(
        config,
        settings,
        &HelpFlags::default(),
        Vec::new(),
        Vec::new(),
    )
}

/// Arguments after the program, grouped by source. llama.cpp lets a later
/// flag override an earlier one, so they go from general to specific: ion's
/// own (model, host, port), then context, GPU layers and threads (each from
/// this launch, else from Settings), the flags the Recommended flags toggle
/// adds (`added`: --log-prefix, then the recommended ones), then the Extra
/// arguments in Settings and those of this launch.
fn launch_groups(
    config: &ServerConfig,
    settings: &Settings,
    added: &HelpFlags,
    settings_extra: Vec<String>,
    launch_extra: Vec<String>,
) -> Vec<ArgGroup> {
    launch_groups_for(
        config,
        settings,
        added,
        settings_extra,
        launch_extra,
        cfg!(windows),
    )
}

fn launch_groups_for(
    config: &ServerConfig,
    settings: &Settings,
    added: &HelpFlags,
    settings_extra: Vec<String>,
    launch_extra: Vec<String>,
    windows: bool,
) -> Vec<ArgGroup> {
    let group = |provenance, words: Vec<String>| ArgGroup {
        provenance,
        words,
        shown: None,
        note: None,
    };
    let option = |flag: &str, (provenance, value): (Provenance, String)| {
        group(provenance, vec![flag.to_string(), value])
    };
    let mut groups = vec![group(
        Provenance::Ion,
        vec![
            "--model".into(),
            config.model_path.clone(),
            "--host".into(),
            config.host.clone(),
            "--port".into(),
            config.port.to_string(),
        ],
    )];
    if let Some(ctx) = sourced(
        config.ctx_size,
        settings.ctx_size,
        settings.holds_ion_default("ctx_size"),
    ) {
        groups.push(option("--ctx-size", ctx));
    }
    match sourced(
        config.n_gpu_layers,
        settings.n_gpu_layers,
        settings.holds_ion_default("n_gpu_layers"),
    ) {
        Some(ngl) => groups.push(option("--n-gpu-layers", ngl)),
        // Older builds (or a disabled/failed help probe) cannot fit layers
        // automatically. Preserve full offload as the Windows fallback.
        None if windows && !added.fit => groups.push(ArgGroup {
            note: Some(
                "Windows default: this llama-server lists no --fit, or Recommended flags is off"
                    .into(),
            ),
            ..option("--n-gpu-layers", (Provenance::Ion, "999".into()))
        }),
        None => {}
    }
    if let Some(threads) = sourced(
        config.threads,
        settings.threads,
        settings.holds_ion_default("threads"),
    ) {
        groups.push(option("--threads", threads));
    }
    let mut recommended = Vec::new();
    if added.log_prefix {
        recommended.push("--log-prefix".to_string());
    }
    recommended.extend_from_slice(&added.recommended);
    for (provenance, words) in [
        (Provenance::Recommended, recommended),
        (Provenance::ExtraArgsSettings, settings_extra),
        (Provenance::ExtraArgsLaunch, launch_extra),
    ] {
        if !words.is_empty() {
            groups.push(group(provenance, words));
        }
    }
    groups
}

/// The value this launch sets, else the default Settings supply, with where
/// it came from: a Settings value that still holds ion's shipped default
/// (`held`) is an ion default. Only the provenance differs; the words are
/// the same.
fn sourced<T: ToString>(
    launch: Option<T>,
    settings: Option<T>,
    held: bool,
) -> Option<(Provenance, String)> {
    match (launch, settings) {
        (Some(value), _) => Some((Provenance::Launch, value.to_string())),
        (None, Some(value)) if held => Some((Provenance::IonDefault, value.to_string())),
        (None, Some(value)) => Some((Provenance::Settings, value.to_string())),
        (None, None) => None,
    }
}

/// Server-log lines about the binary Start runs: its path, where it came
/// from and any builds passed over, plus a warning when there were some, so
/// a fallback to an older llama-server on PATH is not silent.
fn launch_notes(binary: &ServerBinary) -> Vec<String> {
    let mut notes = vec![format!("llama-server: {binary}")];
    if let ServerSource::Engines { build } = binary.source {
        if build != PINNED_BUILD {
            // Only Doctor on Windows compares the build with the pinned one.
            let verify = if cfg!(windows) {
                " Run Doctor to verify this build."
            } else {
                ""
            };
            notes.push(format!("warning: the pinned b{PINNED_BUILD} engine is unavailable; using the installed b{build} folder.{verify}"));
        }
    }
    if !binary.unusable.is_empty() {
        notes.push(
            "warning: ion could not use what is noted above about its engines folder.".into(),
        );
    }
    if !binary.skipped.is_empty() {
        notes.push(
            "warning: ion passed over the llama-server builds noted above; to use one \
             anyway, set its path in Settings."
                .into(),
        );
    }
    notes
}

/// Refuse a split GGUF unless all its shards sit next to it; llama.cpp would
/// fail part-way through loading it.
fn check_split_complete(model: &Path) -> IonResult<()> {
    let Some(shard) = model
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(split_shard)
    else {
        return Ok(());
    };
    let dir = model
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let set = model_id(&dir.join(model.file_name().unwrap_or_default()));
    let mut present = BTreeSet::new();
    for entry in fs::read_dir(dir).map_err(|error| IonError::io(dir, error))? {
        let entry = entry.map_err(|error| IonError::io(dir, error))?;
        let name = entry.file_name();
        let Some(other) = name.to_str().and_then(split_shard) else {
            continue;
        };
        let path = dir.join(&name);
        if model_id(&path) != set {
            continue;
        }
        match fs::metadata(&path) {
            Ok(metadata) if metadata.is_file() => {
                present.insert(other.index);
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(IonError::io(&path, error)),
        }
    }
    let missing: Vec<u32> = (1..=shard.total).filter(|i| !present.contains(i)).collect();
    if missing.is_empty() {
        return Ok(());
    }
    Err(IonError::validation(format!(
        "{} is incomplete ({}). Finish its download, or delete it under Your models on Home.",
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
    let noun = if missing.len() == 1 {
        "shard"
    } else {
        "shards"
    };
    format!("missing {noun} {shown} of {total}")
}

// ========================================================================
// Recommended flags
// ========================================================================

/// How long `llama-server --help` may take; it loads the GPU backends first.
const HELP_TIMEOUT: Duration = Duration::from_secs(15);

/// The flags ion reads from a llama-server's `--help`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct HelpFlags {
    /// The recommended flags, in the form this build accepts them.
    recommended: Vec<String>,
    /// It has --log-prefix (b4000 and later). Builds before 2026-05-14
    /// (67b2b7f2), such as Fedora's b5904/b6153, print the I/W/E/D level
    /// letter the log pane reads only with it; later ones print it anyway.
    log_prefix: bool,
    /// Whether this binary advertises automatic GPU layer fitting.
    #[cfg_attr(not(windows), allow(dead_code))]
    fit: bool,
}

/// What a llama-server's `--help` gives ion: the flags the Recommended
/// flags toggle adds and the binary's option grammar.
#[derive(Clone, Default)]
struct Probe {
    catalog: super::advanced::Catalog,
    flags: HelpFlags,
    grammar: Option<Arc<OptionGrammar>>,
    help_failure: Option<HelpFailure>,
}

impl Probe {
    fn options_error(&self) -> IonError {
        let (message, retryable) = match self.help_failure {
            Some(HelpFailure::TimedOut) => (
                "Reading llama-server's supported options timed out. Retry discovery, or run Doctor if it persists.",
                true,
            ),
            Some(HelpFailure::Interrupted) => (
                "Reading llama-server's supported options was interrupted. Retry discovery, or run Doctor if it persists.",
                true,
            ),
            Some(HelpFailure::CannotRun) => (
                "Could not run llama-server to read its supported options. Run Doctor to check the selected engine and its runtime.",
                false,
            ),
            Some(HelpFailure::FailedExit) => (
                "llama-server exited with an error while reporting its supported options. Run Doctor to check the engine and its runtime.",
                false,
            ),
            None => (
                "Could not read this llama-server's supported options. Run Doctor or select a compatible engine build.",
                false,
            ),
        };
        IonError::upstream(message.into(), retryable)
    }
}

/// What a launch of `bin` reads from its `--help` (`probed`). It runs only
/// when the Recommended flags or the Usage figures toggle is on, the server
/// listens beyond loopback (its key check needs the binary's option list) or
/// the caller wants the grammar; otherwise nothing runs and the launch gets neither.
/// The flags are kept only with Recommended flags on: off, ion adds none of them,
/// --log-prefix included.
pub(crate) fn advanced_catalog(bin: &Path) -> IonResult<super::advanced::Catalog> {
    let probe = probed(bin);
    if probe.grammar.is_none() {
        return Err(probe.options_error());
    }
    Ok(probe.catalog)
}

/// `bin`'s option list, read from its `--help` as for a launch (`probed`),
/// whatever the switches in Settings say. It can run the engine, so call it
/// on a blocking thread.
pub(crate) fn option_list(bin: &Path) -> Option<Arc<OptionGrammar>> {
    probed(bin).grammar
}

fn probe_for(settings: &Settings, config: &ServerConfig, bin: &Path, want_grammar: bool) -> Probe {
    if !(settings.launch_reads_help(&config.host) || want_grammar) {
        return Probe::default();
    }
    let mut probe = probed(bin);
    if !settings.recommended_flags {
        probe.flags = HelpFlags::default();
    }
    probe
}

/// `--help` results per binary, with the mtime and size they were read at
/// and, for a failed or unreadable `--help`, when it failed.
type FlagCache = HashMap<PathBuf, (Option<SystemTime>, u64, Probe, Option<Instant>)>;

static FLAG_CACHE: OnceLock<Mutex<FlagCache>> = OnceLock::new();

/// How long a failed, timed-out or unreadable `--help` stays cached. After
/// it, the next launch reads `--help` again, so one slow probe does not last
/// until ion restarts.
const FAILED_PROBE_LIFETIME: Duration = Duration::from_secs(30);

/// Whether a cached probe may still be used at `now`: one that read its
/// `--help` always, one whose `--help` failed at `failed_at` only for
/// `FAILED_PROBE_LIFETIME`.
fn probe_fresh(failed_at: Option<Instant>, now: Instant) -> bool {
    failed_at.is_none_or(|at| now.saturating_duration_since(at) < FAILED_PROBE_LIFETIME)
}

/// What `bin`'s `--help` offers, read once per binary and again only when
/// its mtime or size changes. A failed or unreadable probe has no grammar,
/// so the key check keeps ion's built-in option table; it is kept for 30
/// seconds (`probe_fresh`), then `--help` runs again.
fn probed(bin: &Path) -> Probe {
    let meta = fs::metadata(bin).ok();
    let mtime = meta.as_ref().and_then(|m| m.modified().ok());
    let size = meta.as_ref().map_or(0, |m| m.len());
    let cache = FLAG_CACHE.get_or_init(Default::default);
    let lock = || cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((cached_mtime, cached_size, probe, failed_at)) = lock().get(bin) {
        if *cached_mtime == mtime && *cached_size == size && probe_fresh(*failed_at, Instant::now())
        {
            return probe.clone();
        }
    }
    let help = blocking(|| help_text(bin, HELP_TIMEOUT));
    let probe = match help {
        Ok(help) => {
            let grammar = OptionGrammar::from_help(&help).map(Arc::new);
            let mut catalog = grammar
                .clone()
                .map(|g| super::advanced::Catalog::llama(&help, g))
                .unwrap_or_default();
            if grammar.as_ref().is_some_and(|grammar| {
                super::advanced::QUALIFIED_PLACEMENT_OPTIONS
                    .iter()
                    .any(|(_, flag)| grammar.lookup(flag).is_some())
            }) {
                match blocking(|| super::devices::qualified_tensor_split(bin)) {
                    Ok(qualified) => catalog.qualify_tensor_split(&help, qualified),
                    Err(error) => catalog.placement_failure = Some(error),
                }
            }
            Probe {
                flags: help_flags(&help),
                grammar,
                catalog,
                help_failure: None,
            }
        }
        Err(failure) => Probe {
            help_failure: Some(failure),
            ..Probe::default()
        },
    };
    // Startup errors may print nonempty text. That is not a successful help
    // probe and must expire so a repaired runtime can be rediscovered.
    let failed_at =
        (probe.grammar.is_none() || probe.catalog.placement_failure.is_some()).then(Instant::now);
    lock().insert(bin.to_path_buf(), (mtime, size, probe.clone(), failed_at));
    probe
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HelpFailure {
    CannotRun,
    FailedExit,
    Interrupted,
    TimedOut,
}

/// stdout and stderr of `bin --help`, or an error if it cannot run or takes
/// longer than `timeout` (it is killed then).
fn help_text(bin: &Path, timeout: Duration) -> Result<String, HelpFailure> {
    let mut cmd = std::process::Command::new(bin);
    cmd.arg("--help");
    read_help(cmd, timeout)
}

fn read_help(mut cmd: std::process::Command, timeout: Duration) -> Result<String, HelpFailure> {
    crate::process::hide_console(&mut cmd);
    apply_platform_env(&mut cmd);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut busy_retries = 5;
    let mut child = loop {
        let spawned = cmd.spawn();
        let busy =
            matches!(&spawned, Err(e) if cfg!(unix) && e.raw_os_error() == Some(TEXT_FILE_BUSY));
        if busy && busy_retries > 0 {
            busy_retries -= 1;
            std::thread::sleep(Duration::from_millis(50));
            continue;
        }
        break spawned.map_err(|error| {
            use std::io::ErrorKind;
            if busy || matches!(error.kind(), ErrorKind::Interrupted | ErrorKind::WouldBlock) {
                HelpFailure::Interrupted
            } else {
                HelpFailure::CannotRun
            }
        })?;
    };
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || read_help_pipe(pipe.ok_or(HelpFailure::Interrupted)?))
    };
    let out = drain(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let err = drain(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );

    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => return Err(HelpFailure::FailedExit),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            outcome => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(if outcome.is_ok() {
                    HelpFailure::TimedOut
                } else {
                    HelpFailure::Interrupted
                });
            }
        }
    }
    let mut text =
        String::from_utf8_lossy(&out.join().map_err(|_| HelpFailure::Interrupted)??).into_owned();
    text.push_str(&String::from_utf8_lossy(
        &err.join().map_err(|_| HelpFailure::Interrupted)??,
    ));
    Ok(text)
}

fn read_help_pipe(mut pipe: impl Read) -> Result<Vec<u8>, HelpFailure> {
    let mut bytes = Vec::new();
    pipe.read_to_end(&mut bytes)
        .map_err(|_| HelpFailure::Interrupted)?;
    Ok(bytes)
}

/// Option definitions in llama.cpp `--help` text (as
/// `option_grammar::definition` reads them), as their names and the value
/// hint after them: the word one space after the last name
/// ("-fa,   --flash-attn [on|off|auto]   set Flash ..."). llama.cpp pads the
/// description to column 40 or wraps it onto indented lines, which are
/// skipped here.
fn help_options(help: &str) -> Vec<(Vec<&str>, Option<&str>)> {
    help.lines()
        .filter_map(definition)
        .map(|(names, rest)| {
            let hint = rest
                .strip_prefix(' ')
                .filter(|r| !r.starts_with(' '))
                .and_then(|r| r.split(' ').next())
                .filter(|h| !h.is_empty());
            (names, hint)
        })
        .collect()
}

/// The flags ion adds, in the form this llama-server's `--help` shows it
/// accepts. Recommended: mmap off as `--load-mode none` (b10105 and later)
/// or else `--no-mmap` (removed upstream on 2026-09-09, 14a9d09f75), and
/// flash attention as `--flash-attn on` or the bare `--flash-attn` of older
/// builds; a form it does not show is left out. Also whether it has
/// `--log-prefix`.
fn help_flags(help: &str) -> HelpFlags {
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
    HelpFlags {
        recommended: flags.into_iter().map(String::from).collect(),
        log_prefix: hint_of("--log-prefix").is_some(),
        fit: hint_of("--fit").is_some(),
    }
}

// ========================================================================
// Discovery and catalog
// ========================================================================

/// How deep to look below ~/models (repo dir → quant subfolder → file).
const SCAN_DEPTH: u32 = 3;

/// One shard of a split set as discovery finds it: the finished file and the
/// partial download (`.gguf.part`), each with its size.
#[derive(Default)]
struct ShardFiles {
    done: Option<(PathBuf, u64)>,
    part: Option<(PathBuf, u64)>,
}

/// Split GGUF shards found by discovery: set → shard number → its files.
type SplitSets = BTreeMap<ModelId, BTreeMap<u32, ShardFiles>>;

/// A .gguf file or a partial download of one (`<name>.gguf.part`).
fn is_gguf(path: &Path) -> bool {
    path.is_file()
        && path
            .file_name()
            .and_then(|n| n.to_str())
            .map(|name| Path::new(model_file_name(name).0))
            .and_then(|model| model.extension()?.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("gguf"))
}

/// .gguf files and partial downloads of them up to `depth` folders down.
fn collect_gguf(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            // A delete's staging folder holds files on their way out.
            if depth > 0 && !entry.file_name().to_str().is_some_and(is_delete_staging) {
                collect_gguf(&path, depth - 1, out);
            }
        } else if is_gguf(&path) {
            out.push(path);
        }
    }
}

fn catalog_entry(
    repo_id: &str,
    name: &str,
    size: &str,
    desc: &str,
    context_length: u64,
    quants: &[&str],
) -> CatalogEntry {
    CatalogEntry {
        repo_id: repo_id.into(),
        display_name: name.into(),
        size_estimate: size.into(),
        description: desc.into(),
        context_length: Some(context_length),
        quants: quants.iter().map(|q| q.to_string()).collect(),
    }
}

impl InferenceEngine for LlamaCpp {
    const KIND: &'static str = "llamacpp";

    fn resolve_launch(config: &ServerConfig, options: ResolveOptions) -> IonResult<Resolved> {
        let root = &options.root;
        let settings = settings::get_settings_sync(root)?;
        let binary = resolve_llama_server(root, settings.llama_server_path.as_deref())?;
        check_split_complete(Path::new(&config.model_path))?;
        let (mut groups, grammar) =
            server_groups(config, &settings, &binary.path, options.want_grammar)?;
        let metrics_note = settings
            .metrics
            .then(|| add_metrics(&mut groups, grammar.as_deref()))
            .flatten();
        let mut inherited = inherited_env(Self::KIND, env::vars_os());
        let config_files = llama_config_files();
        let pages_warning = limit_pages(
            &mut groups,
            config.port,
            &binary.path,
            &inherited,
            &config_files,
            settings.allowed_web_pages.as_deref(),
        );
        let extra_at = extra_at(&groups);
        // ion's engine key goes last unless the arguments carry their own,
        // read with the binary's option grammar when there is one. Only a
        // start creates a missing key.
        #[cfg(any(windows, target_os = "linux"))]
        let key = if crate::net::has_key_argument_with(&flatten(&groups), grammar.as_deref()) {
            KeyPlan::None
        } else {
            KeyPlan::Inject(match options.mode {
                ResolveMode::Start => {
                    super::launch::before_deadline(options.deadline)?;
                    crate::engine_key::ensure_key(root)?
                }
                ResolveMode::Check => match crate::engine_key::inspect_key(root)? {
                    Some(path) => path,
                    None => root.local_data_dir()?.join("engine.key"),
                },
            })
        };
        #[cfg(not(any(windows, target_os = "linux")))]
        let key = KeyPlan::None;
        let mut notes = launch_notes(&binary);
        notes.extend(router_child_notes(|name| env::var_os(name)));
        notes.extend(metrics_note);
        let mut env = platform_env();
        super::model_name::own(config, &mut env, &mut inherited);
        super::picture_file::own(config, &mut env, &mut inherited);
        Ok(Resolved {
            preset: crate::commands::presets::recorded_preset(root, config),
            engine: Self::KIND,
            program: binary.path,
            program_source: Some(binary.source.label().into()),
            groups,
            extra_at,
            env,
            inherited,
            config_files,
            notes,
            pages_warning,
            key,
            hide_console: true,
            grammar,
            rule: ProposalRule::Grammar,
            settings_extensions: settings.extensions.clone(),
        })
    }

    fn discover_models(dir: &Path) -> IonResult<Vec<LocalModel>> {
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
    /// A partial download (`.gguf.part`) is never loadable: a shard that is
    /// only partial is missing, and a lone one is listed as an incomplete
    /// model of its own, so it can be resumed or deleted. A finished vision
    /// projector (`is_whole_projector`) is skipped, as it is no model; its
    /// partial download is listed as incomplete like a lone one, even beside
    /// a finished projector.
    fn discover_all(dir: &Path) -> IonResult<Vec<ModelEntry>> {
        let mut files = Vec::new();
        collect_gguf(dir, SCAN_DEPTH, &mut files);

        let mut out = Vec::new();
        let mut splits = SplitSets::new();
        // Partial downloads listed on their own: (path, size, projector).
        let mut partials = Vec::new();

        for path in files {
            let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let (model, partial) = model_file_name(file_name);
            let size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            if partial && is_partial_projector(model) {
                partials.push((path, size, true));
                continue;
            }
            if !partial && is_whole_projector(&path, model) {
                continue;
            }
            if let Some(shard) = split_shard(model) {
                let files = splits
                    .entry(model_id(&path))
                    .or_default()
                    .entry(shard.index)
                    .or_default();
                if partial {
                    files.part = Some((path, size));
                } else {
                    files.done = Some((path, size));
                }
            } else if partial {
                partials.push((path, size, false));
            } else {
                let name = path
                    .file_stem()
                    .and_then(|n| n.to_str())
                    .unwrap_or("unknown")
                    .to_string();
                let downloading = is_downloading(&with_suffix(&path, ".part"));
                out.push(ModelEntry {
                    downloading,
                    ..ModelEntry::ready(LocalModel {
                        name,
                        path: path.to_string_lossy().into_owned(),
                        size_bytes: size,
                    })
                });
            }
        }

        // A lone partial download (beside its finished file, deleting that
        // file removes it too), or a projector's, whose finished file is no
        // model entry.
        for (path, size, projector) in partials {
            let model = path.with_extension("");
            if !projector && model.is_file() {
                continue;
            }
            let downloading = is_downloading(&path);
            let state = if downloading {
                "still downloading"
            } else {
                "download cut off"
            };
            out.push(ModelEntry {
                model: LocalModel {
                    name: model
                        .file_stem()
                        .and_then(|n| n.to_str())
                        .unwrap_or("unknown")
                        .to_string(),
                    path: path.to_string_lossy().into_owned(),
                    size_bytes: size,
                },
                incomplete: Some(if projector {
                    format!("picture file, {state}")
                } else {
                    state.to_string()
                }),
                downloading,
                context_length: None,
                kv_cache_bytes_per_token: None,
                picture_files: None,
            });
        }

        for (set, shards) in splits {
            let ModelId::Split { base, total, .. } = set else {
                continue;
            };
            // A finished shard counts; a partial one only in its place.
            let size_bytes: u64 = shards
                .values()
                .filter_map(|s| s.done.as_ref().or(s.part.as_ref()))
                .map(|(_, size)| size)
                .sum();
            let missing: Vec<u32> = (1..=total)
                .filter(|i| shards.get(i).is_none_or(|s| s.done.is_none()))
                .collect();
            let downloading = shards
                .values()
                .filter_map(|s| s.part.as_ref())
                .any(|(part, _)| is_downloading(part));
            let Some((first, _)) = shards.into_values().next().and_then(|s| s.done.or(s.part))
            else {
                continue;
            };
            out.push(ModelEntry {
                model: LocalModel {
                    name: base,
                    path: first.to_string_lossy().into_owned(),
                    size_bytes,
                },
                incomplete: (!missing.is_empty()).then(|| describe_missing(&missing, total)),
                downloading,
                context_length: None,
                kv_cache_bytes_per_token: None,
                picture_files: None,
            });
        }
        Ok(out)
    }

    fn catalog() -> Vec<CatalogEntry> {
        // Published config.json max_position_embeddings, checked 2026-11-08.
        // Qwen values are default configs, excluding optional YaRN extensions.
        vec![
            catalog_entry(
                "ggml-org/gpt-oss-120b-GGUF",
                "gpt-oss 120B",
                "~63 GB",
                "Primary target for 128 GB unified memory. Strong reasoning, MoE speed.",
                // https://huggingface.co/openai/gpt-oss-120b/blob/main/config.json
                131_072,
                &["mxfp4"],
            ),
            catalog_entry(
                "bartowski/Llama-3.3-70B-Instruct-GGUF",
                "Llama 3.3 70B Instruct",
                "~43 GB (Q4_K_M)",
                "Broad instruction following, excellent general model.",
                // https://huggingface.co/mlx-community/Llama-3.3-70B-Instruct-4bit/blob/main/config.json
                131_072,
                &["Q4_K_M", "Q5_K_M", "Q6_K", "Q8_0"],
            ),
            catalog_entry(
                "unsloth/Qwen3-30B-A3B-GGUF",
                "Qwen3 30B A3B",
                "~19 GB (Q4_K_M)",
                "Fast MoE reasoning model. Good for quick iterations.",
                // https://huggingface.co/Qwen/Qwen3-30B-A3B/blob/main/config.json
                40_960,
                &["Q4_K_M", "Q6_K", "Q8_0"],
            ),
            catalog_entry(
                "ggml-org/gpt-oss-20b-GGUF",
                "gpt-oss 20B",
                "~12 GB",
                "Small sibling of gpt-oss 120B. Low latency.",
                // https://huggingface.co/openai/gpt-oss-20b/blob/main/config.json
                131_072,
                &["mxfp4"],
            ),
            catalog_entry(
                "bartowski/Qwen2.5-Coder-14B-Instruct-GGUF",
                "Qwen 2.5 Coder 14B",
                "~9 GB (Q4_K_M)",
                "Code-specialized 14B model from Qwen (Nov 2024).",
                // https://huggingface.co/Qwen/Qwen2.5-Coder-14B-Instruct/blob/main/config.json
                32_768,
                &["Q4_K_M", "Q6_K", "Q8_0"],
            ),
            catalog_entry(
                "bartowski/Meta-Llama-3.1-8B-Instruct-GGUF",
                "Llama 3.1 8B Instruct",
                "~5 GB (Q4_K_M)",
                "Fast 8B model, widely compatible. Smallest memory footprint.",
                // https://huggingface.co/mlx-community/Meta-Llama-3.1-8B-Instruct-4bit/blob/main/config.json
                131_072,
                &["Q4_K_M", "Q8_0"],
            ),
        ]
    }

    fn readiness() -> Readiness {
        Readiness::Get("/health")
    }
}

/// Gives the engine file `bin` the option list `help`, as if ion had read it.
#[cfg(test)]
pub(crate) fn as_probed(bin: &Path, help: &str) {
    let grammar = Arc::new(OptionGrammar::from_help(help).unwrap());
    let probe = Probe {
        catalog: super::advanced::Catalog::llama(help, Arc::clone(&grammar)),
        grammar: Some(grammar),
        ..Probe::default()
    };
    let meta = fs::metadata(bin).unwrap();
    let known = (meta.modified().ok(), meta.len(), probe, None);
    let cache = FLAG_CACHE.get_or_init(Default::default);
    cache.lock().unwrap().insert(bin.to_path_buf(), known);
}

/// An engine file in `dir` that offers b12110's options and cannot run.
#[cfg(test)]
pub(crate) fn plant_b12110(dir: &Path) -> PathBuf {
    let bin = dir.join("llama-server.exe");
    fs::write(&bin, b"fixture").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
    }
    as_probed(&bin, include_str!("fixtures/llama-server-help-b12110.txt"));
    bin
}

#[cfg(test)]
mod tests {
    #[cfg(any(windows, unix))]
    #[test]
    fn fr10_final_help_rejects_options_from_failed_process() {
        let _forks = crate::commands::server::FORKS.blocking_read();
        #[cfg(windows)]
        let cmd = {
            let mut cmd = std::process::Command::new(crate::process::system32("cmd.exe").unwrap());
            cmd.args(["/D", "/C", "echo --host HOST  bind address & exit /b 23"]);
            cmd
        };
        #[cfg(unix)]
        let cmd = {
            let mut cmd = std::process::Command::new("/bin/sh");
            cmd.args(["-c", "printf '%s\\n' '--host HOST  bind address'; exit 23"]);
            cmd
        };
        assert_eq!(
            read_help(cmd, Duration::from_secs(5)),
            Err(HelpFailure::FailedExit)
        );
    }

    #[test]
    fn fr10_final_help_rejects_partial_output_from_failed_pipe() {
        struct BrokenPipe;
        impl Read for BrokenPipe {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("fixture pipe failure"))
            }
        }

        let partial = &b"--host HOST  bind address\n"[..];
        assert_eq!(
            read_help_pipe(partial.chain(BrokenPipe)),
            Err(HelpFailure::Interrupted)
        );
    }
    use super::*;
    use crate::commands::models::test_dirs::{write_file, TempDir};

    #[test]
    fn engine_input_and_dependency_error_codes() {
        let dir = TempDir::new("missing-engine-error-code");
        let missing = dir.path().join(SERVER_EXE);
        let errors = [
            crate::engine::arguments::parse_extra_args("--port=8081", "Settings").unwrap_err(),
            resolve_in(Some(missing.to_str().unwrap()), &search_from(dir.path())).unwrap_err(),
        ];
        let codes =
            errors.map(|error| serde_json::to_value(error).unwrap()["error"]["code"].clone());
        assert_eq!(
            codes,
            [
                serde_json::json!("validation.failed"),
                serde_json::json!("dependency.missing"),
            ]
        );
    }

    #[test]
    fn a_failed_probe_is_kept_for_30_seconds_and_a_read_one_for_good() {
        let at = Instant::now();
        assert!(probe_fresh(Some(at), at + Duration::from_secs(29)));
        assert!(!probe_fresh(Some(at), at + Duration::from_secs(31)));
        for age in [0, 31, 86_400 * 365] {
            assert!(probe_fresh(None, at + Duration::from_secs(age)), "{age}");
        }
    }

    #[test]
    fn platform_env_only_selects_radv_on_linux() {
        let mut cmd = std::process::Command::new("unused-test-command");
        apply_platform_env(&mut cmd);
        let value = cmd
            .get_envs()
            .find_map(|(name, value)| (name == "AMD_VULKAN_ICD").then_some(value));
        if cfg!(target_os = "linux") {
            assert_eq!(value, Some(Some(OsStr::new("RADV"))));
        } else {
            assert_eq!(value, None);
        }
    }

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
--log-prefix, --no-log-prefix           Enable prefix in log messages
                                        (env: LLAMA_ARG_LOG_PREFIX)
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
--log-prefix, --no-log-prefix           Enable prefix in log messages
                                        (env: LLAMA_ARG_LOG_PREFIX)
"#;

    const B8702_HELP: &str = r#"----- common params -----

-fa,   --flash-attn [on|off|auto]       set Flash Attention use ('on', 'off', or 'auto', default: 'auto')
--mlock                                 force system to keep model in RAM rather than swapping or compressing
--mmap, --no-mmap                       whether to memory-map model. (if mmap disabled, slower load but may
                                        reduce pageouts if not using mlock) (default: enabled)
--log-prefix                            Enable prefix in log messages
                                        (env: LLAMA_LOG_PREFIX)
"#;

    const B6153_HELP: &str = r#"----- common params -----

-fa,   --flash-attn                     enable Flash Attention (default: disabled)
--mlock                                 force system to keep model in RAM rather than swapping or compressing
--no-mmap                               do not memory-map model (slower load but may reduce pageouts if not
                                        using mlock)
--log-prefix                            Enable prefix in log messages
                                        (env: LLAMA_LOG_PREFIX)
"#;

    fn recommended(help: &str) -> Vec<String> {
        help_flags(help).recommended
    }

    #[test]
    fn flags_follow_each_llama_server_version() {
        assert_eq!(
            recommended(MASTER_HELP),
            ["--load-mode", "none", "--flash-attn", "on"]
        );
        assert_eq!(
            recommended(B10874_HELP),
            ["--load-mode", "none", "--flash-attn", "on"]
        );
        assert_eq!(recommended(B8702_HELP), ["--no-mmap", "--flash-attn", "on"]);
        assert_eq!(recommended(B6153_HELP), ["--no-mmap", "--flash-attn"]);
        for help in [MASTER_HELP, B10874_HELP, B8702_HELP, B6153_HELP] {
            assert!(help_flags(help).log_prefix);
        }
    }

    #[test]
    fn fit_capability_comes_from_an_option_definition() {
        assert!(help_flags("-fit, --fit [on|off]    fit the model to device memory\n").fit);
        assert!(!help_flags("--fit-target N         reserve device memory\n").fit);
        assert!(!help_flags("--other                mentions --fit in its description\n").fit);
        assert!(!help_flags("").fit);
    }

    #[test]
    fn unset_gpu_layers_use_the_windows_fallback_only_without_fit() {
        let settings = Settings {
            n_gpu_layers: None,
            ..Settings::default()
        };
        let mut config = server_config(None);
        config.ctx_size = None;
        let value = |args: &[String], flag: &str| {
            args.windows(2)
                .find(|pair| pair[0] == flag)
                .map(|pair| pair[1].clone())
        };
        for fit in [false, true] {
            let flags = HelpFlags {
                fit,
                ..HelpFlags::default()
            };
            let args = launch_args(&config, &settings, &flags, Vec::new());
            assert_eq!(
                value(&args, "--ctx-size"),
                Some(if cfg!(windows) { "16384" } else { "32768" }.into())
            );
            let expected = (cfg!(windows) && !fit).then(|| "999".into());
            assert_eq!(value(&args, "--n-gpu-layers"), expected);

            let explicit = ServerConfig {
                n_gpu_layers: Some(0),
                ..config.clone()
            };
            let args = launch_args(&explicit, &settings, &flags, Vec::new());
            assert_eq!(value(&args, "--n-gpu-layers"), Some("0".into()));
        }
        // Turning recommendations off deliberately avoids probing the binary;
        // its unknown capabilities must take the same safe fallback path.
        let off = Settings {
            recommended_flags: false,
            ..settings
        };
        let args = server_args(
            &config,
            &off,
            Path::new("/ion-llm-test/no-such/llama-server"),
        )
        .unwrap();
        assert_eq!(
            value(&args, "--n-gpu-layers"),
            cfg!(windows).then(|| "999".into())
        );
    }

    #[test]
    fn windows_fallback_group_retains_its_source_and_respects_explicit_layers() {
        let settings = Settings {
            n_gpu_layers: None,
            ..Settings::default()
        };
        let mut config = server_config(None);
        config.n_gpu_layers = None;
        for windows in [false, true] {
            for fit in [false, true] {
                let groups = launch_groups_for(
                    &config,
                    &settings,
                    &HelpFlags {
                        fit,
                        ..HelpFlags::default()
                    },
                    vec![],
                    vec![],
                    windows,
                );
                let layers = groups.iter().find(|group| {
                    group
                        .words
                        .first()
                        .is_some_and(|word| word == "--n-gpu-layers")
                });
                assert_eq!(layers.is_some(), windows && !fit);
                if let Some(group) = layers {
                    assert_eq!(group.words, ["--n-gpu-layers", "999"]);
                    assert_eq!(group.provenance, Provenance::Ion);
                    assert!(group
                        .note
                        .as_deref()
                        .unwrap()
                        .starts_with("Windows default:"));
                }
            }
        }
        config.n_gpu_layers = Some(0);
        let groups = launch_groups_for(
            &config,
            &settings,
            &HelpFlags::default(),
            vec![],
            vec![],
            true,
        );
        let layers = groups
            .iter()
            .find(|group| {
                group
                    .words
                    .first()
                    .is_some_and(|word| word == "--n-gpu-layers")
            })
            .unwrap();
        assert_eq!(layers.words, ["--n-gpu-layers", "0"]);
        assert_eq!(layers.provenance, Provenance::Launch);
        assert!(layers.note.is_none());
    }

    #[test]
    fn unknown_or_missing_forms_give_no_flags() {
        assert_eq!(help_flags(""), HelpFlags::default());
        assert_eq!(
            help_flags("llama-server: error while loading shared libraries: libvulkan.so.1"),
            HelpFlags::default()
        );
        // Mentions inside descriptions are not definitions.
        let prose = "--mlock                                 keep the model in RAM\n\
                     \x20                                       see --load-mode none, --no-mmap \
                     or --log-prefix\n";
        assert_eq!(help_flags(prose), HelpFlags::default());
        // --no-mmproj is not --no-mmap.
        let without_load_mode = MASTER_HELP.replace("--load-mode", "--lazy-thing");
        assert_eq!(recommended(&without_load_mode), ["--flash-attn", "on"]);
        // A flash-attention value ion does not know: pass nothing rather than guess.
        let odd = "-fa,   --flash-attn MODE                set Flash Attention mode\n";
        assert!(recommended(odd).is_empty());
    }

    #[test]
    fn help_option_names_and_value_hints() {
        assert_eq!(
            help_options(MASTER_HELP),
            vec![
                (vec!["-fa", "--flash-attn"], Some("[on|off|auto]")),
                (
                    vec!["--mmproj-auto", "--no-mmproj", "--no-mmproj-auto"],
                    None
                ),
                (vec!["-lm", "--load-mode"], Some("MODE")),
                (vec!["--log-prefix", "--no-log-prefix"], None),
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
        assert_eq!(parse(r#"--alias 'say "hi"'"#), ["--alias", r#"say "hi""#]);
        assert_eq!(parse(r#"-a""b -c"#), ["-ab", "-c"]);
        assert_eq!(parse("  "), Vec::<String>::new());
        // Flags that merely start like a managed one are fine.
        assert_eq!(
            parse("--model-draft d.gguf -md d.gguf -mg 0 --models-dir x --hostname y"),
            [
                "--model-draft",
                "d.gguf",
                "-md",
                "d.gguf",
                "-mg",
                "0",
                "--models-dir",
                "x",
                "--hostname",
                "y"
            ]
        );
        if cfg!(unix) {
            assert_eq!(parse(r"--mmproj /m/a\ b.gguf"), ["--mmproj", "/m/a b.gguf"]);
            assert_eq!(parse(r#"--alias "a \"b\"""#), ["--alias", r#"a "b""#]);
        } else {
            // Windows paths keep their backslashes.
            assert_eq!(
                parse(r#"--mmproj C:\models\x.gguf --lora "C:\My Models\l.gguf""#),
                [
                    "--mmproj",
                    r"C:\models\x.gguf",
                    "--lora",
                    r"C:\My Models\l.gguf"
                ]
            );
        }
    }

    #[test]
    fn extra_args_refuse_bad_quotes_and_managed_flags() {
        let err = |s: &str| parse_extra_args(s, "Settings").unwrap_err().to_string();
        assert!(err(r#"--alias "Llama"#).contains("unclosed quote"));
        assert!(err("--alias it's").contains("unclosed quote"));
        if cfg!(unix) {
            assert!(err(r"-b 512 \").contains("trailing backslash"));
        }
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

    #[test]
    fn json_outside_single_quotes_is_refused_not_mangled() {
        // Bare compact JSON worked while extra arguments were split at
        // whitespace only; splitting now would strip its double quotes. The
        // message names no part of the JSON, which may hold a key, a URL's
        // user information or a character a message cannot show.
        let refused = "Extra arguments in Home's Options or a saved setup have JSON outside \
             single quotes, so its double quotes would be removed. Wrap it in single quotes, e.g. \
             '{\"enable_thinking\":false}'.";
        let wrong: Vec<String> = [
            r#"--chat-template-kwargs {"enable_thinking":false}"#,
            r#"--json-schema {"type": "object"}"#,
            r#"-b 512 --override-x ["a","b"]"#,
            r#"--chat-template-kwargs {"u":"https://u:p@h.invalid"}"#,
            "--x {\"a\u{1b}[31m\":1}",
            "--x {\"a\u{202e}b\":1}",
        ]
        .into_iter()
        .map(|args| {
            (
                args,
                parse_extra_args(args, "Home's Options or a saved setup")
                    .unwrap_err()
                    .to_string(),
            )
        })
        .filter(|(_, e)| e != refused)
        .map(|(args, e)| format!("{args:?} gives {e:?}"))
        .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
        let ok = |s: &str| parse_extra_args(s, "Settings").unwrap();
        assert_eq!(
            ok(r#"--chat-template-kwargs "{\"a\":1}""#)[1],
            if cfg!(unix) { r#"{"a":1}"# } else { r"{\a\:1}" }
        );
        assert_eq!(ok("--grammar {x} [y]"), ["--grammar", "{x}", "[y]"]);
        assert_eq!(
            extra_args_words(r#"{"a":1}"#).unwrap_err(),
            "have JSON outside single quotes, so its double quotes would be removed. Wrap it \
             in single quotes, e.g. '{\"enable_thinking\":false}'."
        );
    }

    type Splitter = fn(&str) -> Option<Vec<String>>;

    /// Both splitters, so each is tested on every platform.
    const SPLITTERS: [(&str, Splitter); 2] = [("posix", split_posix), ("windows", split_windows)];

    #[test]
    fn a_hash_is_an_ordinary_character() {
        for (name, split) in SPLITTERS {
            assert_eq!(
                split("--alias #1 -b 512 # not a comment").unwrap(),
                ["--alias", "#1", "-b", "512", "#", "not", "a", "comment"],
                "{name}"
            );
            assert_eq!(
                split("--alias team#2").unwrap(),
                ["--alias", "team#2"],
                "{name}"
            );
            assert_eq!(split(r##"'#x' "#y""##).unwrap(), ["#x", "#y"], "{name}");
        }
        assert_eq!(
            parse_extra_args("--alias #1 -b 512", "Settings").unwrap(),
            ["--alias", "#1", "-b", "512"]
        );
    }

    #[test]
    fn windows_style_words_keep_backslashes() {
        assert_eq!(
            split_windows(
                r#"--mmproj C:\models\x.gguf --lora "C:\My Models\l.gguf" --alias 'a\b'"#
            )
            .unwrap(),
            [
                "--mmproj",
                r"C:\models\x.gguf",
                "--lora",
                r"C:\My Models\l.gguf",
                "--alias",
                r"a\b"
            ]
        );
        assert_eq!(
            split_windows(r"\\nas\share\m.gguf").unwrap(),
            [r"\\nas\share\m.gguf"]
        );
        assert_eq!(split_windows(r"C:\models\").unwrap(), [r"C:\models\"]);
        assert_eq!(split_windows(r#"--alias "Llama"#), None);
        // POSIX rules would eat them.
        assert_eq!(
            split_posix(r"C:\models\x.gguf").unwrap(),
            ["C:modelsx.gguf"]
        );
    }

    #[test]
    fn posix_words_follow_the_shell_rules() {
        assert_eq!(
            split_posix(r"--mmproj /m/a\ b.gguf").unwrap(),
            ["--mmproj", "/m/a b.gguf"]
        );
        assert_eq!(
            split_posix(r#""a \"b\" \$c \\ \x""#).unwrap(),
            [r#"a "b" $c \ \x"#]
        );
        assert_eq!(split_posix(r#"'a \"b\" \x'"#).unwrap(), [r#"a \"b\" \x"#]);
        assert_eq!(split_posix(r#"a''b """#).unwrap(), ["ab", ""]);
        assert_eq!(split_posix(r"-b 512 \"), None);
        assert_eq!(split_posix("'open"), None);
        assert_eq!(split_posix("\"open"), None);
        assert_eq!(split_posix(" \t "), Some(Vec::new()));
    }

    #[test]
    fn values_that_split_otherwise_now_are_told_apart() {
        let words = |w: &[&str]| w.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // Plain words, '#' included, split as they always did.
        assert_eq!(resplit("-b 512 --alias #1"), None);
        assert_eq!(resplit(""), None);
        assert_eq!(
            resplit(r#"--alias "Llama 3 70B""#),
            Some((
                words(&["--alias", "Llama 3 70B"]),
                words(&["--alias", "\"Llama", "3", "70B\""])
            ))
        );
        // An unclosed quote is a problem of its own, not another split.
        assert_eq!(resplit("--alias 'x"), None);
        // Backslashes change the words only under POSIX rules.
        let lora = r"--lora C:\m\l.gguf";
        if cfg!(unix) {
            assert_eq!(
                resplit(lora),
                Some((
                    words(&["--lora", "C:ml.gguf"]),
                    words(&["--lora", r"C:\m\l.gguf"])
                ))
            );
        } else {
            assert_eq!(resplit(lora), None);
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

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn a_start_resolve_creates_the_engine_key_under_a_fixed_root() {
        let (dir, root) = crate::paths::root_tests::temp_root("root-start-key");
        let state = crate::AppState::with_data_root(crate::Extensions::none(), root);
        let files = TempDir::new("root-start-key-files");
        let bin = files.path().join(SERVER_EXE);
        fs::write(&bin, b"fixture").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let model = files.path().join("model.gguf");
        fs::write(&model, b"fixture").unwrap();
        let config_dir = state.data_root.config_dir().unwrap();
        fs::create_dir_all(&config_dir).unwrap();
        fs::write(
            config_dir.join("settings.json"),
            serde_json::to_vec(
                &serde_json::json!({ "llama_server_path": bin, "recommended_flags": false }),
            )
            .unwrap(),
        )
        .unwrap();
        let mut config = server_config(None);
        config.model_path = model.to_string_lossy().into_owned();
        let options = ResolveOptions {
            mode: ResolveMode::Start,
            want_grammar: false,
            root: state.data_root.clone(),
            deadline: None,
        };
        let resolved = LlamaCpp::resolve_launch(&config, options).unwrap();
        let key = state.data_root.local_data_dir().unwrap().join("engine.key");
        assert_eq!(resolved.key, KeyPlan::Inject(key.clone()));
        assert!(key.is_file());
        assert_eq!(
            crate::paths::root_tests::files(dir.path()),
            ["config/settings.json", "local/engine.key"]
        );
    }

    /// `probed` answers for `bin` as if its `--help` had printed `help`, or,
    /// with None, had failed.
    fn plant_probe(bin: &Path, help: Option<&str>) {
        let meta = fs::metadata(bin).unwrap();
        let probe = Probe {
            grammar: help.and_then(OptionGrammar::from_help).map(Arc::new),
            ..Probe::default()
        };
        let failed_at = probe.grammar.is_none().then(Instant::now);
        FLAG_CACHE
            .get_or_init(Default::default)
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(
                bin.to_path_buf(),
                (meta.modified().ok(), meta.len(), probe, failed_at),
            );
    }

    #[test]
    fn every_resolved_launch_limits_the_web_pages_unless_the_user_or_the_engine_decides() {
        use crate::engine::launch::assemble;
        let (_dir, root) = crate::paths::root_tests::temp_root("root-web-pages");
        let files = TempDir::new("web-pages");
        let bin = files.path().join(SERVER_EXE);
        fs::write(&bin, b"fixture").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let model = files.path().join("model.gguf");
        fs::write(&model, b"fixture").unwrap();
        let config_dir = root.config_dir().unwrap();
        fs::create_dir_all(&config_dir).unwrap();
        // What the last launch record says about the option.
        let note = std::cell::RefCell::new(String::new());
        // The command's words for the option, and the server-log notes on it.
        let resolve_with = |named: Option<&str>,
                            recommended: bool,
                            settings_extra: Option<&str>,
                            extra: Option<&str>| {
            fs::write(
                config_dir.join("settings.json"),
                serde_json::json!({
                    "llama_server_path": bin, "recommended_flags": recommended,
                    "extra_args": settings_extra, "allowed_web_pages": named,
                })
                .to_string(),
            )
            .unwrap();
            let mut config = server_config(extra);
            config.model_path = model.to_string_lossy().into_owned();
            config.port = 9001;
            let options = ResolveOptions {
                mode: ResolveMode::Check,
                want_grammar: false,
                root: root.clone(),
                deadline: None,
            };
            let resolved = LlamaCpp::resolve_launch(&config, options).unwrap();
            assert!(
                resolved.groups.get(resolved.extra_at).is_none_or(|group| {
                    matches!(
                        group.provenance,
                        Provenance::ExtraArgsSettings | Provenance::ExtraArgsLaunch
                    )
                }),
                "proposals still go right before the Extra arguments"
            );
            let launch = assemble(&resolved);
            let command: Vec<String> = launch
                .command
                .as_std()
                .get_args()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect();
            // The record shows what the command passes.
            assert_eq!(launch.record.argv()[1..], command);
            let limit = |group: &&crate::launch_policy::RecordedArgs| {
                group.words.first().is_some_and(|w| w == "--cors-origins")
            };
            let said = launch.record.args.iter().find(limit);
            note.replace(said.and_then(|g| g.note.clone()).unwrap_or_default());
            let set: Vec<String> = command
                .windows(2)
                .filter(|pair| pair[0] == "--cors-origins")
                .map(|pair| pair[1].clone())
                .collect();
            (set, resolved.pages_warning)
        };
        let resolve = |recommended, settings_extra, extra| {
            resolve_with(None, recommended, settings_extra, extra)
        };
        let own = vec!["http://127.0.0.1:9001".to_string()];
        plant_probe(
            &bin,
            Some(include_str!("fixtures/llama-server-help-master.txt")),
        );
        for recommended in [true, false] {
            assert_eq!(resolve(recommended, None, None), (own.clone(), None));
        }
        assert_eq!(
            resolve(true, Some("--alias a"), Some("--tools all")),
            (own, None)
        );
        let theirs = (vec!["http://localhost:3000".to_string()], None);
        let option = "--cors-origins http://localhost:3000";
        assert_eq!(resolve(true, Some(option), None), theirs);
        assert_eq!(resolve(true, None, Some(option)), theirs);
        // A page Settings names is allowed, unless Extra arguments say otherwise.
        let page = Some("https://Chat.example");
        assert_eq!(
            resolve_with(page, true, None, None),
            (vec!["https://chat.example".to_string()], None)
        );
        assert_eq!(resolve_with(page, true, None, Some(option)), theirs);
        // llama-server keeps its tools to pages of this computer, and ion does
        // not widen that by what Settings names.
        for pages in [page, Some("http://a http://b")] {
            let (set, warning) = resolve_with(pages, true, None, Some("--tools all"));
            assert_eq!(set, ["http://127.0.0.1:9001"]);
            assert_eq!(warning, Some(origins::TOOLS_WARNING));
            assert_eq!(*note.borrow(), "other web pages cannot read the answers");
        }
        let both = Some("--tools all --cors-origins http://localhost:3000");
        assert_eq!(resolve_with(page, true, None, both), theirs);
        // The fixture tells no build, so several pages come with a warning,
        // and the record does not say that they can read the answers.
        let (pages, warning) = resolve_with(Some("http://a http://b"), true, None, None);
        assert_eq!(pages, ["http://a,http://b"]);
        assert!(warning.is_some_and(|text| text.contains("b12963")));
        assert!(note.borrow().contains("before b12963 lets none"));
        resolve_with(page, true, None, None);
        assert_eq!(*note.borrow(), "only these web pages can read the answers");
        // An engine without the option, or whose --help fails, still starts.
        let old = "-m,    --model FNAME                    model path\n--host HOST                             ip\n--port PORT                             port\n";
        plant_probe(&bin, Some(old));
        let (set, note) = resolve(true, None, None);
        assert!(set.is_empty() && note.is_some_and(|note| note.contains("has no --cors-origins")));
        plant_probe(&bin, None);
        let (set, note) = resolve(true, None, None);
        assert!(set.is_empty() && note.is_some_and(|note| note.contains("could not read")));
    }

    #[test]
    fn usage_figures_are_passed_only_when_on_known_to_the_engine_and_not_already_given() {
        let (_dir, root) = crate::paths::root_tests::temp_root("root-metrics");
        let files = TempDir::new("metrics");
        let bin = files.path().join(SERVER_EXE);
        fs::write(&bin, b"fixture").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let model = files.path().join("model.gguf");
        fs::write(&model, b"fixture").unwrap();
        let config_dir = root.config_dir().unwrap();
        fs::create_dir_all(&config_dir).unwrap();
        // Which sources pass --metrics, and whether the server log says that ion could not.
        let resolve = |settings: serde_json::Value, extra: Option<&str>| {
            let mut file = settings;
            file["llama_server_path"] = serde_json::json!(bin);
            fs::write(config_dir.join("settings.json"), file.to_string()).unwrap();
            let mut config = server_config(extra);
            config.model_path = model.to_string_lossy().into_owned();
            let options = ResolveOptions {
                mode: ResolveMode::Check,
                want_grammar: false,
                root: root.clone(),
                deadline: None,
            };
            let resolved = LlamaCpp::resolve_launch(&config, options).unwrap();
            assert!(
                resolved.groups[resolved.extra_at..].iter().all(|group| {
                    matches!(
                        group.provenance,
                        Provenance::ExtraArgsSettings | Provenance::ExtraArgsLaunch
                    )
                }),
                "only Extra arguments follow"
            );
            let passed: Vec<Provenance> = resolved
                .groups
                .iter()
                .flat_map(|group| group.words.iter().map(|word| (group.provenance, word)))
                .filter(|(_, word)| *word == "--metrics")
                .map(|(provenance, _)| provenance)
                .collect();
            let said = resolved
                .notes
                .iter()
                .any(|note| note.contains("did not find --metrics"));
            (passed, said)
        };
        let on = |recommended: bool| serde_json::json!({ "metrics": true, "recommended_flags": recommended });
        plant_probe(
            &bin,
            Some(include_str!("fixtures/llama-server-help-master.txt")),
        );
        // Off by default, also in a file from before the switch.
        assert_eq!(resolve(serde_json::json!({}), None), (vec![], false));
        // It does not depend on Recommended flags.
        for recommended in [true, false] {
            assert_eq!(
                resolve(on(recommended), Some("--alias a")),
                (vec![Provenance::Settings], false)
            );
        }
        // The user's own is not doubled; a value that spells it is not one.
        assert_eq!(
            resolve(on(true), Some("--metrics")),
            (vec![Provenance::ExtraArgsLaunch], false)
        );
        let mut both = on(true);
        both["extra_args"] = serde_json::json!("--metrics");
        assert_eq!(
            resolve(both, None),
            (vec![Provenance::ExtraArgsSettings], false)
        );
        assert_eq!(
            resolve(on(false), Some("--alias --metrics")),
            (
                vec![Provenance::Settings, Provenance::ExtraArgsLaunch],
                false
            )
        );
        // An engine without the option, or whose --help fails, still starts.
        let old = "-m,    --model FNAME                    model path\n--host HOST                             ip\n--port PORT                             port\n";
        for help in [Some(old), None] {
            plant_probe(&bin, help);
            assert_eq!(resolve(on(false), None), (vec![], true));
            assert_eq!(resolve(serde_json::json!({}), None), (vec![], false));
        }
    }

    #[test]
    fn a_config_ini_or_a_variable_that_sets_the_web_pages_wins() {
        let files = TempDir::new("web-pages-elsewhere");
        let bin = files.path().join(SERVER_EXE);
        fs::write(&bin, b"fixture").unwrap();
        plant_probe(
            &bin,
            Some(include_str!("fixtures/llama-server-help-master.txt")),
        );
        let ini = files.path().join("config.ini");
        // With a page named, the value passed and the warning.
        let named = |inherited: &[(String, String)], present: bool| {
            let mut groups = Vec::new();
            let files = [(ini.clone(), present)];
            let page = Some("http://localhost:3000");
            let warning = limit_pages(&mut groups, 8080, &bin, inherited, &files, page);
            (groups[0].words[1].clone(), warning)
        };
        let added = |inherited: &[(String, String)], present: bool| {
            let mut groups = plain_launch_groups(&server_config(None), &Settings::default());
            let before = groups.len();
            let files = [(ini.clone(), present)];
            assert_eq!(
                limit_pages(&mut groups, 8080, &bin, inherited, &files, None),
                None
            );
            groups.len() - before
        };
        fs::write(&ini, "ctx-size = 4096\n").unwrap();
        assert_eq!(added(&[], true), 1);
        fs::write(&ini, "cors-origins = *\n").unwrap();
        assert_eq!(added(&[], true), 0);
        assert_eq!(added(&[], false), 1);
        let variable = ("LLAMA_ARG_CORS_ORIGINS".to_string(), "*".to_string());
        assert_eq!(added(&[variable], false), 0);
        // Tools switched on there keep the pages in Settings out as well.
        fs::write(&ini, "tools = all\n").unwrap();
        let page = ("http://localhost:3000".to_string(), None);
        let own = "http://127.0.0.1:8080".to_string();
        let kept_out = (own, Some(origins::TOOLS_WARNING));
        assert_eq!(named(&[], false), page);
        assert_eq!(named(&[], true), kept_out);
        let variable = ("LLAMA_ARG_TOOLS".to_string(), "all".to_string());
        assert_eq!(named(&[variable], false), kept_out);
    }

    /// In a process of its own, whose environment names the model.
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn a_model_name_reaches_the_launch_and_takes_the_variables_name_out_of_it() {
        const HELP: &str = include_str!("fixtures/llama-server-help-master.txt");
        const MARKER: &str = "ION_TEST_MODEL_NAME_ROOT";
        const TEST: &str = "engine::llamacpp::tests::a_model_name_reaches_the_launch_and_takes_the_variables_name_out_of_it";
        let Some(dir) = env::var_os(MARKER).map(PathBuf::from) else {
            let _forks = crate::commands::server::FORKS.blocking_read();
            let dir = TempDir::new("model-name-launch");
            let status = std::process::Command::new(env::current_exe().unwrap())
                .args(["--exact", TEST])
                .env(MARKER, dir.path())
                .env("LLAMA_ARG_ALIAS", "other")
                .env("LLAMA_ARG_MMPROJ_URL", "https://h.invalid/x")
                .status()
                .unwrap();
            assert!(status.success());
            return;
        };
        let bin = dir.join(SERVER_EXE);
        for file in [&bin, &dir.join("model.gguf")] {
            fs::write(file, b"fixture").unwrap();
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let root = crate::paths::root_tests::fixed(&dir);
        let config_dir = root.config_dir().unwrap();
        fs::create_dir_all(&config_dir).unwrap();
        let settings = serde_json::json!({ "llama_server_path": bin, "recommended_flags": false });
        fs::write(config_dir.join("settings.json"), settings.to_string()).unwrap();
        as_probed(&bin, HELP);

        let launch = |advanced: serde_json::Value| {
            let mut config = server_config(None);
            config.model_path = dir.join("model.gguf").to_string_lossy().into_owned();
            config.advanced = serde_json::from_value(advanced).unwrap();
            let options = ResolveOptions {
                mode: ResolveMode::Check,
                want_grammar: true,
                root: root.clone(),
                deadline: None,
            };
            super::super::launch::assemble(&LlamaCpp::resolve_launch(&config, options).unwrap())
        };
        let name = |launch: &super::super::launch::PreparedLaunch| {
            let command = launch.command.as_std();
            let args: Vec<_> = command.get_args().collect();
            let given = args.iter().position(|arg| *arg == "--alias");
            let removed = command
                .get_envs()
                .any(|(name, value)| name == "LLAMA_ARG_ALIAS" && value.is_none());
            (given.map(|at| args[at + 1].to_owned()), removed)
        };
        let named = launch(serde_json::json!({ "model_alias": " My model " }));
        assert_eq!(name(&named), (Some("My model".into()), true));
        let unset = launch(serde_json::Value::Null);
        assert_eq!(name(&unset), (None, false));
        // A blank name is no change at all.
        for blank in ["", "  "] {
            let blank = launch(serde_json::json!({ "model_alias": blank }));
            assert_eq!(blank.record, unset.record);
        }
        // The picture file is passed, without the inherited address beside it.
        let picture = dir.join("mmproj.gguf").to_string_lossy().into_owned();
        let address = |launch: &super::super::launch::PreparedLaunch| {
            let removed = launch
                .command
                .as_std()
                .get_envs()
                .any(|(name, value)| name == "LLAMA_ARG_MMPROJ_URL" && value.is_none());
            let args = launch.command.as_std().get_args().collect::<Vec<_>>();
            let given = args.iter().position(|arg| *arg == "--mmproj");
            (given.map(|at| args[at + 1].to_owned()), removed)
        };
        let pictured = launch(serde_json::json!({ "mmproj": picture }));
        assert_eq!(address(&pictured), (Some(picture.into()), true));
        assert_eq!(address(&unset), (None, false));
        let print = |launch: &super::super::launch::PreparedLaunch| {
            let none = Default::default();
            crate::launch_policy::stop_record::launch_fingerprint(&launch.record, &none, &none)
        };
        let other = launch(serde_json::json!({ "model_alias": "other" }));
        assert_ne!(print(&named), print(&unset));
        assert_ne!(print(&named), print(&other));
    }

    #[test]
    fn launch_args_order_ion_recommended_settings_preset() {
        let settings = Settings {
            ctx_size: Some(32768),
            n_gpu_layers: Some(999),
            threads: None,
            extra_args: Some("--parallel 2 --alias 'From Settings'".into()),
            ..Settings::default()
        };
        let config = server_config(Some("--parallel 4"));
        let extra = extra_args(&settings, &config).unwrap();
        let flags = help_flags(MASTER_HELP);
        assert_eq!(
            launch_args(&config, &settings, &flags, extra),
            [
                "--model",
                "/m/x.gguf",
                "--host",
                "127.0.0.1",
                "--port",
                "8080",
                "--ctx-size",
                "8192",
                "--n-gpu-layers",
                "999",
                "--threads",
                "8",
                "--log-prefix",
                "--load-mode",
                "none",
                "--flash-attn",
                "on",
                "--parallel",
                "2",
                "--alias",
                "From Settings",
                "--parallel",
                "4",
            ]
        );
        // A build whose --help lists none of them gets no added flags.
        let args = launch_args(&config, &settings, &HelpFlags::default(), Vec::new());
        assert_eq!(args.len(), 12);
        // With the toggle off nothing is added and the binary is not probed:
        // a probe would leave it in the cache, even one that cannot run.
        let off = Settings {
            recommended_flags: false,
            ..settings.clone()
        };
        let nowhere = Path::new("/ion-llm-test/no-such/llama-server");
        assert_eq!(
            server_args(&config, &off, nowhere).unwrap(),
            [
                "--model",
                "/m/x.gguf",
                "--host",
                "127.0.0.1",
                "--port",
                "8080",
                "--ctx-size",
                "8192",
                "--n-gpu-layers",
                "999",
                "--threads",
                "8",
                "--parallel",
                "2",
                "--alias",
                "From Settings",
                "--parallel",
                "4",
            ]
        );
        let cache = FLAG_CACHE.get_or_init(Default::default);
        assert!(!cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(nowhere));
        // A bad preset string is named as such.
        let err = extra_args(&settings, &server_config(Some("--port 1")))
            .unwrap_err()
            .to_string();
        assert!(err.contains("Home's Options or a saved setup"), "{err}");
    }

    #[test]
    fn launch_groups_name_each_source_in_launch_order() {
        type P = Provenance;
        let fitting = HelpFlags {
            fit: true,
            ..help_flags(MASTER_HELP)
        };
        // (config sets ctx, Settings sets ngl, added flags, Settings extras, launch extras) -> sources; server_config sets threads 8
        let rows = [
            (
                true,
                true,
                fitting.clone(),
                true,
                true,
                vec![
                    P::Ion,
                    P::Launch,
                    P::Settings,
                    P::Launch,
                    P::Recommended,
                    P::ExtraArgsSettings,
                    P::ExtraArgsLaunch,
                ],
            ),
            (
                false,
                true,
                fitting.clone(),
                true,
                true,
                vec![
                    P::Ion,
                    P::Settings,
                    P::Settings,
                    P::Launch,
                    P::Recommended,
                    P::ExtraArgsSettings,
                    P::ExtraArgsLaunch,
                ],
            ),
            (
                true,
                false,
                fitting.clone(),
                true,
                true,
                vec![
                    P::Ion,
                    P::Launch,
                    P::Launch,
                    P::Recommended,
                    P::ExtraArgsSettings,
                    P::ExtraArgsLaunch,
                ],
            ),
            (
                true,
                true,
                HelpFlags::default(),
                true,
                true,
                vec![
                    P::Ion,
                    P::Launch,
                    P::Settings,
                    P::Launch,
                    P::ExtraArgsSettings,
                    P::ExtraArgsLaunch,
                ],
            ),
            (
                true,
                true,
                fitting.clone(),
                false,
                false,
                vec![P::Ion, P::Launch, P::Settings, P::Launch, P::Recommended],
            ),
            (
                true,
                true,
                fitting,
                false,
                true,
                vec![
                    P::Ion,
                    P::Launch,
                    P::Settings,
                    P::Launch,
                    P::Recommended,
                    P::ExtraArgsLaunch,
                ],
            ),
        ];
        for (ctx, ngl, added, se, le, expected) in rows {
            let settings = Settings {
                ctx_size: Some(32768),
                n_gpu_layers: ngl.then_some(999),
                threads: None,
                ..Settings::default()
            };
            let mut config = server_config(Some("--parallel 4"));
            if !ctx {
                config.ctx_size = None;
            }
            let se = if se {
                vec!["--alias".to_string(), "S".into()]
            } else {
                Vec::new()
            };
            let le = if le {
                vec!["--parallel".to_string(), "4".into()]
            } else {
                Vec::new()
            };
            let groups = launch_groups(&config, &settings, &added, se.clone(), le.clone());
            assert_eq!(
                groups.iter().map(|g| g.provenance).collect::<Vec<_>>(),
                expected,
                "ctx {ctx}, ngl {ngl}"
            );
            assert_eq!(
                flatten(&groups),
                launch_args(&config, &settings, &added, [se, le].concat())
            );
        }
    }

    #[test]
    fn a_settings_value_that_holds_ion_default_is_recorded_as_one_with_the_same_words() {
        let mut config = server_config(None);
        (config.ctx_size, config.n_gpu_layers, config.threads) = (None, None, None);
        let plain = Settings {
            ctx_size: Some(32768),
            n_gpu_layers: Some(999),
            threads: Some(4),
            ..Settings::default()
        };
        let mut held = plain.clone();
        held.held_defaults = ["ctx_size", "n_gpu_layers", "threads"]
            .map(String::from)
            .into();
        let flags = HelpFlags {
            fit: true,
            ..HelpFlags::default()
        };
        let source = |config: &ServerConfig, settings: &Settings, flag: &str| {
            launch_groups(config, settings, &flags, vec![], vec![])
                .into_iter()
                .find(|group| group.words.first().is_some_and(|word| word == flag))
                .map(|group| group.provenance)
        };
        for flag in ["--ctx-size", "--n-gpu-layers", "--threads"] {
            assert_eq!(
                source(&config, &plain, flag),
                Some(Provenance::Settings),
                "{flag}"
            );
            assert_eq!(
                source(&config, &held, flag),
                Some(Provenance::IonDefault),
                "{flag}"
            );
        }
        assert_eq!(
            flatten(&launch_groups(&config, &held, &flags, vec![], vec![])),
            flatten(&launch_groups(&config, &plain, &flags, vec![], vec![])),
            "only the provenance differs"
        );
        // A value this launch sets is the launch's, whatever Settings hold.
        config.ctx_size = Some(4096);
        assert_eq!(
            source(&config, &held, "--ctx-size"),
            Some(Provenance::Launch)
        );
    }

    #[test]
    fn llama_server_children_never_inherit_router_child_variables() {
        let mut cmd = std::process::Command::new("unused-test-command");
        apply_platform_env(&mut cmd);
        for name in crate::engine::launch::ROUTER_CHILD_VARS {
            assert!(
                cmd.get_envs().any(|(k, v)| k == name && v.is_none()),
                "{name}"
            );
        }
    }

    #[test]
    fn start_logs_the_binary_and_warns_about_skipped_builds() {
        let picked = ServerBinary {
            path: PathBuf::from("/usr/bin/llama-server"),
            source: ServerSource::Path,
            skipped: vec![
                "/h/Llama-Manager/Linux-AMD/build/bin/llama-server: /h is world-writable".into(),
            ],
            unusable: Vec::new(),
        };
        let notes = launch_notes(&picked);
        assert_eq!(notes.len(), 2);
        assert_eq!(
            notes[0],
            format!(
                "llama-server: {} (found on PATH); skipped \
                 /h/Llama-Manager/Linux-AMD/build/bin/llama-server: /h is world-writable",
                picked.path.display()
            )
        );
        assert!(notes[1].starts_with("warning: "), "{}", notes[1]);
        let clean = ServerBinary {
            skipped: Vec::new(),
            unusable: Vec::new(),
            ..picked
        };
        assert_eq!(launch_notes(&clean).len(), 1);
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
        assert_eq!(
            describe_missing(&[1, 3, 4, 5, 9], 9),
            "missing shards 1, 3-5, 9 of 9"
        );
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
    fn review_round_one_split_check_reports_directory_io() {
        let dir = TempDir::new("split-check-directory-io");
        let parent = dir.path().join("not-a-directory");
        write_file(&parent, 1);
        let model = parent.join("m-00001-of-00002.gguf");
        let error = check_split_complete(&model).unwrap_err();
        let envelope = serde_json::to_value(error).unwrap();
        assert_eq!(envelope["error"]["code"], "internal");
        assert_eq!(
            envelope["error"]["details"]["path"],
            parent.to_str().unwrap()
        );
    }

    #[test]
    fn discovery_groups_split_sets_and_never_loads_partials() {
        let dir = TempDir::new("discover");
        let models = dir.path();
        write_file(&models.join("o__r/single-Q4_K_M.gguf"), 5);
        write_file(&models.join("o__r/single-Q8_0.gguf.part"), 5);
        write_file(&models.join("o__r/mmproj-model-f16.gguf"), 5);
        write_file(&models.join("o__r/mmproj-model-f32.gguf.part"), 5);
        write_file(
            &models.join("o__r/Q4_K_M/big-Q4_K_M-00001-of-00002.gguf"),
            3,
        );
        write_file(
            &models.join("o__r/Q4_K_M/big-Q4_K_M-00002-of-00002.gguf"),
            4,
        );
        write_file(&models.join("o__r/Q8_0/big-Q8_0-00001-OF-00003.GGUF"), 1);
        write_file(
            &models.join("o__r/Q8_0/big-Q8_0-00003-of-00003.gguf.part"),
            1,
        );

        let mut all = LlamaCpp::discover_all(models).unwrap();
        all.sort_by(|a, b| a.name.cmp(&b.name));
        let summary: Vec<(&str, u64, Option<&str>)> = all
            .iter()
            .map(|m| (m.name.as_str(), m.size_bytes, m.incomplete.as_deref()))
            .collect();
        // A shard that is only partly downloaded is missing, and a cut-off
        // single file is listed so it can be deleted. So is a projector's
        // cut-off download; a finished projector is no model.
        assert_eq!(
            summary,
            [
                ("big-Q4_K_M", 7, None),
                ("big-Q8_0", 2, Some("missing shards 2-3 of 3")),
                (
                    "mmproj-model-f32",
                    5,
                    Some("picture file, download cut off")
                ),
                ("single-Q4_K_M", 5, None),
                ("single-Q8_0", 5, Some("download cut off")),
            ]
        );
        assert!(all[0].path.ends_with("big-Q4_K_M-00001-of-00002.gguf"));
        assert!(all[1].path.ends_with("big-Q8_0-00001-OF-00003.GGUF"));
        assert!(all[2].path.ends_with("mmproj-model-f32.gguf.part"));
        assert!(all[4].path.ends_with("single-Q8_0.gguf.part"));
        assert!(all.iter().all(|m| !m.downloading));
        assert_eq!(LlamaCpp::discover_models(models).unwrap().len(), 2);
    }

    /// A name with `mmproj` further in: the header says whether the finished
    /// file is a projector, and a partial one goes by its name. A split set
    /// is one entry whatever it is called.
    #[test]
    fn a_projector_is_no_model_wherever_its_name_says_mmproj() {
        use crate::model_context::picture::fixtures::{model, projector};
        let dir = TempDir::new("projector-names");
        let write = |name: &str, bytes: &[u8]| fs::write(dir.path().join(name), bytes).unwrap();
        write("M-Q4_K_M.gguf", &model(8));
        write("M.mmproj-f16.gguf", &projector(8));
        write("M.mmproj-f16.gguf.part", b"GGUF");
        write("M-MMPROJ-Q8_0.GGUF", &projector(8));
        write("without-mmproj-Q4_K_M.gguf", &model(8));
        write("cut-mmproj-f16.gguf", &projector(8)[..40]);
        write("S-mmproj-00001-of-00002.gguf", &projector(8));
        write("S-mmproj-00002-of-00002.gguf.part", b"GGUF");
        write("one-mmproj-00001-of-00001.gguf", &projector(8));
        write("one-mmproj-00001-of-00001.gguf.part", b"GGUF");
        let mut all: Vec<(String, Option<String>)> = LlamaCpp::discover_all(dir.path())
            .unwrap()
            .into_iter()
            .map(|entry| (entry.model.name, entry.incomplete))
            .collect();
        all.sort();
        let row = |name: &str, why: Option<&str>| (name.to_string(), why.map(str::to_string));
        assert_eq!(
            all,
            [
                row("M-Q4_K_M", None),
                row("M.mmproj-f16", Some("picture file, download cut off")),
                row("S-mmproj", Some("missing shard 2 of 2")),
                row("cut-mmproj-f16", None),
                row(
                    "one-mmproj-00001-of-00001",
                    Some("picture file, download cut off")
                ),
                row("without-mmproj-Q4_K_M", None),
            ]
        );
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
            local_data: Some(home.join(if cfg!(windows) {
                "AppData/Local/com.ion-llm.app"
            } else {
                ".local/share/com.ion-llm.app"
            })),
            exe: None,
            cwd: None,
            path_var: None,
        }
    }

    /// `search_from(home)` run from `checkout`, whose folders hold the
    /// legacy build trees.
    #[cfg(not(windows))]
    fn search_in(home: &Path, checkout: &Path) -> SearchEnv {
        SearchEnv {
            cwd: Some(checkout.to_path_buf()),
            ..search_from(home)
        }
    }

    /// The engines folder of `search`.
    fn engines_of(search: &SearchEnv) -> PathBuf {
        search
            .local_data
            .as_ref()
            .unwrap()
            .join("engines/llama.cpp")
    }

    /// The documented folder name of the pinned build.
    const PIN_FOLDER: &str = if cfg!(windows) {
        "b12110-win-cuda-13.4-x64"
    } else {
        "b12110-ubuntu-cuda-13.4-x64"
    };

    #[test]
    fn the_engines_folder_gives_the_pin_then_the_highest_build_then_the_first_name() {
        let dir = TempDir::new("engines-choice");
        let search = search_from(dir.path());
        let engines = engines_of(&search);
        for other in [
            "b99999junk",
            ".staging-b99999",
            "latest",
            "b99999-empty/bin",
        ] {
            plant(&engines.join(other).join(SERVER_EXE));
        }
        // Each folder wins over all those before it.
        for (folder, build) in [
            ("b8702", 8702),
            ("b12128-z", 12128),
            ("b12128-c", 12128),
            ("b12128-a", 12128),
            ("b12110-b", 12110),
            ("b12110-a", 12110),
            (PIN_FOLDER, 12110),
        ] {
            let binary = engines.join(folder).join(SERVER_EXE);
            plant(&binary);
            let found = resolve_in(None, &search).unwrap();
            assert_eq!(found.path, binary);
            assert_eq!(found.source, ServerSource::Engines { build });
            assert_eq!(
                found.to_string(),
                format!("{} (ion engines folder)", binary.display())
            );
            let notes = launch_notes(&found);
            if build == 12110 {
                assert_eq!(notes.len(), 1, "{notes:?}");
            } else {
                assert!(
                    notes[1].starts_with("warning: the pinned b12110 engine is unavailable")
                        && notes[1].contains(&format!("b{build} ")),
                    "{notes:?}"
                );
            }
        }
    }

    #[test]
    fn the_search_uses_the_data_folder_in_use() {
        let dir = TempDir::new("engines-data-root");
        let local = dir.path().join("moved");
        let root = DataRoot::Fixed {
            config: dir.path().join("config"),
            local_data: local.clone(),
        };
        let binary = local
            .join("engines/llama.cpp")
            .join(PIN_FOLDER)
            .join(SERVER_EXE);
        plant(&binary);
        assert_eq!(resolve_llama_server(&root, None).unwrap().path, binary);
    }

    /// A file where the engines folder should be cannot be read as one.
    #[test]
    fn an_engines_folder_that_cannot_be_read_stops_only_windows_without_another_engine() {
        let dir = TempDir::new("engines-not-a-folder");
        let mut search = search_from(&dir.path().join("home"));
        let engines = engines_of(&search);
        write_file(&engines, 1);
        let error = resolve_in(None, &search).unwrap_err();
        let code = serde_json::to_value(&error).unwrap()["error"]["code"].clone();
        if cfg!(windows) {
            assert_ne!(code, "dependency.missing", "{error}");
        } else {
            assert_eq!(code, "dependency.missing", "{error}");
            let text = error.to_string();
            assert!(text.contains(&format!("Not usable: {}: ", engines.display())));
            assert!(!text.contains("To use one of them anyway"), "{text}");
        }

        let bin = dir.path().join("bin");
        plant(&bin.join(SERVER_EXE));
        search.path_var = Some(env::join_paths([&bin]).unwrap());
        let found = resolve_in(None, &search).unwrap();
        assert_eq!(found.source, ServerSource::Path);
        assert!(found.skipped.is_empty(), "{found}");
        assert_eq!(found.unusable.len(), 1, "{found}");
        assert!(found.unusable[0].starts_with(&format!("{}: ", engines.display())));
    }

    #[test]
    fn a_binary_below_the_archives_top_folder_is_recognised() {
        let dir = TempDir::new("too-deep");
        let build = dir.path().join("b12110-custom");
        plant(&build.join("bin").join(SERVER_EXE));
        plant(&build.join("llama-build").join(SERVER_EXE));
        assert_eq!(unpacked_too_deep(&build), None);
        assert_eq!(unpacked_too_deep(&dir.path().join("missing")), None);

        let nested = build.join("llama-b12110").join(SERVER_EXE);
        plant(&nested);
        assert_eq!(unpacked_too_deep(&build), Some(nested.clone()));
        assert_eq!(
            unpacked_too_deep(nested.parent().unwrap()),
            Some(nested.clone())
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_resolver_prefers_the_pin_then_highest_build_and_explicit_settings() {
        let dir = TempDir::new("windows-engine-order");
        let home = dir.path().join("home");
        let mut search = search_from(&home);
        let engines = search
            .local_data
            .as_ref()
            .unwrap()
            .join("engines/llama.cpp");
        let manual = home.join("llama.cpp/build/bin").join(SERVER_EXE);
        plant(&manual);
        assert_eq!(resolve_in(None, &search).unwrap().path, manual);

        let path_bin = dir.path().join("bin");
        plant(&path_bin.join(SERVER_EXE));
        search.path_var = Some(env::join_paths([&path_bin]).unwrap());
        assert_eq!(
            resolve_in(None, &search).unwrap().source,
            ServerSource::Path
        );

        let older = engines.join("b8702-win-cuda").join(SERVER_EXE);
        plant(&older);
        let newer = engines.join("b12128-win-cuda").join(SERVER_EXE);
        plant(&newer);
        plant(&engines.join("b99999junk").join(SERVER_EXE));
        plant(&engines.join(".staging-b99999").join(SERVER_EXE));
        fs::create_dir_all(engines.join("b99999-empty")).unwrap();
        let found = resolve_in(None, &search).unwrap();
        assert_eq!(found.path, newer);
        assert_eq!(found.source, ServerSource::Engines { build: 12128 });
        assert!(launch_notes(&found)
            .iter()
            .any(|line| line.contains("pinned b12110")));

        let pin = engines.join("b12110-win-cuda-13.4-x64").join(SERVER_EXE);
        plant(&pin);
        // A second pin-shaped folder must not displace the official layout.
        plant(&engines.join("b12110-custom").join(SERVER_EXE));
        let found = resolve_in(None, &search).unwrap();
        assert_eq!(found.path, pin);
        assert_eq!(
            found.source,
            ServerSource::Engines {
                build: PINNED_BUILD
            }
        );
        assert!(!launch_notes(&found)
            .iter()
            .any(|line| line.contains("warning:")));

        let custom = dir.path().join("chosen").join(SERVER_EXE);
        plant(&custom);
        let found = resolve_in(Some(custom.to_str().unwrap()), &search).unwrap();
        assert_eq!(found.source, ServerSource::Settings);
        assert_eq!(found.path, custom);
        assert!(resolve_in(
            Some(dir.path().join("missing.exe").to_str().unwrap()),
            &search
        )
        .is_err());
    }

    #[cfg(windows)]
    #[test]
    fn windows_resolver_never_searches_legacy_trees_or_ancestors() {
        let dir = TempDir::new("windows-engine-no-ancestors");
        let home = dir.path().join("home");
        let mut search = search_from(&home);
        let repo = dir.path().join("repo");
        search.exe = Some(repo.join("desktop/target/ion-llm.exe"));
        search.cwd = Some(repo.join("desktop"));
        for root in [&home.join("Llama-Manager"), &repo, dir.path()] {
            plant(&root.join("Linux-AMD/build/bin").join(SERVER_EXE));
            plant(&root.join("Linux-AMD/llama.cpp/build/bin").join(SERVER_EXE));
        }
        let err = resolve_in(None, &search).unwrap_err().to_string();
        assert!(
            err.contains("llama-b12110-bin-win-cuda-13.4-x64.zip"),
            "{err}"
        );
        assert!(
            err.contains("cudart-llama-bin-win-cuda-13.4-x64.zip"),
            "{err}"
        );
        assert!(!err.contains("llama-manager.sh"), "{err}");
    }

    #[cfg(windows)]
    #[test]
    fn windows_build_names_and_missing_local_data_are_explicit() {
        assert_eq!(build_folder("b12110-win-cuda-13.4-x64"), Some(PINNED_BUILD));
        assert_eq!(build_folder("b8702"), Some(8702));
        for bad in [
            "latest",
            "b",
            "b-1",
            "b12110junk",
            ".staging-b12110",
            "b999999999999999",
        ] {
            assert_eq!(build_folder(bad), None, "{bad}");
        }
        let dir = TempDir::new("windows-engine-no-local-data");
        let mut search = search_from(dir.path());
        search.local_data = None;
        assert!(resolve_in(None, &search)
            .unwrap_err()
            .to_string()
            .contains("LocalAppData"));
        let custom = dir.path().join(SERVER_EXE);
        plant(&custom);
        assert_eq!(
            resolve_in(Some(custom.to_str().unwrap()), &search)
                .unwrap()
                .source,
            ServerSource::Settings
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn resolver_order_settings_builds_path_home() {
        let dir = TempDir::new("resolve");
        let home = dir.path().join("home");
        let checkout = dir.path().join("checkout");
        let lm = checkout.join("Linux-AMD");
        let usr_bin = dir.path().join("usr/bin");
        let mut search = search_in(&home, &checkout);
        search.path_var = Some(env::join_paths([&usr_bin]).unwrap());

        let err = resolve_in(None, &search).unwrap_err().to_string();
        assert!(err.contains("llama-server not found"), "{err}");
        assert!(err.contains("docs/install.md"), "{err}");

        plant(&home.join("llama.cpp/build/bin").join(SERVER_EXE));
        assert_eq!(
            resolve_in(None, &search).unwrap().source,
            ServerSource::HomeBuild
        );

        // Fedora's /usr/bin/llama-server beats ~/llama.cpp ...
        plant(&usr_bin.join(SERVER_EXE));
        let found = resolve_in(None, &search).unwrap();
        assert_eq!(found.source, ServerSource::Path);
        assert_eq!(found.path, usr_bin.join(SERVER_EXE));

        // ... but a legacy build tree beats PATH, the current layout first.
        let legacy = lm.join("llama.cpp/build/bin").join(SERVER_EXE);
        plant(&legacy);
        let found = resolve_in(None, &search).unwrap();
        assert_eq!(
            (found.source, &found.path),
            (ServerSource::LlamaManager, &legacy)
        );
        let current = lm.join("build/bin").join(SERVER_EXE);
        plant(&current);
        let found = resolve_in(None, &search).unwrap();
        assert_eq!(found.path, current);
        assert_eq!(
            found.to_string(),
            format!("{} (legacy build tree)", found.path.display())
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

    #[cfg(not(windows))]
    #[test]
    fn the_engines_folder_comes_after_settings_and_before_every_other_place() {
        let dir = TempDir::new("engines-order");
        let home = dir.path().join("home");
        let checkout = dir.path().join("checkout");
        let usr_bin = dir.path().join("usr/bin");
        let mut search = search_in(&home, &checkout);
        search.path_var = Some(env::join_paths([&usr_bin]).unwrap());
        let engine = engines_of(&search).join("b8702").join(SERVER_EXE);

        for (folder, source) in [
            (home.join("llama.cpp/build/bin"), ServerSource::HomeBuild),
            (usr_bin, ServerSource::Path),
            (home.join(".local/bin"), ServerSource::LocalBin),
            (
                checkout.join("Linux-AMD/build/bin"),
                ServerSource::LlamaManager,
            ),
        ] {
            let other = folder.join(SERVER_EXE);
            plant(&other);
            let found = resolve_in(None, &search).unwrap();
            assert_eq!((found.source, found.path), (source, other));

            plant(&engine);
            let found = resolve_in(None, &search).unwrap();
            assert_eq!(found.source, ServerSource::Engines { build: 8702 });
            assert_eq!(found.path, engine);
            fs::remove_file(&engine).unwrap();
        }

        plant(&engine);
        let custom = dir.path().join("custom").join(SERVER_EXE);
        plant(&custom);
        let found = resolve_in(Some(custom.to_str().unwrap()), &search).unwrap();
        assert_eq!((found.source, found.path), (ServerSource::Settings, custom));
    }

    /// Without tar's --strip-components=1, each archive keeps its own top
    /// folder, so llama-server and its CUDA libraries are apart.
    #[cfg(not(windows))]
    #[test]
    fn an_engine_unpacked_one_folder_too_deep_is_named_and_not_used() {
        for (wrong, target, cuda) in [
            (
                "b12110-ubuntu-cuda-13.4-x64/llama-b12110",
                "b12110-ubuntu-cuda-13.4-x64",
                true,
            ),
            ("b12200-mine/llama-b12200", "b12200-mine", true),
            ("llama-b12110", "b12110-ubuntu-cuda-13.4-x64", true),
            (
                "llama-b12110-bin-ubuntu-cuda-13.4-x64/llama-b12110",
                "b12110-ubuntu-cuda-13.4-x64",
                true,
            ),
            ("llama-b12200", "b12200", true),
            // The Vulkan archive has the same top folder.
            ("llama-b12110", "b12110", false),
            (
                "llama-b12110-bin-ubuntu-vulkan-x64/llama-b12110",
                "b12110",
                false,
            ),
        ] {
            let dir = TempDir::new("engines-too-deep");
            let mut search = search_from(&dir.path().join("home"));
            let engines = engines_of(&search);
            let nested = engines.join(wrong).join(SERVER_EXE);
            plant(&nested);
            if cuda {
                write_file(&nested.with_file_name("libggml-cuda.so"), 1);
            }
            let advice = format!(
                "Unpack its files again with tar --strip-components=1 into {}",
                engines.join(target).display()
            );

            // Setting this path would be the wrong way out, so the text does
            // not offer it.
            let text = resolve_in(None, &search).unwrap_err().to_string();
            assert!(
                text.contains(&format!("Not usable: {}: ", nested.display())),
                "{text}"
            );
            assert!(text.contains(&format!("{advice}.")), "{text}");
            assert_eq!(text.contains("the CUDA libraries"), cuda, "{text}");
            assert!(!text.contains("To use one of them anyway"), "{text}");

            // Another engine is used, and the note stays.
            let bin = dir.path().join("bin");
            plant(&bin.join(SERVER_EXE));
            search.path_var = Some(env::join_paths([&bin]).unwrap());
            let found = resolve_in(None, &search).unwrap();
            assert_eq!(found.source, ServerSource::Path);
            assert_eq!(found.unusable.len(), 1, "{found}");
            assert!(found.unusable[0].ends_with(&advice), "{found}");
            let notes = launch_notes(&found);
            assert!(notes[0].contains(&advice), "{notes:?}");
            assert!(notes[1].contains("could not use"), "{notes:?}");
            assert!(
                notes.iter().all(|note| !note.contains("set its path")),
                "{notes:?}"
            );

            // So it does beside an older build in the engines folder.
            plant(&engines.join("b8702").join(SERVER_EXE));
            let found = resolve_in(None, &search).unwrap();
            assert_eq!(found.source, ServerSource::Engines { build: 8702 });
            assert_eq!(found.unusable.len(), 1, "{found}");

            // Once the files are in the right place, what is left of the
            // first try is not mentioned.
            let right = engines.join(target).join(SERVER_EXE);
            plant(&right);
            let found = resolve_in(None, &search).unwrap();
            assert_eq!(found.path, right);
            assert!(found.unusable.is_empty(), "{found}");
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn not_found_names_the_ready_made_files_and_the_folder_in_use() {
        let dir = TempDir::new("engines-not-found");
        let mut search = search_from(&dir.path().join("home"));
        for (local, folder) in [
            (
                Some(dir.path().join("moved data")),
                format!(
                    "{}/moved data/engines/llama.cpp/b12110-ubuntu-cuda-13.4-x64.",
                    dir.path().display()
                ),
            ),
            (
                None,
                "~/.local/share/com.ion-llm.app/engines/llama.cpp/b12110-ubuntu-cuda-13.4-x64."
                    .to_string(),
            ),
        ] {
            search.local_data = local;
            let text = resolve_in(None, &search).unwrap_err().to_string();
            for part in [
                "Build it as docs/install.md describes",
                " llama-b12110-bin-ubuntu-cuda-13.4-x64.tar.gz",
                " cudart-llama-b12110-bin-ubuntu-cuda-13.4-x64.tar.gz",
                "tar --strip-components=1",
                &format!("into the one folder {folder}"),
            ] {
                assert!(text.contains(part), "{part}: {text}");
            }
            assert!(!text.contains("Not usable"), "{text}");
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn resolver_searches_above_the_executable_then_the_working_directory() {
        let dir = TempDir::new("exe-roots");
        let home = dir.path().join("home");
        let repo = dir.path().join("data/ion");
        let work = dir.path().join("work");
        let mut search = search_from(&home);
        search.exe = Some(repo.join("desktop/target/release/ion-llm"));
        search.cwd = Some(work.clone());

        // ~/Llama-Manager is not a search root.
        plant(
            &home
                .join("Llama-Manager/Linux-AMD/build/bin")
                .join(SERVER_EXE),
        );
        assert!(resolve_in(None, &search).is_err());

        let in_work = work.join("Linux-AMD/build/bin").join(SERVER_EXE);
        plant(&in_work);
        assert_eq!(resolve_in(None, &search).unwrap().path, in_work);

        let built = repo.join("Linux-AMD/build/bin").join(SERVER_EXE);
        plant(&built);
        assert_eq!(resolve_in(None, &search).unwrap().path, built);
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
        use crate::commands::server::FORKS;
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
            let _forking = FORKS.blocking_read();
            let dir = TempDir::new("probe");
            let runs = dir.path().join("runs");
            let help = dir.path().join("help.txt");
            fs::write(&help, MASTER_HELP).unwrap();
            let bin = dir.path().join("bin").join(SERVER_EXE);
            let script = format!("if [ \"$1\" = \"--version\" ]; then echo 'version: 12110'; exit 0; fi\necho run >> '{}'\ncat '{}'", runs.display(), help.display());
            fake_server(&bin, &script);
            let run_count = || fs::read_to_string(&runs).unwrap().lines().count();

            assert_eq!(probed(&bin).flags, help_flags(MASTER_HELP));
            assert_eq!(
                probed(&bin).flags.recommended,
                ["--load-mode", "none", "--flash-attn", "on"]
            );
            assert_eq!(run_count(), 1);

            // A rebuilt binary (another size) is probed again.
            fs::write(&help, B6153_HELP).unwrap();
            fake_server(&bin, &format!("{script}\n# rebuilt"));
            assert_eq!(
                probed(&bin).flags.recommended,
                ["--no-mmap", "--flash-attn"]
            );
            assert_eq!(run_count(), 2);

            // A --help that fails and prints nothing gives no flags at all.
            fake_server(&bin, "exit 1");
            assert_eq!(probed(&bin).flags, HelpFlags::default());
        }

        #[test]
        fn failed_version_qualification_expires_without_binary_change() {
            let _forking = FORKS.blocking_read();
            let dir = TempDir::new("version-retry");
            let version = dir.path().join("version.txt");
            let help = dir.path().join("help.txt");
            fs::write(&help, include_str!("fixtures/llama-server-help-master.txt")).unwrap();
            let bin = dir.path().join(SERVER_EXE);
            fake_server(
                &bin,
                &format!(
                    "if [ \"$1\" = \"--version\" ]; then cat '{}'; else cat '{}'; fi",
                    version.display(),
                    help.display()
                ),
            );
            let options = crate::engine::advanced::AdvancedOptions {
                devices: Some(vec!["none".into()]),
                ..Default::default()
            };
            assert!(options.words(&probed(&bin).catalog, [&[], &[]]).is_err());
            assert!(FLAG_CACHE
                .get()
                .unwrap()
                .lock()
                .unwrap()
                .get(&bin)
                .unwrap()
                .3
                .is_some());
            fs::write(&version, "version: 12110\n").unwrap();
            assert!(
                options.words(&probed(&bin).catalog, [&[], &[]]).is_err(),
                "failure remains briefly cached"
            );
            FLAG_CACHE
                .get()
                .unwrap()
                .lock()
                .unwrap()
                .get_mut(&bin)
                .unwrap()
                .3 = Some(Instant::now() - FAILED_PROBE_LIFETIME);
            assert!(options.words(&probed(&bin).catalog, [&[], &[]]).is_ok());
            assert!(FLAG_CACHE
                .get()
                .unwrap()
                .lock()
                .unwrap()
                .get(&bin)
                .unwrap()
                .3
                .is_none());
        }

        #[test]
        fn review_round_one_version_timeout_reaches_affected_typed_launches() {
            let _forking = FORKS.blocking_read();
            let dir = TempDir::new("version-timeout");
            let help = dir.path().join("help.txt");
            fs::write(&help, include_str!("fixtures/llama-server-help-master.txt")).unwrap();
            let bin = dir.path().join(SERVER_EXE);
            fake_server(
                &bin,
                &format!(
                    "if [ \"$1\" = \"--version\" ]; then exec sleep 30; else cat '{}'; fi",
                    help.display()
                ),
            );
            let settings = Settings::default();
            let mut config = server_config(None);
            config.advanced = Some(Box::new(super::super::super::advanced::AdvancedOptions {
                devices: Some(vec!["none".into()]),
                ..Default::default()
            }));
            let error = server_groups(&config, &settings, &bin, false).unwrap_err();
            let envelope = serde_json::to_value(error).unwrap();
            assert_eq!(envelope["error"]["code"], "upstream.unavailable");
            assert_eq!(envelope["error"]["retryable"], true);
            config.advanced = None;
            assert!(server_groups(&config, &settings, &bin, false).is_ok());
        }

        #[test]
        fn nonempty_failed_help_expires_and_partial_grammar_stays_cached() {
            let _forking = FORKS.blocking_read();
            let dir = TempDir::new("failed-help-retry");
            let runs = dir.path().join("runs");
            let help = dir.path().join("help.txt");
            let bin = dir.path().join(SERVER_EXE);
            fs::write(
                &help,
                "llama-server: error while loading shared libraries: unavailable\n",
            )
            .unwrap();
            fake_server(
                &bin,
                &format!("echo run >> '{}'\ncat '{}'", runs.display(), help.display()),
            );
            let run_count = || fs::read_to_string(&runs).unwrap().lines().count();
            assert!(probed(&bin).grammar.is_none());
            assert_eq!(run_count(), 1);

            // Repair the runtime without changing the executable's identity.
            // A partial but parseable option list is a successful probe too.
            fs::write(&help, "--host HOST  bind address\n--port PORT  listen port\n--model FILE  model path\n--alias NAME  model alias\n").unwrap();
            assert!(
                probed(&bin).grammar.is_none(),
                "failed probes remain cached briefly"
            );
            assert_eq!(run_count(), 1);
            {
                let mut cache = FLAG_CACHE
                    .get()
                    .unwrap()
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                let failed_at = &mut cache.get_mut(&bin).unwrap().3;
                assert!(failed_at.is_some(), "nonempty startup errors must expire");
                *failed_at = Some(Instant::now() - FAILED_PROBE_LIFETIME);
            }
            assert!(
                probed(&bin).grammar.is_some(),
                "the repaired runtime must be rediscovered"
            );
            assert_eq!(run_count(), 2);
            assert!(FLAG_CACHE
                .get()
                .unwrap()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&bin)
                .unwrap()
                .3
                .is_none());
            assert!(probed(&bin).grammar.is_some());
            assert_eq!(run_count(), 2, "valid partial grammar stays cached");
        }

        #[test]
        fn remote_launches_probe_the_grammar_even_with_recommended_flags_off() {
            let _forking = FORKS.blocking_read();
            let dir = TempDir::new("grammar-probe");
            let bin = dir.path().join("llama-server");
            fake_server(
                &bin,
                &format!(
                    "cat '{}'",
                    concat!(
                        env!("CARGO_MANIFEST_DIR"),
                        "/src/engine/fixtures/llama-server-help-master.txt"
                    )
                ),
            );
            let off = Settings {
                recommended_flags: false,
                ..Settings::default()
            };
            let mut remote = server_config(None);
            remote.host = "0.0.0.0".into();
            let probe = probe_for(&off, &remote, &bin, false);
            assert!(probe.grammar.is_some() && probe.flags == HelpFlags::default());
            let other = dir.path().join("other-server");
            fake_server(&other, "exit 1");
            assert!(probe_for(&off, &server_config(None), &other, false)
                .grammar
                .is_none());
            assert!(
                !FLAG_CACHE
                    .get_or_init(Default::default)
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .contains_key(&other),
                "loopback and off: no probe"
            );
        }

        #[cfg(target_os = "linux")]
        #[test]
        fn check_resolution_plans_keys_without_creating_them_and_locates_extra_arguments() {
            const MARKER: &str = "ION_CHECK_RESOLUTION_TEST_ROOT";
            if let Some(root) = env::var_os(MARKER).map(PathBuf::from) {
                let data_root = crate::paths::DataRoot::Fixed {
                    config: root.join("config").join("com.ion-llm.app"),
                    local_data: root.join("data").join("com.ion-llm.app"),
                };
                let settings_path = crate::paths::settings_path(&data_root).unwrap();
                let key_path = data_root.local_data_dir().unwrap().join("engine.key");
                let mut config = server_config(None);
                config.model_path = root.join("model.gguf").to_string_lossy().into_owned();
                for (settings_extra, launch_extra, first_source) in [
                    (None, None, None),
                    (
                        Some("--alias settings"),
                        None,
                        Some(Provenance::ExtraArgsSettings),
                    ),
                    (
                        None,
                        Some("--alias launch"),
                        Some(Provenance::ExtraArgsLaunch),
                    ),
                    (
                        Some("--alias settings"),
                        Some("--parallel 2"),
                        Some(Provenance::ExtraArgsSettings),
                    ),
                ] {
                    fs::write(&settings_path, serde_json::to_vec(&serde_json::json!({
                        "llama_server_path": root.join("llama-server"), "recommended_flags": false,
                        "extra_args": settings_extra,
                    })).unwrap()).unwrap();
                    config.extra_args = launch_extra.map(String::from);
                    let resolved = LlamaCpp::resolve_launch(
                        &config,
                        ResolveOptions {
                            mode: ResolveMode::Check,
                            want_grammar: true,
                            root: data_root.clone(),
                            deadline: None,
                        },
                    )
                    .unwrap();
                    assert_eq!(
                        resolved
                            .groups
                            .get(resolved.extra_at)
                            .map(|group| group.provenance),
                        first_source
                    );
                    if first_source.is_none() {
                        assert_eq!(resolved.extra_at, resolved.groups.len());
                    }
                    assert_eq!(resolved.key, KeyPlan::Inject(key_path.clone()));
                    assert!(!key_path.exists(), "Check must not create a credential");
                }
                for (extra, own_key) in [
                    ("--alias --api-key", false),
                    ("--alias -starts-with-dash", false),
                    ("--api-key synthetic-only", true),
                ] {
                    config.extra_args = Some(extra.into());
                    let resolved = LlamaCpp::resolve_launch(
                        &config,
                        ResolveOptions {
                            mode: ResolveMode::Check,
                            want_grammar: true,
                            root: data_root.clone(),
                            deadline: None,
                        },
                    )
                    .unwrap();
                    assert_eq!(resolved.key == KeyPlan::None, own_key, "{extra}");
                    assert!(!key_path.exists());
                    let assembled = super::super::super::launch::assemble(&resolved);
                    assert!(Arc::ptr_eq(
                        assembled.grammar.as_ref().unwrap(),
                        resolved.grammar.as_ref().unwrap()
                    ));
                }
                config.extra_args = None;
                let existing = crate::engine_key::ensure_key(&data_root).unwrap();
                let before = fs::read(&existing).unwrap();
                let checked = LlamaCpp::resolve_launch(
                    &config,
                    ResolveOptions {
                        mode: ResolveMode::Check,
                        want_grammar: true,
                        root: data_root.clone(),
                        deadline: None,
                    },
                )
                .unwrap();
                assert_eq!(checked.key, KeyPlan::Inject(existing.clone()));
                assert_eq!(fs::read(existing).unwrap(), before);
                return;
            }
            // Isolate path and settings lookup in a child, so parallel tests
            // and the developer's real configuration cannot be affected.
            let _forking = FORKS.blocking_read();
            let dir = TempDir::new("check-resolution");
            let root = dir.path();
            chmod(root, 0o700);
            let config_dir = root.join("config").join("com.ion-llm.app");
            fs::create_dir_all(&config_dir).unwrap();
            fs::write(root.join("model.gguf"), b"fixture").unwrap();
            fake_server(
                &root.join("llama-server"),
                &format!(
                    "cat '{}'",
                    concat!(
                        env!("CARGO_MANIFEST_DIR"),
                        "/src/engine/fixtures/llama-server-help-master.txt"
                    )
                ),
            );
            let mut child = std::process::Command::new(env::current_exe().unwrap())
                .args(["--exact", "engine::llamacpp::tests::unix::check_resolution_plans_keys_without_creating_them_and_locates_extra_arguments", "--nocapture"])
                .env(MARKER, root).env("HOME", root).env("XDG_CONFIG_HOME", root.join("config"))
                .env("XDG_DATA_HOME", root.join("data"))
                .spawn().unwrap();
            let deadline = Instant::now() + Duration::from_secs(20);
            loop {
                if let Some(status) = child.try_wait().unwrap() {
                    assert!(status.success());
                    break;
                }
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    panic!("isolated Check resolver exceeded its deadline");
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }

        #[test]
        fn the_recommended_flags_toggle_adds_all_or_nothing() {
            let _forking = FORKS.blocking_read();
            let dir = TempDir::new("toggle");
            let runs = dir.path().join("runs");
            let help = dir.path().join("help.txt");
            fs::write(&help, MASTER_HELP).unwrap();
            let bin = dir.path().join("bin").join(SERVER_EXE);
            fake_server(
                &bin,
                &format!("echo run >> '{}'\ncat '{}'", runs.display(), help.display()),
            );
            let config = server_config(Some("--parallel 4"));
            let ion = [
                "--model",
                "/m/x.gguf",
                "--host",
                "127.0.0.1",
                "--port",
                "8080",
                "--ctx-size",
                "8192",
                "--n-gpu-layers",
                "999",
                "--threads",
                "8",
            ];

            // Off: not even --log-prefix, and --help never runs.
            let off = Settings {
                recommended_flags: false,
                ..Settings::default()
            };
            let mut want: Vec<&str> = ion.to_vec();
            want.extend(["--parallel", "4"]);
            assert_eq!(server_args(&config, &off, &bin).unwrap(), want);
            assert!(!runs.exists(), "--help ran with the toggle off");

            // On: what this build's --help lists, before the extra arguments.
            let mut want: Vec<&str> = ion.to_vec();
            want.extend(["--log-prefix", "--load-mode", "none", "--flash-attn", "on"]);
            want.extend(["--parallel", "4"]);
            assert_eq!(
                server_args(&config, &Settings::default(), &bin).unwrap(),
                want
            );
            assert_eq!(fs::read_to_string(&runs).unwrap().lines().count(), 1);
        }

        #[test]
        fn a_hanging_help_times_out() {
            let _forking = FORKS.blocking_read();
            let dir = TempDir::new("hang");
            let bin = dir.path().join(SERVER_EXE);
            fake_server(&bin, "exec sleep 30");
            let started = Instant::now();
            assert_eq!(
                help_text(&bin, Duration::from_millis(300)),
                Err(HelpFailure::TimedOut)
            );
            assert!(started.elapsed() < Duration::from_secs(10));
        }

        #[test]
        fn trust_rules_for_owner_and_mode() {
            assert_eq!(owner_mode_problem(1000, 0o40755, 1000), None);
            assert_eq!(owner_mode_problem(0, 0o40755, 1000), None);
            assert_eq!(owner_mode_problem(1000, 0o40775, 1000), None);
            assert_eq!(
                owner_mode_problem(1001, 0o40755, 1000),
                Some("is owned by another user")
            );
            assert_eq!(
                owner_mode_problem(1000, 0o41777, 1000),
                Some("is world-writable")
            );
            assert_eq!(
                owner_mode_problem(0, 0o40777, 1000),
                Some("is world-writable")
            );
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
            search.exe = Some(tmp.join(".mount_Ion/usr/bin/ion-llm"));
            search.cwd = Some(tmp.clone());

            let err = resolve_in(None, &search).unwrap_err().to_string();
            assert!(
                err.contains(&format!("{} is world-writable", tmp.display())),
                "{err}"
            );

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
            let checkout = dir.path().join("checkout");
            let bin_dir = checkout.join("Linux-AMD/build/bin");
            plant(&bin_dir.join(SERVER_EXE));
            chmod(&bin_dir, 0o777);
            let err = resolve_in(None, &search_in(&home, &checkout))
                .unwrap_err()
                .to_string();
            assert!(err.contains("is world-writable"), "{err}");
            chmod(&bin_dir, 0o755);
            assert!(resolve_in(None, &search_in(&home, &checkout)).is_ok());
        }

        #[test]
        fn non_executable_binaries_are_refused_or_skipped() {
            let dir = TempDir::new("noexec");
            let home = dir.path().join("home");
            let checkout = dir.path().join("checkout");
            let bin = checkout.join("Linux-AMD/build/bin").join(SERVER_EXE);
            plant(&bin);
            chmod(&bin, 0o644);
            let err = resolve_in(Some(bin.to_str().unwrap()), &search_from(&home))
                .unwrap_err()
                .to_string();
            assert!(err.contains("is not executable"), "{err}");
            let err = resolve_in(None, &search_in(&home, &checkout))
                .unwrap_err()
                .to_string();
            assert!(err.contains("it is not executable"), "{err}");
        }

        #[test]
        fn an_engines_build_others_can_write_to_is_named_and_passed_over() {
            let dir = TempDir::new("engines-loose");
            let mut search = search_from(&dir.path().join("home"));
            let bin = dir.path().join("bin");
            plant(&bin.join(SERVER_EXE));
            search.path_var = Some(env::join_paths([&bin]).unwrap());
            let engines = engines_of(&search);
            let pin = engines.join(PIN_FOLDER);
            let newer = engines.join("b12128");
            plant(&pin.join(SERVER_EXE));
            plant(&newer.join(SERVER_EXE));

            // The build folder or the binary: the next build is used.
            for loose in [pin.clone(), pin.join(SERVER_EXE)] {
                chmod(&loose, 0o777);
                let found = resolve_in(None, &search).unwrap();
                assert_eq!(found.source, ServerSource::Engines { build: 12128 });
                assert_eq!(
                    found.skipped,
                    [format!(
                        "{}: {} is world-writable",
                        pin.join(SERVER_EXE).display(),
                        loose.display()
                    )]
                );
                chmod(&loose, 0o755);
            }

            // A folder above all builds, up to the data folder: the next place.
            let data = search.local_data.clone().unwrap();
            for loose in [engines.clone(), data.join("engines"), data] {
                chmod(&loose, 0o777);
                let found = resolve_in(None, &search).unwrap();
                assert_eq!(found.source, ServerSource::Path, "{}", loose.display());
                assert_eq!(found.skipped.len(), 2, "{found}");
                let why = format!("{} is world-writable", loose.display());
                assert!(found.skipped.iter().all(|n| n.ends_with(&why)), "{found}");
                chmod(&loose, 0o755);
            }
            assert_eq!(
                resolve_in(None, &search).unwrap().path,
                pin.join(SERVER_EXE)
            );
        }

        #[test]
        fn an_engines_folder_without_read_permission_is_noted_and_the_search_goes_on() {
            let dir = TempDir::new("engines-unreadable");
            let home = dir.path().join("home");
            let search = search_from(&home);
            let engines = engines_of(&search);
            plant(&engines.join(PIN_FOLDER).join(SERVER_EXE));
            let local = home.join(".local/bin").join(SERVER_EXE);
            plant(&local);
            chmod(&engines, 0o000);
            let found = resolve_in(None, &search);
            chmod(&engines, 0o755);
            let found = found.unwrap();
            assert_eq!(
                (found.source, &found.path),
                (ServerSource::LocalBin, &local)
            );
            assert_eq!(found.unusable.len(), 1, "{found}");
            assert!(
                found.unusable[0].starts_with(&format!("{}: ", engines.display()))
                    && found.unusable[0].contains("Permission denied"),
                "{found}"
            );
        }

        /// A desktop launcher's PATH lacks ~/.local/bin, which a login shell
        /// puts first, so ion searches it ahead of PATH, as the shell would.
        #[test]
        fn local_bin_comes_after_the_builds_and_before_path() {
            let dir = TempDir::new("local-bin");
            let home = dir.path().join("home");
            let checkout = dir.path().join("checkout");
            let usr_bin = dir.path().join("usr/bin");
            let mut search = search_in(&home, &checkout);
            search.path_var = Some(env::join_paths([&usr_bin]).unwrap());
            plant(&usr_bin.join(SERVER_EXE));
            plant(&home.join("llama.cpp/build/bin").join(SERVER_EXE));

            let local = home.join(".local/bin").join(SERVER_EXE);
            plant(&local);
            let found = resolve_in(None, &search).unwrap();
            assert_eq!(
                (found.source, &found.path),
                (ServerSource::LocalBin, &local)
            );
            assert_eq!(
                found.to_string(),
                format!("{} (~/.local/bin)", local.display())
            );

            // A folder others can write to is passed over, as for a build.
            chmod(&home.join(".local/bin"), 0o777);
            let found = resolve_in(None, &search).unwrap();
            assert_eq!(found.source, ServerSource::Path);
            assert!(found.to_string().contains("is world-writable"), "{found}");
            chmod(&home.join(".local/bin"), 0o755);

            // A PATH that names ~/.local/bin keeps its own order.
            let local_dir = home.join(".local/bin");
            search.path_var = Some(env::join_paths([&usr_bin, &local_dir]).unwrap());
            let found = resolve_in(None, &search).unwrap();
            assert_eq!(
                (found.source, &found.path),
                (ServerSource::Path, &usr_bin.join(SERVER_EXE))
            );
            search.path_var = Some(env::join_paths([&local_dir, &usr_bin]).unwrap());
            let found = resolve_in(None, &search).unwrap();
            assert_eq!((found.source, &found.path), (ServerSource::Path, &local));
            search.path_var = Some(env::join_paths([&usr_bin]).unwrap());

            let legacy = checkout.join("Linux-AMD/build/bin").join(SERVER_EXE);
            plant(&legacy);
            assert_eq!(resolve_in(None, &search).unwrap().path, legacy);
        }
    }
}
