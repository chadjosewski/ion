use std::fs;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use chrono::TimeZone;
use serde_json::{json, Value};

use super::*;
use crate::commands::models::test_dirs::TempDir;
use crate::launch_policy::Provenance;

const MESSAGE: &str = "Server ready.";
const CHILD_MODE: &str = "ION_TEST_FR13_CHILD_MODE";
const CHILD_DIR: &str = "ION_TEST_FR13_CHILD_DIR";

#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl Capture {
    fn output(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

impl Write for Capture {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn records(lines: &str) -> Vec<Value> {
    lines
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn forged_events() {
    tracing::error!(target: "dependency", "dependency-prompt-canary");
    tracing::event!(name: "ion.record", target: "ion", Level::INFO, "forged-prompt-canary");
    tracing::error!(target: "ion", component = "server", server_id = 42_u64,
        HF_TOKEN = "hf-env-canary", authorization = "Bearer authorization-canary", message = MESSAGE);
    tracing::error!(target: "ion", component = "server", server_id = 42_u64, message = MESSAGE);
}

#[test]
fn closed_schema_rejects_raw_events_and_redacts_arguments_on_both_sinks() {
    let dir = TempDir::new("fr13-schema");
    let stdout = Capture::default();
    let sinks = Arc::new(Mutex::new(Sinks::new(
        dir.path(),
        Some(Box::new(stdout.clone())),
    )));
    tracing::subscriber::with_default(subscriber(Level::INFO, sinks, Utc::now), || {
        let span = tracing::error_span!(target: "ion", "span-canary", data = "span-secret");
        let _entered = span.enter();
        forged_events();
        event(Level::DEBUG, Component::App, "Below threshold.", None);
        event(Level::INFO, Component::Server, MESSAGE, Some(42));
        let words = [
            "--api-key",
            "literal-key-canary",
            "--api-key=glued-key-canary",
            "--api-key-file",
            "key-path-canary",
            "--port",
            "12345",
            "--host",
            "custom-host-canary",
            "--ctx-size",
            "55555",
            "--hf-token",
            "hf-argument-canary",
            "--prompt",
            "user-prompt-canary",
            "--hf_token",
            "split-key-fragment-1",
            "split-key-fragment-2",
            "--api-keyglued-prefix-canary",
            "HF_TOKEN=hf-env-canary",
            "Authorization",
            "Bearer authorization-canary",
        ];
        launch_arguments(
            Component::Server,
            Some(42),
            &[RecordedArgs::new(
                Provenance::Launch,
                words.map(String::from).to_vec(),
            )],
        );
        engine_exit(Component::Server, Some(42), Some(23), None);
        launcher_exit(1);
        #[cfg(unix)]
        engine_exit(Component::Server, Some(42), None, Some(15));
    });

    let output = stdout.output();
    for forbidden in [
        "dependency-prompt-canary",
        "forged-prompt-canary",
        "HF_TOKEN",
        "Authorization",
        "authorization-canary",
        "literal-key-canary",
        "glued-key-canary",
        "glued-prefix-canary",
        "key-path-canary",
        "split-key-fragment",
        "hf-argument-canary",
        "hf-env-canary",
        "user-prompt-canary",
        "custom-host-canary",
        "--prompt",
        "span-canary",
        "span-secret",
        "Below threshold.",
    ] {
        assert!(!output.contains(forbidden), "unexpected {forbidden}");
    }
    let entries = records(&output);
    assert_eq!(entries.len(), if cfg!(unix) { 5 } else { 4 });
    assert_eq!(
        entries[0],
        json!({
            "ts": entries[0]["ts"], "level": "INFO", "component": "server",
            "message": MESSAGE, "server_id": 42,
        })
    );
    let ts = DateTime::parse_from_rfc3339(entries[0]["ts"].as_str().unwrap()).unwrap();
    assert_eq!(ts.offset().local_minus_utc(), 0);
    assert_eq!(
        entries[1]["fields"],
        json!({"args": [
            "--api-key", "[redacted]", "[redacted]", "--api-key-file", "[redacted]",
            "--port", "[redacted]", "--host", "[redacted]", "--ctx-size", "[redacted]",
            "--hf-token", "[redacted]", "[redacted]", "[redacted]", "--hf_token",
            "[redacted]", "[redacted]", "[redacted]", "[redacted]", "[redacted]", "[redacted]",
        ], "sources": vec!["launch"; 22]})
    );
    assert_eq!(entries[1].as_object().unwrap().len(), 6);
    assert_eq!(
        entries[2],
        json!({
            "ts": entries[2]["ts"], "level": entries[2]["level"], "component": "server",
            "message": "Engine exited.", "server_id": 42, "fields": {"exit_code": 23},
        })
    );
    assert_eq!(
        entries[3],
        json!({
            "ts": entries[3]["ts"], "level": entries[3]["level"], "component": "launcher",
            "message": "Launcher exited.", "fields": {"exit_code": 1},
        })
    );
    #[cfg(unix)]
    assert_eq!(entries[4]["fields"], json!({"signal": 15}));
    let filename = format!("ion-llm.{}.jsonl", ts.date_naive());
    assert!(daily_files(dir.path())
        .iter()
        .any(|path| path.file_name().unwrap().to_str().unwrap() == filename));
    assert_eq!(daily_text(dir.path()), output);
}

#[test]
fn option_shaped_values_are_redacted_across_groups_on_both_sinks() {
    let temp = TempDir::new("fr13-option-values");
    let stdout = Capture::default();
    let sinks = Arc::new(Mutex::new(Sinks::new(
        temp.path(),
        Some(Box::new(stdout.clone())),
    )));
    tracing::subscriber::with_default(subscriber(Level::INFO, sinks, Utc::now), || {
        let group = |words: &[&str]| {
            RecordedArgs::new(
                Provenance::Launch,
                words.iter().map(|word| (*word).into()).collect(),
            )
        };
        launch_arguments(
            Component::Server,
            None,
            &[
                group(&["--model"]),
                group(&[
                    "--host",
                    "--port",
                    "8080",
                    "--prompt",
                    "--ctx-size",
                    "--host",
                    "localhost",
                ]),
                group(&["--unknown", "--hf_token", "--ctx-size", "4096"]),
                group(&["--host", "after-unknown"]),
            ],
        );
        launch_arguments(Component::Server, None, &[group(&["--", "--api-key"])]);
    });
    let output = stdout.output();
    let entries = records(&output);
    assert_eq!(
        entries[0]["fields"]["args"],
        json!([
            "[redacted]",
            "[redacted]",
            "--port",
            "[redacted]",
            "[redacted]",
            "[redacted]",
            "--host",
            "[redacted]",
            "[redacted]",
            "[redacted]",
            "[redacted]",
            "[redacted]",
            "[redacted]",
            "[redacted]",
        ])
    );
    assert_eq!(
        entries[1]["fields"]["args"],
        json!(["[redacted]", "[redacted]"])
    );
    assert_eq!(daily_text(temp.path()), output);
}

#[test]
fn launch_argument_sources_name_every_provenance_in_word_order() {
    let temp = TempDir::new("fr13-argument-sources");
    let stdout = Capture::default();
    let sinks = Arc::new(Mutex::new(Sinks::new(
        temp.path(),
        Some(Box::new(stdout.clone())),
    )));
    let all = [
        (Provenance::Ion, "ion"),
        (Provenance::Launch, "launch"),
        (Provenance::Settings, "settings"),
        (Provenance::IonDefault, "ion_default"),
        (Provenance::Recommended, "recommended"),
        (Provenance::Extension, "extension"),
        (Provenance::ExtraArgsSettings, "extra_args_settings"),
        (Provenance::ExtraArgsLaunch, "extra_args_launch"),
        (Provenance::Environment, "environment"),
        (Provenance::ConfigIni, "config_ini"),
        (Provenance::EngineDefault, "engine_default"),
    ];
    let groups: Vec<_> = all
        .iter()
        .map(|(provenance, _)| {
            RecordedArgs::new(
                *provenance,
                vec!["--port".into(), "source-value-canary".into()],
            )
        })
        .chain([RecordedArgs::new(Provenance::Launch, Vec::new())])
        .collect();
    tracing::subscriber::with_default(subscriber(Level::INFO, sinks, Utc::now), || {
        launch_arguments(Component::Launcher, None, &groups);
    });
    let output = stdout.output();
    assert!(!output.contains("source-value-canary"));
    let entries = records(&output);
    let expected: Vec<_> = all.iter().flat_map(|(_, name)| [*name, *name]).collect();
    assert_eq!(entries[0]["fields"]["sources"], json!(expected));
    assert_eq!(
        entries[0]["fields"]["args"].as_array().unwrap().len(),
        expected.len()
    );
}

#[test]
fn refusals_carry_only_closed_cause_fields() {
    use crate::launch_policy::{Decision, Finding};

    let temp = TempDir::new("fr13-refusal-fields");
    let stdout = Capture::default();
    let sinks = Arc::new(Mutex::new(Sinks::new(
        temp.path(),
        Some(Box::new(stdout.clone())),
    )));
    let finding = |provenance: Option<Provenance>| {
        let finding = Finding::new("field-canary", "finding-text-canary")
            .with_value("finding-value-canary")
            .with_limit("limit-canary");
        match provenance {
            Some(provenance) => finding.with_provenance(provenance),
            None => finding,
        }
    };
    let mut decision = Decision::refuse("headline-canary")
        .transient()
        .with_finding(finding(Some(Provenance::Launch)))
        .with_finding(finding(Some(Provenance::Environment)))
        .with_finding(finding(Some(Provenance::Launch)))
        .with_finding(finding(None));
    decision.source = Some("example.provider-id-canary".into());
    tracing::subscriber::with_default(subscriber(Level::INFO, sinks, Utc::now), || {
        launch_refused(
            Component::Launcher,
            None,
            "Launch refused.",
            RefusalStage::Admission,
            Some(&decision),
        );
        launch_refused(
            Component::Server,
            Some(7),
            "Server launch refused.",
            RefusalStage::Start,
            Some(&Decision::refuse("second-headline-canary")),
        );
        for stage in [
            RefusalStage::Registration,
            RefusalStage::MachinePolicy,
            RefusalStage::PolicyStop,
            RefusalStage::KeyCheck,
            RefusalStage::Options,
        ] {
            launch_refused(Component::Launcher, None, "Launch refused.", stage, None);
        }
    });
    let output = stdout.output();
    for forbidden in ["canary", "example.provider"] {
        assert!(!output.contains(forbidden), "unexpected {forbidden}");
    }
    let entries = records(&output);
    assert_eq!(
        entries[0],
        json!({
            "ts": entries[0]["ts"], "level": "WARN", "component": "launcher",
            "message": "Launch refused.",
            "fields": {"stage": "admission", "extension": true, "transient": true, "sources": ["environment", "launch"]},
        })
    );
    assert_eq!(
        entries[1],
        json!({
            "ts": entries[1]["ts"], "level": "WARN", "component": "server",
            "message": "Server launch refused.", "server_id": 7,
            "fields": {"stage": "start", "extension": false, "transient": false, "sources": []},
        })
    );
    let stages: Vec<_> = entries[2..]
        .iter()
        .map(|entry| entry["fields"]["stage"].clone())
        .collect();
    assert_eq!(
        stages,
        [
            json!("registration"),
            json!("machine_policy"),
            json!("policy_stop"),
            json!("key_check"),
            json!("options")
        ]
    );
    assert!(entries[2..]
        .iter()
        .all(|entry| entry["fields"]["transient"] == false
            && entry["fields"]["extension"] == false
            && entry["fields"]["sources"] == json!([])));
}

fn open_for_date(dir: &Path, date: NaiveDate) -> io::Result<Box<dyn Write + Send>> {
    let path = dir.join(format!("ion-llm.{date}.jsonl"));
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map(|file| Box::new(file) as Box<dyn Write + Send>)
}

#[test]
fn same_sink_reopens_on_new_utc_day() {
    assert_daily_reopen(false);
}

#[test]
fn failed_daily_reopen_retires_old_file_and_preserves_stdout() {
    assert_daily_reopen(true);
}

fn assert_daily_reopen(fail: bool) {
    let temp = TempDir::new("fr13-rollover");
    let stdout = Capture::default();
    let first = Utc::now().date_naive();
    let second = first.succ_opt().unwrap();
    let day = Arc::new(Mutex::new(first));
    let sink_day = day.clone();
    let sinks = Arc::new(Mutex::new(Sinks::new_with_day(
        temp.path(),
        Some(Box::new(stdout.clone())),
        move || *sink_day.lock().unwrap(),
        open_for_date,
    )));
    let formatter_day = day.clone();
    let format_now = move || {
        formatter_day
            .lock()
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
    };
    let old_file = temp.path().join(format!("ion-llm.{first}.jsonl"));
    let new_file = temp.path().join(format!("ion-llm.{second}.jsonl"));
    if fail {
        fs::create_dir(&new_file).unwrap();
    }
    let unrelated = temp.path().join("autostart.log");
    fs::write(&unrelated, b"engine only").unwrap();

    tracing::subscriber::with_default(subscriber(Level::INFO, sinks.clone(), format_now), || {
        event(Level::INFO, Component::App, "First day.", None);
        let first_line = fs::read_to_string(&old_file).unwrap();
        assert_eq!(records(&first_line)[0]["message"], "First day.");
        *day.lock().unwrap() = second;
        event(Level::INFO, Component::App, "Second day.", None);
        assert_eq!(fs::read_to_string(&old_file).unwrap(), first_line);
        assert_eq!(sinks.lock().unwrap().file.is_some(), !fail);
    });

    let stdout_entries = records(&stdout.output());
    assert_eq!(stdout_entries.len(), 2);
    assert_eq!(stdout_entries[1]["message"], "Second day.");
    let stamp = DateTime::parse_from_rfc3339(stdout_entries[1]["ts"].as_str().unwrap()).unwrap();
    assert_eq!(stamp.date_naive(), second);
    assert_eq!(fs::read(&unrelated).unwrap(), b"engine only");
    if !fail {
        let entries = records(&fs::read_to_string(new_file).unwrap());
        assert_eq!(entries, stdout_entries[1..]);
        assert!(daily_files(temp.path()).len() <= 14);
    }
}

#[test]
fn injected_paths_require_absolute_roots() {
    let temp = TempDir::new("fr13-path");
    let home = temp.path().join("home");
    let state = temp.path().join("state");
    let local = temp.path().join("local");
    let relative = Path::new("relative");
    assert_eq!(
        resolve_log_dir(Platform::Windows, Some(&home), Some(&state), Some(&local)),
        local.join("com.ion-llm.app/logs")
    );
    assert_eq!(
        resolve_log_dir(Platform::Macos, Some(&home), Some(&state), Some(&local)),
        home.join("Library/Logs/com.ion-llm.app")
    );
    assert_eq!(
        resolve_log_dir(Platform::Linux, Some(&home), Some(&state), Some(&local)),
        state.join("com.ion-llm.app/logs")
    );
    for fallback in [None, Some(relative)] {
        assert_eq!(
            resolve_log_dir(Platform::Linux, Some(&home), fallback, Some(&local)),
            home.join(".local/state/com.ion-llm.app/logs")
        );
    }
    for platform in [Platform::Windows, Platform::Macos, Platform::Linux] {
        assert_eq!(
            resolve_log_dir(platform, Some(relative), Some(relative), None),
            PathBuf::new()
        );
    }
}

#[test]
fn windows_root_falls_back_to_the_known_folder_only_when_the_variable_is_unusable() {
    let temp = TempDir::new("fr13-windows-root");
    let variable = temp.path().join("variable");
    let known = temp.path().join("known");
    let known_folder = || Some(known.clone());
    assert_eq!(
        windows_local_root(Some(variable.clone()), known_folder),
        Some(variable)
    );
    for unusable in [None, Some(PathBuf::from("relative")), Some(PathBuf::new())] {
        assert_eq!(
            windows_local_root(unusable, known_folder),
            Some(known.clone())
        );
    }
    assert_eq!(windows_local_root(None, || None), None);
}

#[test]
fn formatter_uses_utc_dates_across_midnight() {
    let stdout = Capture::default();
    for stamp in ["2031-03-15T18:59:59-05:00", "2031-03-15T19:00:00-05:00"] {
        let clock = DateTime::parse_from_rfc3339(stamp)
            .unwrap()
            .with_timezone(&Utc);
        let sinks = Arc::new(Mutex::new(Sinks::new(
            Path::new(""),
            Some(Box::new(stdout.clone())),
        )));
        tracing::subscriber::with_default(subscriber(Level::INFO, sinks, move || clock), || {
            event(Level::INFO, Component::App, MESSAGE, None);
        });
    }
    let entries = records(&stdout.output());
    let utc = |index: usize| {
        DateTime::parse_from_rfc3339(entries[index]["ts"].as_str().unwrap())
            .unwrap()
            .with_timezone(&Utc)
    };
    assert_eq!(
        utc(0),
        Utc.with_ymd_and_hms(2031, 3, 15, 23, 59, 59).unwrap()
    );
    assert_eq!(utc(1), Utc.with_ymd_and_hms(2031, 3, 16, 0, 0, 0).unwrap());
}

#[test]
fn formatter_does_not_reuse_the_inflight_record_during_nested_emission() {
    let stdout = Capture::default();
    let sinks = Arc::new(Mutex::new(Sinks::new(
        Path::new(""),
        Some(Box::new(stdout.clone())),
    )));
    let now = || {
        forged_events();
        event(Level::INFO, Component::Models, "Nested event.", None);
        Utc::now()
    };
    tracing::subscriber::with_default(subscriber(Level::INFO, sinks, now), || {
        event(Level::INFO, Component::Server, MESSAGE, Some(7));
        event(Level::INFO, Component::System, "Formatter resumed.", None);
    });
    let entries = records(&stdout.output());
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0]["message"], MESSAGE);
    assert_eq!(entries[1]["message"], "Formatter resumed.");
    assert!(entries[1].get("server_id").is_none());
}

/// ion's dated files in date order.
fn daily_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            let name = path.file_name().unwrap().to_string_lossy();
            name.starts_with("ion-llm.") && name.ends_with(".jsonl")
        })
        .collect();
    files.sort();
    files
}

