//! Windows logon launcher. Dispatch happens before Tauri or a webview exists.
//! Configuration is read-only; only the autostart log and engine key may be created.
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

pub(crate) const FILE_WAIT_SECS: u64 = 300;
const LOG_LIMIT: u64 = 10 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Desktop,
    ServePreset(String),
    Invalid,
}

pub(crate) fn parse_args(args: impl IntoIterator<Item = OsString>) -> Mode {
    let args: Vec<OsString> = args.into_iter().collect();
    if args.is_empty() {
        return Mode::Desktop;
    }
    if args.len() != 2 || args[0] != "--serve-preset" {
        return Mode::Invalid;
    }
    match args[1].to_str() {
        Some(id) if valid_preset_id(id) => Mode::ServePreset(id.to_owned()),
        _ => Mode::Invalid,
    }
}

pub(crate) fn valid_preset_id(id: &str) -> bool {
    !id.trim().is_empty()
        && !id.starts_with('-')
        && id.len() <= 512
        && !id.chars().any(char::is_control)
}

fn open_log(directory: &Path, limit: u64) -> io::Result<File> {
    fs::create_dir_all(directory)?;
    let path = directory.join("autostart.log");
    match fs::symlink_metadata(&path) {
        Ok(meta) if !meta.file_type().is_file() => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "autostart log must be a regular file",
            ));
        }
        Ok(meta) if meta.len() > limit => {
            let previous = directory.join("autostart.1.log");
            match fs::symlink_metadata(&previous) {
                Ok(meta) if !meta.file_type().is_file() => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "previous autostart log must be a regular file",
                    ));
                }
                Ok(_) => fs::remove_file(&previous)?,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
            fs::rename(&path, previous)?;
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    OpenOptions::new().create(true).append(true).open(path)
}

fn exit_code(code: Option<i32>) -> i32 {
    code.unwrap_or(1)
}

#[cfg(windows)]
pub(crate) fn dispatch() -> Option<i32> {
    let mode = parse_args(std::env::args_os().skip(1));
    if mode == Mode::Desktop {
        return None;
    }
    let mut log = match crate::paths::local_data_dir()
        .map_err(|_| io::Error::other("local data folder unavailable"))
        .and_then(|dir| open_log(&dir.join("logs"), LOG_LIMIT))
    {
        Ok(log) => log,
        Err(_) => return Some(1),
    };
    let Mode::ServePreset(id) = mode else {
        let _ = writeln!(
            log,
            "[herd] Invalid launcher arguments; expected --serve-preset <id>."
        );
        return Some(2);
    };
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(_) => {
            let _ = writeln!(log, "[herd] Cannot start launcher runtime.");
            return Some(1);
        }
    };
    let code = runtime.block_on(serve(id, &mut log));
    let _ = log.flush();
    // A disconnected NAS can leave a blocking filesystem call outstanding.
    // Do not wait without a deadline while shutting down the launcher runtime.
    runtime.shutdown_timeout(std::time::Duration::from_secs(1));
    Some(code)
}

#[cfg(windows)]
pub(crate) fn config_for(
    preset: &crate::commands::presets::Preset,
) -> crate::commands::server::ServerConfig {
    crate::commands::server::ServerConfig {
        model_path: preset.model_path.clone(),
        host: preset.host.clone(),
        port: preset.port,
        ctx_size: preset.ctx_size,
        n_gpu_layers: preset.n_gpu_layers,
        threads: preset.threads,
        extra_args: preset.extra_args.clone(),
    }
}