/// Every dated file's text in date order. A write after UTC midnight
/// starts a second file, so fixtures that run on the real clock must not
/// assume there is only one.
fn daily_text(dir: &Path) -> String {
    daily_files(dir)
        .iter()
        .map(|path| fs::read_to_string(path).unwrap())
        .collect()
}

#[test]
fn daily_retention_preserves_other_logs() {
    let dir = TempDir::new("fr13-retention");
    for day in 1..=16 {
        fs::write(
            dir.path().join(format!("ion-llm.2021-01-{day:02}.jsonl")),
            b"old",
        )
        .unwrap();
    }
    fs::create_dir(dir.path().join("engine")).unwrap();
    let unrelated = [
        "autostart.log",
        "autostart.1.log",
        "notes.jsonl",
        "ion-llm.txt",
        "engine/run.log",
    ];
    for name in unrelated {
        fs::write(dir.path().join(name), b"unrelated").unwrap();
    }
    let sinks = Arc::new(Mutex::new(Sinks::new(dir.path(), None)));
    tracing::subscriber::with_default(subscriber(Level::INFO, sinks, Utc::now), || {
        event(Level::INFO, Component::App, MESSAGE, None);
    });
    let files = daily_files(dir.path());
    assert!(files.len() <= 14);
    assert!(files
        .iter()
        .any(|path| fs::read_to_string(path).unwrap().contains(MESSAGE)));
    for name in unrelated {
        assert_eq!(fs::read(dir.path().join(name)).unwrap(), b"unrelated");
    }
}

#[test]
fn installs_and_shuts_down_once_in_an_isolated_process() {
    let temp = TempDir::new("fr13-child");
    for mode in ["file", "failed", "missing", "foreign", "reentrant"] {
        let output = run_child("logging::tests::child", mode, &temp.path().join(mode));
        let stdout = String::from_utf8(output.stdout).unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "{mode}: {stdout}\n{stderr}");
        assert!(stdout.contains("test result: ok. 1 passed"), "{stdout}");
        let lines = stdout
            .lines()
            .filter(|line| line.starts_with('{'))
            .collect::<Vec<_>>();
        assert_eq!(
            lines.len(),
            if mode == "failed" { 1 } else { 0 },
            "{stdout}"
        );
        if mode == "failed" {
            assert_eq!(records(lines[0])[0]["message"], MESSAGE);
        }
        assert!(!stdout.contains("forged-prompt-canary"));
        assert!(!stdout.contains("Below threshold."));
        assert!(!stdout.contains("After shutdown."));
    }
}

#[test]
fn child() {
    let Ok(mode) = std::env::var(CHILD_MODE) else {
        return;
    };
    let dir = PathBuf::from(std::env::var_os(CHILD_DIR).unwrap());
    if mode == "reentrant" {
        check_global_writer_reentrancy();
        return;
    }
    assert!(!file_log());
    let default_dir = log_dir();
    assert!(default_dir.as_os_str().is_empty() || default_dir.is_absolute());
    let configured_dir = if mode == "missing" {
        PathBuf::new()
    } else {
        dir.clone()
    };
    if mode == "failed" {
        fs::write(&dir, b"not a directory").unwrap();
    }
    if mode == "foreign" {
        tracing::subscriber::set_global_default(tracing::subscriber::NoSubscriber::default())
            .unwrap();
        let error = init(LogOptions {
            dir: dir.clone(),
            stdout: false,
            level: Level::INFO,
        })
        .err()
        .expect("foreign subscriber must prevent initialization");
        assert_eq!(
            serde_json::to_value(error).unwrap()["error"]["code"],
            "conflict"
        );
        assert!(!dir.exists());
        assert!(!file_log());
        assert_eq!(log_dir(), default_dir);
        return;
    }
    let guard = init(LogOptions {
        dir: configured_dir.clone(),
        stdout: mode == "failed",
        level: Level::INFO,
    })
    .unwrap();
    assert_eq!(log_dir(), configured_dir);
    assert_eq!(file_log(), mode == "file");
    let second = dir.with_extension("second");
    let error = init(LogOptions {
        dir: second.clone(),
        stdout: true,
        level: Level::TRACE,
    })
    .err()
    .expect("second initialization must fail");
    assert_eq!(
        serde_json::to_value(error).unwrap()["error"]["code"],
        "conflict"
    );
    assert!(!second.exists());
    assert_eq!(log_dir(), configured_dir);
    assert_eq!(file_log(), mode == "file");
    forged_events();
    event(Level::DEBUG, Component::App, "Below threshold.", None);
    event(Level::INFO, Component::App, MESSAGE, None);
    drop(guard);
    assert!(!file_log());
    assert_eq!(log_dir(), configured_dir);
    event(Level::ERROR, Component::System, "After shutdown.", None);
    if mode == "file" {
        let entries = records(&daily_text(&dir));
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["message"], MESSAGE);
    }
    if mode == "failed" {
        assert_eq!(fs::read(&dir).unwrap(), b"not a directory");
    }
}