#[cfg(windows)]
async fn serve(id: String, log: &mut File) -> i32 {
    use crate::commands::{presets, settings};
    use crate::engine::{ActiveEngine, InferenceEngine};
    use std::process::Stdio;
    use std::time::Duration;

    let _ = writeln!(
        log,
        "[herd] Launcher started at {}.",
        chrono::Utc::now().to_rfc3339()
    );
    let preset = match tokio::time::timeout(
        Duration::from_secs(FILE_WAIT_SECS),
        tokio::task::spawn_blocking(move || {
            presets::list_presets_readonly()
                .map(|store| store.presets.into_iter().find(|preset| preset.id == id))
        }),
    )
    .await
    {
        Ok(Ok(Ok(Some(preset)))) => preset,
        _ => {
            let _ = writeln!(
                log,
                "[herd] Preset not found or its file could not be read; no engine started."
            );
            return 2;
        }
    };
    let config = config_for(&preset);
    let guard_config = config.clone();
    let admitted = tokio::time::timeout(
        Duration::from_secs(10),
        tokio::task::spawn_blocking(move || {
            crate::net::validate_preset_for_autostart(&preset, &guard_config)
        }),
    )
    .await;
    if !matches!(admitted, Ok(Ok(Ok(())))) {
        let _ = writeln!(log, "[herd] Refused unconfirmed or unauthenticated non-loopback preset; confirm its current host in Herd.");
        return 4;
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(FILE_WAIT_SECS);
    let _ = writeln!(
        log,
        "[herd] Waiting up to {FILE_WAIT_SECS} seconds for the engine and model."
    );
    loop {
        let model = config.model_path.clone();
        let available = tokio::task::spawn_blocking(move || {
            let settings = settings::get_settings_sync().ok()?;
            let binary =
                crate::engine::llamacpp::find_llama_server(settings.llama_server_path.as_deref())?;
            (binary.is_file() && Path::new(&model).is_file()).then_some(())
        });
        match tokio::time::timeout_at(deadline, available).await {
            Ok(Ok(Some(()))) => break,
            _ if tokio::time::Instant::now() < deadline => {
                tokio::time::sleep_until(std::cmp::min(
                    deadline,
                    tokio::time::Instant::now() + Duration::from_millis(500),
                ))
                .await;
            }
            _ => {
                let _ = writeln!(log, "[herd] Engine or model still missing after {FILE_WAIT_SECS} seconds; check paths and network access.");
                return 3;
            }
        }
    }
    if crate::commands::server::port_in_use(&config.host, config.port).await {
        let _ = writeln!(
            log,
            "[herd] Refused Start: preset endpoint is already in use."
        );
        return 1;
    }
    let build_config = config.clone();
    let built = tokio::time::timeout(
        Duration::from_secs(30),
        tokio::task::spawn_blocking(move || {
            let built = ActiveEngine::build_launch(&build_config).map_err(|_| 1)?;
            crate::net::validate_prepared_command(&build_config, &built.0).map_err(|_| 4)?;
            Ok::<_, i32>(built)
        }),
    )
    .await;
    let (mut command, notes) = match built {
        Ok(Ok(Ok(built))) => built,
        Ok(Ok(Err(4))) => {
            let _ = writeln!(log, "[herd] Refused prepared launch: non-loopback engine has no verified authentication argument.");
            return 4;
        }
        _ => {
            let _ = writeln!(log, "[herd] Could not prepare engine launch; run Doctor and check the engine key and arguments.");
            return 1;
        }
    };
    for note in notes {
        let _ = writeln!(log, "[herd] {note}");
    }
    let (stdout, stderr) = match (log.try_clone(), log.try_clone()) {
        (Ok(stdout), Ok(stderr)) => (stdout, stderr),
        _ => return 1,
    };
    command
        .stdin(Stdio::null())
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::from(stderr))
        .kill_on_drop(true);
    let mut child = match crate::process::windows::spawn_engine(command).await {
        Ok(child) => child,
        Err(_) => {
            let _ = writeln!(
                log,
                "[herd] Engine spawn or containment failed; no uncontained engine is accepted."
            );
            return 1;
        }
    };
    let _ = writeln!(log, "[herd] Engine started; launcher owns its lifetime.");
    let code = match child.wait().await {
        Ok(status) => exit_code(status.code()),
        Err(_) => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            1
        }
    };
    let _ = writeln!(log, "[herd] Engine ended with exit code {code}.");
    code
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::models::test_dirs::TempDir;

    fn args(items: &[&str]) -> Mode {
        parse_args(items.iter().map(OsString::from))
    }

    #[test]
    fn cli_is_exact_and_never_turns_bad_launcher_arguments_into_desktop() {
        assert_eq!(args(&[]), Mode::Desktop);
        assert_eq!(
            args(&["--serve-preset", "p123"]),
            Mode::ServePreset("p123".into())
        );
        for bad in [
            &["--serve-preset"][..],
            &["--serve-preset", ""],
            &["--serve-preset", "--help"],
            &["--serve-preset", "p1", "extra"],
            &["--unknown"],
            &["--serve-preset", "p1\n--host"],
        ] {
            assert_eq!(args(bad), Mode::Invalid);
        }
    }

    #[test]
    fn rotation_preserves_latest_log_and_uses_append_at_boundary() {
        let dir = TempDir::new("launcher-logs");
        let log = dir.path().join("autostart.log");
        let old = dir.path().join("autostart.1.log");
        fs::write(&log, b"1234").unwrap();
        fs::write(&old, b"older").unwrap();
        writeln!(open_log(dir.path(), 4).unwrap(), "more").unwrap();
        assert_eq!(fs::read(&old).unwrap(), b"older");
        let latest = fs::read(&log).unwrap();
        writeln!(open_log(dir.path(), 4).unwrap(), "new").unwrap();
        assert_eq!(fs::read(&old).unwrap(), latest);
        assert_eq!(fs::read(&log).unwrap(), b"new\n");
    }

    #[test]
    fn rotation_refuses_directory_targets_and_exit_mapping_is_exact() {
        let dir = TempDir::new("launcher-invalid-log");
        fs::create_dir(dir.path().join("autostart.log")).unwrap();
        assert!(open_log(dir.path(), LOG_LIMIT).is_err());
        assert_eq!(exit_code(Some(23)), 23);
        assert_eq!(exit_code(Some(0)), 0);
        assert_eq!(exit_code(None), 1);
        assert_eq!(FILE_WAIT_SECS, 300);
    }
}