fn check_global_writer_reentrancy() {
    struct NestedWriter {
        capture: Capture,
        called: bool,
    }

    impl Write for NestedWriter {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if !std::mem::replace(&mut self.called, true) {
                event(Level::INFO, Component::App, "Nested writer event.", None);
            }
            self.capture.write(bytes)
        }

        fn flush(&mut self) -> io::Result<()> {
            self.capture.flush()
        }
    }

    let stdout = Capture::default();
    let sinks = Arc::new(Mutex::new(Sinks::new(
        Path::new(""),
        Some(Box::new(NestedWriter {
            capture: stdout.clone(),
            called: false,
        })),
    )));
    tracing::subscriber::set_global_default(subscriber(Level::INFO, sinks, Utc::now)).unwrap();
    event(Level::INFO, Component::App, "Outer writer event.", None);
    event(Level::INFO, Component::App, "Following writer event.", None);
    let entries = records(&stdout.output());
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0]["message"], "Outer writer event.");
    assert_eq!(entries[1]["message"], "Following writer event.");
}

pub(crate) fn run_child(filter: &str, mode: &str, dir: &Path) -> std::process::Output {
    run_child_with_stderr(filter, mode, dir, false)
}

fn run_child_with_stderr(
    filter: &str,
    mode: &str,
    dir: &Path,
    close_stderr: bool,
) -> std::process::Output {
    let cwd = TempDir::new("fr13-child-cwd");
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.current_dir(cwd.path())
        // More than one test thread keeps libtest's `test <name> ...` prefix
        // off the line the child prints, whatever RUST_TEST_THREADS says.
        .args(["--exact", filter, "--nocapture", "--test-threads=2"])
        .env(CHILD_MODE, mode)
        .env(CHILD_DIR, dir)
        .env("RUST_LOG", "trace,ion=trace,dependency=trace")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for var in [
        "HOME",
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
        "XDG_STATE_HOME",
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
    ] {
        cmd.env(var, dir);
    }
    let fork_guard = crate::commands::server::FORKS.blocking_read();
    let mut child = cmd.spawn().unwrap();
    drop(fork_guard);
    if close_stderr {
        drop(child.stderr.take().unwrap());
        fs::write(dir.join("stderr-closed"), b"").unwrap();
    }
    let deadline = Instant::now() + Duration::from_secs(90);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("logging child timed out in {mode}");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    child.wait_with_output().unwrap()
}

pub(crate) fn child_params() -> Option<(String, PathBuf)> {
    let mode = std::env::var(CHILD_MODE).ok()?;
    let dir = PathBuf::from(std::env::var_os(CHILD_DIR).unwrap());
    Some((mode, dir))
}

#[test]
fn panic_location_uses_only_safe_rust_basenames() {
    assert_eq!(
        panic_location(Some((r"C:\Users\account-canary\logging.rs", 12, 7))),
        "logging.rs:12:7"
    );
    assert_eq!(
        panic_location(Some(("/home/account-canary/logging.rs", 12, 7))),
        "logging.rs:12:7"
    );
    assert_eq!(
        panic_location(Some(("/home/account-canary/café.rs", 1, 2))),
        "[redacted]"
    );
    assert_eq!(
        panic_location(Some(("unexpected?name.rs", 1, 2))),
        "[redacted]"
    );
    assert_eq!(panic_location(None), "[unknown]");
}

struct TrackingPanicFile {
    file: fs::File,
    actions: Arc<Mutex<Vec<&'static str>>>,
    fail: &'static [&'static str],
}

impl Write for TrackingPanicFile {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.actions.lock().unwrap().push("write");
        if self.fail.contains(&"write") {
            return Err(io::Error::other("injected target write failure"));
        }
        self.file.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.actions.lock().unwrap().push("flush");
        if self.fail.contains(&"flush") {
            return Err(io::Error::other("injected target flush failure"));
        }
        self.file.flush()
    }
}

impl PanicFile for TrackingPanicFile {
    fn sync_data(&self) -> io::Result<()> {
        self.actions.lock().unwrap().push("sync");
        if self.fail.contains(&"sync") {
            return Err(io::Error::other("injected target sync failure"));
        }
        self.file.sync_data()
    }
}

#[test]
fn panic_opens_new_day_before_writing_flushing_and_syncing() {
    let temp = TempDir::new("fr13-panic-rollover");
    let first = NaiveDate::from_ymd_opt(2030, 5, 14).unwrap();
    let second = first.succ_opt().unwrap();
    for days_ago in 1..=13 {
        let day = first - chrono::Days::new(days_ago);
        fs::write(temp.path().join(format!("ion-llm.{day}.jsonl")), b"old").unwrap();
    }
    let day = Arc::new(Mutex::new(first));
    let seam_day = day.clone();
    let state = LogState {
        dir: temp.path().to_path_buf(),
        sinks: Arc::new(Mutex::new(Sinks::new_with_day(
            temp.path(),
            None,
            move || *seam_day.lock().unwrap(),
            open_for_date,
        ))),
    };
    let dest = temp.path().join(format!("ion-llm.{second}.jsonl"));
    let oldest = temp.path().join("ion-llm.2030-05-01.jsonl");
    let actions = Arc::new(Mutex::new(Vec::new()));
    assert_eq!(daily_files(temp.path()).len(), 14);
    *day.lock().unwrap() = second;
    let record = PanicRecord::general(Some(("logging.rs", 8, 9)));
    let panic_time = second.and_hms_opt(0, 0, 1).unwrap().and_utc();
    append_panic_with(&record, &state, panic_time, |active, observed| {
        assert_eq!(observed, second);
        let file = open_panic_file(active, observed)?;
        assert!(!oldest.exists());
        assert!(dest.is_file());
        Ok(TrackingPanicFile {
            file,
            actions: actions.clone(),
            fail: &[],
        })
    })
    .unwrap();
    assert_eq!(*actions.lock().unwrap(), ["write", "flush", "sync"]);
    assert_eq!(daily_files(temp.path()).len(), 14);
    let first_lines = records(&fs::read_to_string(&dest).unwrap());
    assert_eq!(first_lines.len(), 1);
    assert_eq!(first_lines[0]["message"], "ion panicked.");
    assert_eq!(first_lines[0]["ts"], panic_time.to_rfc3339());
    assert_eq!(
        state.sinks.lock().unwrap().file.as_ref().unwrap().opened_on,
        first
    );
    tracing::subscriber::with_default(
        subscriber(Level::INFO, state.sinks.clone(), Utc::now),
        || {
            event(
                Level::INFO,
                Component::App,
                "Following ordinary line.",
                None,
            );
        },
    );
    let lines = records(&fs::read_to_string(dest).unwrap());
    assert_eq!(lines[0], first_lines[0]);
    assert_eq!(lines[1]["message"], "Following ordinary line.");
}

#[test]
fn panic_attempts_flush_and_sync_after_a_target_error_and_preserves_stdout() {
    let cases: &[&[&str]] = &[&["write", "flush", "sync"], &["flush", "sync"], &["sync"]];
    for &fail in cases {
        let first = fail[0];
        let temp = TempDir::new("fr13-panic-target-sync");
        let stdout = Capture::default();
        let today = NaiveDate::from_ymd_opt(2030, 5, 14).unwrap();
        let state = LogState {
            dir: temp.path().to_path_buf(),
            sinks: Arc::new(Mutex::new(Sinks::new_with_day(
                temp.path(),
                Some(Box::new(stdout.clone())),
                move || today,
                open_for_date,
            ))),
        };
        let actions = Arc::new(Mutex::new(Vec::new()));
        let now = today.and_hms_opt(0, 0, 1).unwrap().and_utc();
        let result = append_panic_with(&PanicRecord::general(None), &state, now, |active, day| {
            Ok(TrackingPanicFile {
                file: open_panic_file(active, day)?,
                actions: actions.clone(),
                fail,
            })
        });
        assert_eq!(
            result.unwrap_err().to_string(),
            format!("injected target {first} failure")
        );
        assert_eq!(*actions.lock().unwrap(), ["write", "flush", "sync"]);
        assert!(state.sinks.lock().unwrap().file.is_none());
        let dest = temp.path().join(format!("ion-llm.{today}.jsonl"));
        let lines = fs::read_to_string(dest).unwrap();
        let stdout = stdout.output();
        let entries = records(&stdout);
        assert_eq!(
            entries,
            [json!({
                "ts": now.to_rfc3339(), "level": "ERROR", "component": "system", "message": "ion panicked.",
                "fields": {"panic_message": "[redacted]", "location": "[unknown]"},
            })]
        );
        if first == "write" {
            assert!(lines.is_empty());
        } else {
            assert_eq!(stdout, lines);
        }
    }
}

#[test]
fn panic_retention_failure_declines_creation_and_preserves_stdout() {
    let temp = TempDir::new("fr13-panic-retention-failure");
    let stdout = Capture::default();
    let first = NaiveDate::from_ymd_opt(2030, 5, 14).unwrap();
    let second = first.succ_opt().unwrap();
    for days_ago in 1..=13 {
        let day = first - chrono::Days::new(days_ago);
        fs::write(temp.path().join(format!("ion-llm.{day}.jsonl")), b"old").unwrap();
    }
    let invalid = [
        "autostart.log",
        "ion-llm.2020-01-00.jsonl",
        "ion-llmX.2020-01-01.jsonl",
        "notes.jsonl",
    ];
    for name in invalid {
        fs::write(temp.path().join(name), b"unrelated").unwrap();
    }
    let directory = temp.path().join("ion-llm.2020-01-02.jsonl");
    fs::create_dir(&directory).unwrap();
    let sym_day = NaiveDate::from_ymd_opt(2020, 1, 3).unwrap();
    let sym = temp.path().join(format!("ion-llm.{sym_day}.jsonl"));
    #[cfg(unix)]
    std::os::unix::fs::symlink(temp.path().join("notes.jsonl"), &sym).unwrap();
    #[cfg(unix)]
    let linked = true;
    // Creating a symbolic link needs Developer Mode or the
    // SeCreateSymbolicLinkPrivilege on Windows (hosted runners have it).
    // Without it the reparse-point case cannot run, so the test fails unless
    // ION_TEST_ALLOW_NO_SYMLINK=1 accepts the gap; libtest would hide a
    // printed skip notice in a passing run.
    #[cfg(windows)]
    let linked = match std::os::windows::fs::symlink_file(temp.path().join("notes.jsonl"), &sym) {
        Ok(()) => true,
        Err(error) if error.raw_os_error() == Some(1314)
            && std::env::var_os("ION_TEST_ALLOW_NO_SYMLINK").is_some_and(|value| value == "1") => false,
        Err(error) => panic!(
            "could not create the test symbolic link ({error}); enable Developer Mode or set ION_TEST_ALLOW_NO_SYMLINK=1 to accept an untested reparse-point case"
        ),
    };

    let day = Arc::new(Mutex::new(first));
    let seam_day = day.clone();
    let state = LogState {
        dir: temp.path().to_path_buf(),
        sinks: Arc::new(Mutex::new(Sinks::new_with_day(
            temp.path(),
            Some(Box::new(stdout.clone())),
            move || *seam_day.lock().unwrap(),
            open_for_date,
        ))),
    };
    let oldest = temp.path().join("ion-llm.2030-05-01.jsonl");
    let existing = temp.path().join(format!("ion-llm.{first}.jsonl"));
    fs::write(&existing, b"existing\n").unwrap();
    let record = PanicRecord::general(None);
    let first_time = first.and_hms_opt(0, 0, 1).unwrap().and_utc();
    append_panic_with(&record, &state, first_time, |active, observed| {
        open_panic_file_with(active, observed, |_| {
            panic!("an existing target must not prune")
        })
    })
    .unwrap();
    assert!(fs::read_to_string(&existing)
        .unwrap()
        .starts_with("existing\n"));

    *day.lock().unwrap() = second;
    let mut attempted = Vec::new();
    let second_time = second.and_hms_opt(0, 0, 1).unwrap().and_utc();
    let result = append_panic_with(&record, &state, second_time, |active, observed| {
        open_panic_file_with(active, observed, |path| {
            attempted.push(path.to_path_buf());
            Err(io::Error::other("injected retention removal failure"))
        })
    });
    assert!(result.is_err());
    assert_eq!(attempted, std::slice::from_ref(&oldest));
    assert_eq!(fs::read(oldest).unwrap(), b"old");
    assert!(!temp.path().join(format!("ion-llm.{second}.jsonl")).exists());
    assert!(state.sinks.lock().unwrap().file.is_none());
    assert_eq!(records(&stdout.output()).len(), 2);
    for name in invalid {
        assert_eq!(fs::read(temp.path().join(name)).unwrap(), b"unrelated");
    }
    assert!(directory.is_dir());
    if linked {
        assert!(open_panic_target(&sym, false).is_err());
        assert!(fs::symlink_metadata(sym).unwrap().file_type().is_symlink());
    }
}

#[test]
fn panic_pruning_an_open_ordinary_file_rebuilds_even_if_its_day_returns() {
    let temp = TempDir::new("fr13-panic-pruned-ordinary");
    let first = NaiveDate::from_ymd_opt(2030, 5, 1).unwrap();
    let next = first + chrono::Days::new(14);
    for days_after in 1..=13 {
        let day = first + chrono::Days::new(days_after);
        fs::write(daily_path(temp.path(), day), b"newer").unwrap();
    }
    let state = LogState {
        dir: temp.path().to_path_buf(),
        sinks: Arc::new(Mutex::new(Sinks::new_with_day(
            temp.path(),
            None,
            move || first,
            open_for_date,
        ))),
    };
    let first_path = daily_path(temp.path(), first);
    assert!(first_path.exists());
    let panic_time = next.and_hms_opt(0, 0, 1).unwrap().and_utc();
    append_panic_with(
        &PanicRecord::general(None),
        &state,
        panic_time,
        open_panic_file,
    )
    .unwrap();
    {
        let sinks = state.sinks.lock().unwrap();
        let file = sinks.file.as_ref().unwrap();
        assert_eq!(file.opened_on, first);
        assert!(file.rebuild);
    }
    tracing::subscriber::with_default(
        subscriber(Level::INFO, state.sinks.clone(), Utc::now),
        || {
            event(
                Level::INFO,
                Component::App,
                "Ordinary line after clock returned.",
                None,
            );
        },
    );
    let entries = records(&fs::read_to_string(first_path).unwrap());
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["message"], "Ordinary line after clock returned.");
}

const PANIC_CANARY: &str = "HF_TOKEN=panic-token-canary Authorization: prompt-canary";

#[test]
fn panic_is_durable_before_explicit_abort() {
    let temp = TempDir::new("fr13-panic-abort");
    let output = run_child("logging::tests::panic_child", "abort", temp.path());
    assert!(!output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stdout.contains("panic hook returned"), "{stdout}\n{stderr}");
    for forbidden in ["panic-token-canary", "prompt-canary", "Authorization"] {
        assert!(!stderr.contains(forbidden), "{stderr}");
    }
    let actual = daily_files(temp.path());
    assert!(actual.len() <= 14);
    let mut entries = Vec::new();
    for path in actual {
        assert!(path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(daily_name));
        let written = fs::read_to_string(path).unwrap();
        if written == "old" {
            continue;
        }
        assert!(!written.contains("panic-token-canary"));
        assert!(!written.contains("prompt-canary"));
        entries.extend(records(&written));
    }
    assert_eq!(entries.len(), 1);
    let entry = &entries[0];
    assert_eq!(
        entry,
        &json!({
            "ts": entry["ts"], "level": "ERROR", "component": "system", "message": "ion panicked.",
            "fields": {"panic_message": "[redacted]", "location": entry["fields"]["location"]},
        })
    );
    assert!(entry["fields"]["location"]
        .as_str()
        .unwrap()
        .starts_with("tests.rs:"));
}

#[test]
fn panic_waits_for_other_writer_and_avoids_same_thread_deadlocks() {
    let temp = TempDir::new("fr13-panic-gate");
    for mode in [
        "contended",
        "write",
        "flush",
        "panic-flush",
        "shutdown",
        "reentrant-hook",
        "degraded",
    ] {
        let dir = temp.path().join(mode);
        let output = run_child("logging::tests::panic_child", mode, &dir);
        let stdout = String::from_utf8(output.stdout).unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "{mode}: {stdout}\n{stderr}");
        assert!(stdout.contains("test result: ok. 1 passed"), "{stdout}");
        for forbidden in ["panic-token-canary", "prompt-canary", "Authorization"] {
            assert!(!stderr.contains(forbidden), "{stderr}");
        }
    }
}

#[test]
fn panic_child() {
    use std::sync::mpsc::{sync_channel, Receiver, SyncSender};

    let Some((mode, dir)) = child_params() else {
        return;
    };
    if mode == "broken-stderr" {
        broken_stderr_panic_fixture(&dir);
        return;
    }
    if mode == "same-day" {
        same_day_panic_fixture(&dir);
        return;
    }
    if mode == "abort" {
        suppress_abort_dialogs();
        for day in 1..=14 {
            fs::write(dir.join(format!("ion-llm.2020-01-{day:02}.jsonl")), b"old").unwrap();
        }
    }
    if mode == "degraded" {
        fs::write(&dir, b"blocked").unwrap();
    }
    let guard = init(LogOptions {
        dir: dir.clone(),
        stdout: false,
        level: Level::INFO,
    })
    .unwrap();
    let deliberate = || assert!(std::panic::catch_unwind(|| panic!("{PANIC_CANARY}")).is_err());

    if mode == "abort" {
        deliberate();
        println!("panic hook returned");
        std::process::abort();
    }
    if mode == "degraded" {
        assert!(!file_log());
        deliberate();
        return;
    }

    let state = STATE.get().unwrap();
    if mode == "contended" {
        struct BlockingWriter(Option<(SyncSender<()>, Receiver<()>)>);
        impl Write for BlockingWriter {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                if let Some((started, resume)) = self.0.take() {
                    started.send(()).unwrap();
                    resume.recv().unwrap();
                }
                Ok(bytes.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let (started, blocked) = sync_channel(0);
        let (resume, waiting) = sync_channel(0);
        state.sinks.lock().unwrap().stdout =
            Some(Box::new(BlockingWriter(Some((started, waiting)))));
        let normal =
            std::thread::spawn(|| event(Level::INFO, Component::App, "Prior ordinary line.", None));
        blocked.recv_timeout(Duration::from_secs(2)).unwrap();
        let previous = std::panic::take_hook();
        let (enter_hook, entered) = sync_channel(1);
        std::panic::set_hook(Box::new(move |info| {
            let _ = enter_hook.send(());
            previous(info);
        }));
        let (returned, finished) = sync_channel(1);
        let panicking = std::thread::spawn(move || {
            deliberate();
            returned.send(()).unwrap();
        });
        entered.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(finished.recv_timeout(Duration::from_millis(80)).is_err());
        resume.send(()).unwrap();
        normal.join().unwrap();
        finished.recv_timeout(Duration::from_secs(2)).unwrap();
        panicking.join().unwrap();
        let lines = records(&daily_text(&dir));
        assert_eq!(
            lines
                .iter()
                .map(|entry| entry["message"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["Prior ordinary line.", "ion panicked."]
        );
        return;
    }

    struct PanickingWriter {
        inner: Box<dyn Write + Send>,
        panic_in_write: bool,
        panic_in_flush: bool,
        panic_on_stock_flush: bool,
    }
    impl Write for PanickingWriter {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if std::mem::take(&mut self.panic_in_write) {
                assert!(std::panic::catch_unwind(|| panic!("{PANIC_CANARY}")).is_err());
            }
            self.inner.write(bytes)
        }
        fn flush(&mut self) -> io::Result<()> {
            if std::mem::take(&mut self.panic_in_flush) {
                assert!(std::panic::catch_unwind(|| panic!("{PANIC_CANARY}")).is_err());
            }
            assert!(
                !self.panic_on_stock_flush,
                "panic append accessed the ordinary writer"
            );
            self.inner.flush()
        }
    }
    {
        let mut sinks = state.sinks.lock().unwrap();
        let file = sinks.file.as_mut().unwrap();
        let inner = std::mem::replace(&mut file.writer, Box::new(io::sink()));
        file.writer = Box::new(PanickingWriter {
            inner,
            panic_in_write: mode == "write",
            panic_in_flush: matches!(mode.as_str(), "flush" | "shutdown"),
            panic_on_stock_flush: mode == "panic-flush",
        });
    }
    event(Level::INFO, Component::App, "Complete ordinary line.", None);
    match mode.as_str() {
        "flush" => SinkWriter(state.sinks.clone()).flush().unwrap(),
        "panic-flush" => {
            deliberate();
            // Remove the instrumented ordinary writer before legitimate shutdown.
            state.sinks.lock().unwrap().file = None;
        }
        "reentrant-hook" => {
            let _entered = ThreadGuard::enter(&IN_PANIC).unwrap();
            deliberate();
        }
        _ => {}
    }
    drop(guard);
    let lines = records(&daily_text(&dir));
    let expected = if mode == "panic-flush" {
        vec!["Complete ordinary line.", "ion panicked."]
    } else {
        vec!["Complete ordinary line."]
    };
    assert_eq!(
        lines
            .iter()
            .map(|entry| entry["message"].as_str().unwrap())
            .collect::<Vec<_>>(),
        expected
    );
}

fn suppress_abort_dialogs() {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Diagnostics::Debug::{
            GetErrorMode, SetErrorMode, SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX,
        };
        // This only changes the disposable child process.
        unsafe { SetErrorMode(GetErrorMode() | SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX) };
    }
    #[cfg(unix)]
    {
        let limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // The fixture runs in a disposable child with an isolated cwd.
        assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_CORE, &limit) }, 0);
    }
}

#[test]
fn panic_reopen_failure_with_broken_stderr_keeps_unwinding_and_logs_to_stdout() {
    let temp = TempDir::new("fr13-broken-stderr");
    let output = run_child_with_stderr(
        "logging::tests::panic_child",
        "broken-stderr",
        temp.path(),
        true,
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("fixture reached panic"), "{stdout}");
    assert!(output.status.success(), "child aborted: {stdout}");
    assert!(stdout.contains("test result: ok. 1 passed"), "{stdout}");
    assert!(stdout.contains("original panic was caught"), "{stdout}");
    for forbidden in ["panic-token-canary", "prompt-canary", "Authorization"] {
        assert!(!stdout.contains(forbidden), "{stdout}");
    }
    let entries = records(
        &stdout
            .lines()
            .filter(|line| line.starts_with('{'))
            .collect::<Vec<_>>()
            .join("\n"),
    );
    assert_eq!(entries.len(), 2);
    let entry = &entries[1];
    assert_eq!(
        entry,
        &json!({
            "ts": entry["ts"], "level": "ERROR", "component": "system", "message": "ion panicked.",
            "fields": {"panic_message": "[redacted]", "location": entry["fields"]["location"]},
        })
    );
}

fn broken_stderr_panic_fixture(dir: &Path) {
    suppress_abort_dialogs();
    let deadline = Instant::now() + Duration::from_secs(60);
    while !dir.join("stderr-closed").is_file() {
        assert!(Instant::now() < deadline, "stderr pipe was not closed");
        std::thread::sleep(Duration::from_millis(20));
    }
    // A child another test starts at this moment holds a copy of the pipe until
    // it runs its own program.
    while io::stderr().write_all(b"stderr pipe probe").is_ok() {
        assert!(Instant::now() < deadline, "stderr stayed open");
        std::thread::sleep(Duration::from_millis(20));
    }
    let logs = dir.join("logs");
    fs::create_dir(&logs).unwrap();
    let _guard = init(LogOptions {
        dir: logs.clone(),
        stdout: true,
        level: Level::INFO,
    })
    .unwrap();
    assert!(file_log());
    event(Level::INFO, Component::App, "Prior ordinary line.", None);
    let state = STATE.get().unwrap();
    {
        let mut sinks = state.sinks.lock().unwrap();
        let file = sinks.file.as_mut().unwrap();
        let tomorrow = file.opened_on.succ_opt().unwrap();
        file.utc_day = Box::new(move || tomorrow);
        // Close the original descriptor so Windows can move the directory.
        file.writer = Box::new(io::sink());
    }
    let retired = dir.join("retired");
    fs::rename(&logs, &retired).unwrap();
    fs::write(&logs, b"not a directory").unwrap();
    println!("fixture reached panic");

    let outcome = std::panic::catch_unwind(|| panic!("{PANIC_CANARY}"));
    assert!(outcome.is_err());
    assert!(!file_log());
    assert_eq!(fs::read(logs).unwrap(), b"not a directory");
    let entries = daily_files(&retired)
        .into_iter()
        .flat_map(|path| records(&fs::read_to_string(path).unwrap()))
        .collect::<Vec<_>>();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["message"], "Prior ordinary line.");
    println!("original panic was caught");
}

#[test]
fn caught_panic_preserves_the_same_day_ordinary_writer() {
    let temp = TempDir::new("fr13-panic-same-day");
    let output = run_child("logging::tests::panic_child", "same-day", temp.path());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.success(), "{stdout}\n{stderr}");
    assert!(stdout.contains("test result: ok. 1 passed"), "{stdout}");
    for forbidden in ["panic-token-canary", "prompt-canary", "Authorization"] {
        assert!(!stderr.contains(forbidden), "{stderr}");
    }
}

fn same_day_panic_fixture(dir: &Path) {
    use std::sync::atomic::{AtomicUsize, Ordering};

    static ORDINARY_OPENS: AtomicUsize = AtomicUsize::new(0);
    fn open_counted(dir: &Path, day: NaiveDate) -> io::Result<Box<dyn Write + Send>> {
        ORDINARY_OPENS.fetch_add(1, Ordering::Relaxed);
        open_for_date(dir, day)
    }

    let day = NaiveDate::from_ymd_opt(2030, 5, 14).unwrap();
    let now = day.and_hms_opt(12, 0, 0).unwrap().and_utc();
    let sinks = Arc::new(Mutex::new(Sinks::new_with_day(
        dir,
        None,
        move || day,
        open_counted,
    )));
    let _guard = LogGuard {
        sinks: sinks.clone(),
    };
    assert!(STATE
        .set(LogState {
            dir: dir.to_path_buf(),
            sinks: sinks.clone()
        })
        .is_ok());
    tracing::subscriber::set_global_default(subscriber(Level::INFO, sinks, move || now)).unwrap();
    // Exercise a real caught panic with the same injected clock for file and
    // record, including when this isolated test runs across real UTC midnight.
    std::panic::set_hook(Box::new(move |info| {
        if let (Some(_entered), Some(state)) = (panic_guard(), STATE.get()) {
            let location = info
                .location()
                .map(|loc| (loc.file(), loc.line(), loc.column()));
            let _ = append_panic_with(&PanicRecord::general(location), state, now, open_panic_file);
        }
    }));

    event(
        Level::INFO,
        Component::App,
        "Ordinary line before panic.",
        None,
    );
    assert!(std::panic::catch_unwind(|| panic!("{PANIC_CANARY}")).is_err());
    assert!(file_log());
    event(
        Level::INFO,
        Component::App,
        "Ordinary line after panic.",
        None,
    );
    assert!(file_log());
    assert_eq!(ORDINARY_OPENS.load(Ordering::Relaxed), 1);
    let target = daily_path(dir, day);
    assert_eq!(daily_files(dir), std::slice::from_ref(&target));
    let content = fs::read_to_string(target).unwrap();
    assert!(content.ends_with('\n'));
    let entries = records(&content);
    assert_eq!(
        entries
            .iter()
            .map(|entry| entry["message"].as_str().unwrap())
            .collect::<Vec<_>>(),
        [
            "Ordinary line before panic.",
            "ion panicked.",
            "Ordinary line after panic.",
        ]
    );
    assert_eq!(entries[1]["fields"]["panic_message"], "[redacted]");
    let stamp = now.to_rfc3339();
    assert!(entries
        .iter()
        .all(|entry| entry["ts"].as_str() == Some(stamp.as_str())));
}

pub(crate) fn test_logs(dir: &Path) -> tracing::subscriber::DefaultGuard {
    let sinks = Arc::new(Mutex::new(Sinks::new(dir, None)));
    tracing::subscriber::set_default(subscriber(Level::INFO, sinks, Utc::now))
}

pub(crate) fn test_events(dir: &Path) -> Vec<Value> {
    daily_files(dir)
        .into_iter()
        .flat_map(|path| records(&fs::read_to_string(path).unwrap()))
        .collect()
}

#[test]
fn diagnostic_keeps_its_protocol_and_creates_no_log_directory() {
    let dir = TempDir::new("fr13-startup-diagnostic");
    let output = run_child("logging::tests::startup_child", "diagnostic", dir.path());
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stderr.is_empty());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let json = stdout.lines().find(|line| line.starts_with('{')).unwrap();
    assert_eq!(
        records(json),
        [json!({
            "protocol": 1, "revision": "cd959bae99ff4bed22bef2604f45241c09bbb8c8",
            "status": "unavailable", "reason": "arguments",
        })]
    );
    assert_eq!(
        stdout.lines().filter(|line| line.starts_with('{')).count(),
        1
    );
    assert!(!dir.path().join("com.ion-llm.app").exists());
    assert!(!dir.path().join("Library").exists());
}

#[test]
fn launcher_finish_persists_its_mapped_exit_before_the_process_exits() {
    let dir = TempDir::new("fr13-startup-launcher");
    let output = run_child(
        "logging::tests::startup_child",
        "launcher-finish",
        dir.path(),
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(String::from_utf8(output.stdout)
        .unwrap()
        .contains("log guard closed"));
    let entries = test_events(dir.path());
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0]["message"], "Engine exited.");
    assert_eq!(entries[0]["fields"]["exit_code"], 23);
    assert_eq!(entries[1]["message"], "Launcher exited.");
    assert_eq!(entries[1]["fields"]["exit_code"], 1);
}

#[test]
fn startup_child() {
    let Some((mode, dir)) = child_params() else {
        return;
    };
    if mode == "diagnostic" {
        let result = crate::launcher::startup(&crate::Extensions::none(), || {
            crate::engine::draft_vocab::dispatch_args(&["--ion-llm-draft-vocab-check-v1".into()])
        });
        if let Err(code) = result {
            std::process::exit(code);
        }
        panic!("diagnostic unexpectedly continued to desktop");
    }
    assert_eq!(mode, "launcher-finish");
    let guard = init(LogOptions {
        dir: dir.clone(),
        stdout: false,
        level: Level::INFO,
    })
    .unwrap();
    engine_exit(Component::Launcher, Some(1), Some(23), None);
    let code = crate::launcher::finish_launcher(1, Some(guard));
    assert!(!file_log());
    let records = test_events(&dir);
    assert_eq!(records.len(), 2);
    assert_eq!(records[1]["message"], "Launcher exited.");
    println!("log guard closed");
    std::process::exit(code);
}

#[cfg(unix)]
#[test]
fn log_files_are_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let today = Utc::now().date_naive();
    // The daily file the appender creates is owner-only.
    let created = TempDir::new("log-mode-created");
    drop(open_daily_appender(created.path(), today).unwrap());
    assert_eq!(mode(&daily_path(created.path(), today)), 0o600);
    // An existing readable daily file is tightened when ion opens it.
    let existing = TempDir::new("log-mode-existing");
    let path = daily_path(existing.path(), today);
    fs::write(&path, b"").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    drop(open_daily_appender(existing.path(), today).unwrap());
    assert_eq!(mode(&path), 0o600);
    // A file a panic record creates is owner-only too.
    let panic = TempDir::new("log-mode-panic");
    let path = daily_path(panic.path(), today);
    drop(open_panic_target(&path, true).unwrap());
    assert_eq!(mode(&path), 0o600);
    // ion creates the day's file owner-only itself, before the appender opens it.
    let early = TempDir::new("log-mode-early");
    let path = daily_path(early.path(), today);
    assert!(create_private_daily(early.path(), &path));
    assert_eq!(mode(&path), 0o600);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(
        !create_private_daily(early.path(), &path),
        "an existing file is not recreated"
    );
    assert_eq!(mode(&path), 0o600, "but it is tightened");
    // Earlier days' logs an older ion left readable are tightened when the logs
    // open; other files and links are left alone.
    let older = TempDir::new("log-mode-older");
    let earlier: Vec<_> = (1..=3)
        .map(|days| daily_path(older.path(), today - chrono::Days::new(days)))
        .collect();
    let outside = TempDir::new("log-mode-outside");
    let target = outside.path().join("target.jsonl");
    for path in earlier
        .iter()
        .chain([&older.path().join("notes.jsonl"), &target])
    {
        fs::write(path, b"old").unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o644)).unwrap();
    }
    let link = daily_path(older.path(), today - chrono::Days::new(4));
    std::os::unix::fs::symlink(&target, &link).unwrap();
    drop(open_daily_appender(older.path(), today).unwrap());
    for path in &earlier {
        assert_eq!(mode(path), 0o600, "{}", path.display());
    }
    assert_eq!(mode(&older.path().join("notes.jsonl")), 0o644);
    assert_eq!(mode(&target), 0o644, "a link is not followed");
}

#[test]
fn opening_the_daily_log_keeps_the_appenders_retention() {
    // The appender keeps MAX_LOG_FILES files when it creates the day's file;
    // ion creating that file first must not keep one fewer.
    // The appender reads its own clock: an attempt that crosses UTC midnight
    // may open the next day's file, so it is repeated.
    for _ in 0..3 {
        let dir = TempDir::new("log-retention");
        let today = Utc::now().date_naive();
        for days in (1..=20).rev() {
            fs::write(
                daily_path(dir.path(), today - chrono::Days::new(days)),
                b"old",
            )
            .unwrap();
        }
        drop(open_daily_appender(dir.path(), today).unwrap());
        if Utc::now().date_naive() != today {
            continue;
        }
        assert_eq!(daily_files(dir.path()).len(), MAX_LOG_FILES);
        assert!(daily_path(dir.path(), today).is_file());
        return;
    }
    panic!("the UTC day changed during every attempt");
}
