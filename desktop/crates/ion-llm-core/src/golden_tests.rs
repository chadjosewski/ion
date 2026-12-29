//! Golden characterisation of the desktop's wire values: every event payload,
//! every `StartStatus` and `DownloadOutcome` variant, a `check_launch`
//! answer and the stale-stop error envelope. Each value is compared with its
//! pretty golden through `serde_json::Value`, and byte for byte with its
//! `.min.json` sibling, which pins field order. The goldens are shared with
//! the frontend's type checks. Each event also goes through `IonEvent` and
//! an `EventSink`, which must keep its name and its payload's bytes.

use serde::Serialize;
use serde_json::{json, Value};

use crate::commands::models::{
    download_cancelled_payload, download_started_payload, DownloadErrorEvent, DownloadFinished,
    DownloadKind, DownloadOutcome, DownloadProgress, DownloadSnapshot, DownloadStage,
    OfferedPicture, PictureOffer, PictureState, WholeRepoPlan,
};
use crate::commands::server::{
    stop_server, ExitEvent, LaunchCheck, LogEvent, ServerConfig, StartStatus,
};
use crate::commands::server_log::{self, LogBuffer, LogCleared};
use crate::engine::advanced::AdvancedOptions;
use crate::events::{IonEvent, RecordingSink};
use crate::launch_policy::{
    Action, ConfigFile, Decision, EnvAction, Finding, LaunchRecord, Provenance, RecordedArgs,
    RecordedEnv, RecordedPreset, StopReason, WorkingTable, LIMIT_UNMEASURED,
};
use crate::state::{
    AppState, ReadinessCheck, ReadinessGap, ServerHandle, ServerPhase, ServerState,
};
use crate::{Extensions, IonError};

/// A golden file's text. Every golden is read through this one path prefix.
macro_rules! golden {
    ($name:literal) => {
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../golden/events/",
            $name
        ))
    };
}

/// The event inventory, read through the same `/../../golden/` prefix.
const EVENT_INVENTORY: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../golden/event-inventory.json"
));

/// `value` serializes to the pretty golden's value and, byte for byte, to
/// the one-line golden followed by a single LF.
fn check<T: Serialize>(value: &T, pretty: &str, min: &str) {
    let expected: Value = serde_json::from_str(pretty).unwrap();
    assert_eq!(serde_json::to_value(value).unwrap(), expected);
    assert_eq!(format!("{}\n", serde_json::to_string(value).unwrap()), min);
}

fn config_plain() -> ServerConfig {
    ServerConfig {
        preset_id: None,
        model_path: "/models/example.gguf".into(),
        host: "127.0.0.1".into(),
        port: 8080,
        ctx_size: Some(4096),
        n_gpu_layers: None,
        threads: Some(4),
        extra_args: None,
        advanced: None,
        extensions: Default::default(),
    }
}

fn config_preset() -> ServerConfig {
    ServerConfig {
        preset_id: Some("preset-1".into()),
        model_path: "/models/example.gguf".into(),
        host: "127.0.0.1".into(),
        port: 8080,
        ctx_size: None,
        n_gpu_layers: Some(99),
        threads: None,
        extra_args: Some("--example-flag".into()),
        advanced: Some(Box::new(AdvancedOptions {
            batch_size: Some(512),
            flash_attention: Some("on".into()),
            temperature: Some(0.5),
            stop_strings: Some(vec!["END".into()]),
            kv_unified: Some(true),
            tensor_split: Some(vec![0.5, 0.5]),
            ..AdvancedOptions::default()
        })),
        extensions: [("example.policy".to_string(), json!({ "level": 2 }))].into(),
    }
}

fn launch_plain() -> LaunchRecord {
    let mut launch_args =
        RecordedArgs::new(Provenance::Launch, vec!["--ctx-size".into(), "4096".into()]);
    launch_args.note = Some("Example note.".into());
    LaunchRecord {
        preset: None,
        engine: "llamacpp".into(),
        program: "/engines/llama-server".into(),
        program_source: Some("Settings".into()),
        args: vec![
            RecordedArgs::new(
                Provenance::Ion,
                vec!["--model".into(), "/models/example.gguf".into()],
            ),
            launch_args,
        ],
        env: vec![RecordedEnv::new(
            "EXAMPLE_VAR",
            EnvAction::Set,
            Some("[redacted]".into()),
        )],
        config_files: vec![ConfigFile::new("/models/config.ini", false)],
    }
}

fn launch_preset() -> LaunchRecord {
    LaunchRecord {
        preset: Some(RecordedPreset {
            id: "preset-1".into(),
            name: "Example preset".into(),
            fields: vec!["model_path".into(), "n_gpu_layers".into()],
        }),
        engine: "llamacpp".into(),
        program: "/engines/llama-server".into(),
        program_source: None,
        args: vec![RecordedArgs::new(
            Provenance::Settings,
            vec!["--n-gpu-layers".into(), "99".into()],
        )],
        env: vec![RecordedEnv::new(
            "EXAMPLE_REMOVED",
            EnvAction::Removed,
            None,
        )],
        config_files: vec![],
    }
}

fn stop_reason() -> StopReason {
    let mut reason = StopReason::new("Example stop.")
        .with_finding(
            Finding::new("engine", "Example finding.")
                .with_value("example")
                .with_provenance(Provenance::Extension),
        )
        .with_working(WorkingTable::new("Example table").row("Used", "1 GiB"));
    reason.source = Some("example-extension".into());
    reason
}

fn server_state(phase: ServerPhase) -> ServerState {
    ServerState {
        id: 3,
        phase,
        config: Some(config_plain()),
        pid: Some(4242),
        stop_error: None,
        launch: Some(launch_plain()),
        stop_reason: None,
        readiness: None,
    }
}

#[test]
fn server_log_with_a_null_id() {
    let event = LogEvent {
        id: None,
        stream: "stdout".into(),
        message: "[ion] preparing launch".into(),
        seq: 1,
        server_id: 3,
    };
    check(
        &event,
        golden!("server-log.id-null.json"),
        golden!("server-log.id-null.min.json"),
    );
}

#[test]
fn server_log_with_a_numbered_id() {
    let event = LogEvent {
        id: Some(3),
        stream: "stderr".into(),
        message: "example engine line".into(),
        seq: 42,
        server_id: 3,
    };
    check(
        &event,
        golden!("server-log.id-number.json"),
        golden!("server-log.id-number.min.json"),
    );
}

/// One element of the `server_log` backlog: a line kept by the log buffer,
/// read back through the command itself, with its number and `server_id`.
#[tokio::test]
async fn a_server_log_backlog_element_is_its_golden() {
    let (_root_dir, root) = crate::paths::root_tests::temp_root("a_server_log_backlog_element");
    let state = AppState::with_data_root(Extensions::none(), root);
    server_log::push(
        &state.log,
        &RecordingSink::default(),
        LogEvent {
            id: Some(3),
            stream: "stderr".into(),
            message: "example engine line".into(),
            seq: 0,
            server_id: 3,
        },
    );
    let backlog = server_log::server_log(state).await.unwrap();
    assert_eq!(backlog.len(), 1);
    check(
        &backlog[0],
        golden!("server-log.backlog-element.json"),
        golden!("server-log.backlog-element.min.json"),
    );
}

#[test]
fn server_log_cleared() {
    check(
        &LogCleared { through: 42 },
        golden!("server-log-cleared.json"),
        golden!("server-log-cleared.min.json"),
    );
}

#[test]
fn server_started_with_a_launch_and_no_stop_reason() {
    check(
        &server_state(ServerPhase::Starting),
        golden!("server-started.json"),
        golden!("server-started.min.json"),
    );
}

#[test]
fn server_ready_with_a_preset_and_extension_values() {
    let state = ServerState {
        config: Some(config_preset()),
        launch: Some(launch_preset()),
        ..server_state(ServerPhase::Ready)
    };
    check(
        &state,
        golden!("server-ready.json"),
        golden!("server-ready.min.json"),
    );
}

/// A starting server whose readiness checks ended at their deadline.
fn server_readiness_unknown() -> ServerState {
    ServerState {
        readiness: Some(ReadinessCheck {
            attempt: 1,
            unknown: Some(ReadinessGap::Deadline),
        }),
        ..server_state(ServerPhase::Starting)
    }
}

#[test]
fn server_readiness_unknown_after_the_deadline() {
    check(
        &server_readiness_unknown(),
        golden!("server-readiness.json"),
        golden!("server-readiness.min.json"),
    );
}

#[test]
fn server_stopping_with_a_launch_and_a_stop_reason() {
    let state = ServerState {
        stop_error: Some("Example stop error.".into()),
        stop_reason: Some(stop_reason()),
        ..server_state(ServerPhase::Stopping)
    };
    check(
        &state,
        golden!("server-stopping.json"),
        golden!("server-stopping.min.json"),
    );
}

#[test]
fn server_state_stopped_without_a_launch_or_a_stop_reason() {
    let state = ServerState {
        id: 3,
        phase: ServerPhase::Stopped,
        config: None,
        pid: None,
        stop_error: None,
        launch: None,
        stop_reason: None,
        readiness: None,
    };
    check(
        &state,
        golden!("server-state.stopped.json"),
        golden!("server-state.stopped.min.json"),
    );
}

#[test]
fn server_exited_without_a_stop_reason() {
    let event = ExitEvent {
        id: 3,
        code: Some(1),
        signal: None,
        message: "exited with code 1".into(),
        stop_reason: None,
    };
    check(
        &event,
        golden!("server-exited.json"),
        golden!("server-exited.min.json"),
    );
}

#[test]
fn server_exited_with_a_stop_reason() {
    let event = ExitEvent {
        id: 3,
        code: None,
        signal: None,
        message: "stopped by a launch policy".into(),
        stop_reason: Some(
            StopReason::new("Example immediate stop.")
                .immediate()
                .with_finding(
                    Finding::new("ctx_size", "Example finding.")
                        .with_value("8192")
                        .with_provenance(Provenance::IonDefault),
                ),
        ),
    };
    check(
        &event,
        golden!("server-exited.stop-reason.json"),
        golden!("server-exited.stop-reason.min.json"),
    );
}

#[test]
fn download_started() {
    check(
        &download_started_payload(Some("request-1"), "example/repo", 2, 4096),
        golden!("download-started.json"),
        golden!("download-started.min.json"),
    );
}

#[test]
fn download_progress() {
    let event = DownloadProgress {
        request_id: Some("request-1".into()),
        repo_id: "example/repo".into(),
        current_file: "example-Q4_K_M.gguf".into(),
        file_index: 1,
        total_files: 2,
        bytes_done: 1024,
        bytes_total: 2048,
        overall_bytes_done: 1024,
        overall_bytes_total: 4096,
    };
    check(
        &event,
        golden!("download-progress.json"),
        golden!("download-progress.min.json"),
    );
}

#[test]
fn download_finished() {
    let event = DownloadFinished {
        request_id: None,
        repo_id: "example/repo".into(),
        local_path: "/models/example__repo".into(),
        already_present: false,
        note: None,
        picture_file: None,
    };
    check(
        &event,
        golden!("download-finished.json"),
        golden!("download-finished.min.json"),
    );
}

#[test]
fn download_error() {
    let event = DownloadErrorEvent {
        request_id: Some("request-1".into()),
        repo_id: "example/repo".into(),
        message: "Example failure. Retry the download.".into(),
    };
    check(
        &event,
        golden!("download-error.json"),
        golden!("download-error.min.json"),
    );
}

#[test]
fn download_cancelled() {
    check(
        &download_cancelled_payload("example/repo", Some("request-1")),
        golden!("download-cancelled.json"),
        golden!("download-cancelled.min.json"),
    );
}

fn download_snapshot() -> DownloadSnapshot {
    DownloadSnapshot {
        request_id: Some("request-1".into()),
        repo_id: "example/repo".into(),
        kind: DownloadKind::Quant,
        stage: DownloadStage::Transferring,
        current_file: "example-Q4_K_M.gguf".into(),
        file_index: 1,
        total_files: 2,
        bytes_done: 1024,
        bytes_total: 2048,
        overall_bytes_done: 1024,
        overall_bytes_total: 4096,
        cancel_requested: false,
    }
}

/// `get_download_state`'s answer while a download runs.
#[test]
fn download_state() {
    check(
        &download_snapshot(),
        golden!("download-state.json"),
        golden!("download-state.min.json"),
    );
}

#[test]
fn start_status_started() {
    check(
        &StartStatus::Started { server_id: 3 },
        golden!("start-status.started.json"),
        golden!("start-status.started.min.json"),
    );
}

#[test]
fn start_status_confirm_nonloopback() {
    check(
        &StartStatus::ConfirmNonloopback,
        golden!("start-status.confirm-nonloopback.json"),
        golden!("start-status.confirm-nonloopback.min.json"),
    );
}

#[test]
fn start_status_refused() {
    let mut decision = Decision::refuse("Example refusal.")
        .with_finding(
            Finding::new("ctx_size", "Example finding.")
                .with_value("4096")
                .with_provenance(Provenance::Launch)
                .with_limit(LIMIT_UNMEASURED),
        )
        .with_action(Action::new("Use 2048").set("ctx_size", json!(2048)))
        .with_working(WorkingTable::new("Example table").row("Needed", "2 GiB"));
    decision.source = Some("example-extension".into());
    check(
        &StartStatus::Refused { decision },
        golden!("start-status.refused.json"),
        golden!("start-status.refused.min.json"),
    );
}

#[test]
fn start_status_refused_without_a_source() {
    let decision = Decision::refuse("Example transient refusal.").transient();
    check(
        &StartStatus::Refused { decision },
        golden!("start-status.refused.minimal.json"),
        golden!("start-status.refused.minimal.min.json"),
    );
}

#[test]
fn check_launch_admitted_and_watched() {
    let check_result = LaunchCheck {
        decision: Decision::admit_watched("Example watched admission."),
        applied: vec![],
        launch: None,
        question: None,
        question_answered: false,
        open: Default::default(),
    };
    check(
        &check_result,
        golden!("check-launch.admit-watched.json"),
        golden!("check-launch.admit-watched.min.json"),
    );
}

fn options_question() -> crate::option_guard::OptionsQuestion {
    crate::option_guard::OptionsQuestion {
        network: true,
        host: "0.0.0.0".into(),
        options: vec![crate::engine::risky_options::TurnedOn {
            option: "--tools".into(),
            value: Some("get_info".into()),
            place: "Extra arguments in Settings".into(),
            allows: "Example sentence.".into(),
        }],
    }
}

#[test]
fn start_status_confirm_options() {
    check(
        &StartStatus::ConfirmOptions(options_question()),
        golden!("start-status.confirm-options.json"),
        golden!("start-status.confirm-options.min.json"),
    );
}

#[test]
fn check_launch_with_a_question() {
    let check_result = LaunchCheck {
        decision: Decision::admit(),
        applied: vec![],
        launch: None,
        question: Some(options_question()),
        question_answered: true,
        open: ["--tools=get_info".to_string()].into(),
    };
    check(
        &check_result,
        golden!("check-launch.question.json"),
        golden!("check-launch.question.min.json"),
    );
}

#[test]
fn download_outcome_finished() {
    let outcome = DownloadOutcome::Finished {
        local_path: "/models/example__repo".into(),
        already_present: true,
        note: None,
        picture_file: None,
    };
    check(
        &outcome,
        golden!("download-outcome.finished.json"),
        golden!("download-outcome.finished.min.json"),
    );
}

fn whole_repo_plan() -> WholeRepoPlan {
    WholeRepoPlan {
        total_files: 3,
        total_bytes: 8192,
        revision: "0123456789abcdef0123456789abcdef01234567".into(),
        plan_id: "89abcdef0123456789abcdef0123456789abcdef".into(),
    }
}

#[test]
fn download_outcome_confirm_all() {
    let outcome = DownloadOutcome::ConfirmAll {
        plan: whole_repo_plan(),
        changed: false,
    };
    check(
        &outcome,
        golden!("download-outcome.confirm-all.json"),
        golden!("download-outcome.confirm-all.min.json"),
    );
}

#[test]
fn download_outcome_confirm_all_changed() {
    let outcome = DownloadOutcome::ConfirmAll {
        plan: whole_repo_plan(),
        changed: true,
    };
    check(
        &outcome,
        golden!("download-outcome.confirm-all.changed.json"),
        golden!("download-outcome.confirm-all.changed.min.json"),
    );
}

#[test]
fn download_outcome_cancelled() {
    check(
        &DownloadOutcome::Cancelled { note: None },
        golden!("download-outcome.cancelled.json"),
        golden!("download-outcome.cancelled.min.json"),
    );
}

#[test]
fn download_outcome_choose_picture() {
    let file =
        |path: &str, size_bytes, bytes_left, precision: Option<&str>, state| OfferedPicture {
            path: path.into(),
            size_bytes,
            bytes_left,
            precision: precision.map(str::to_owned),
            state,
        };
    let outcome = DownloadOutcome::ChoosePicture {
        offer: PictureOffer {
            files: vec![
                file(
                    "mmproj-F16.gguf",
                    4096,
                    1024,
                    Some("F16"),
                    PictureState::New,
                ),
                file("vision/mmproj.gguf", 8192, 8192, None, PictureState::Older),
            ],
            chosen: Some("mmproj-F16.gguf".into()),
            model_bytes: 8192,
            installed: false,
            plan_id: "89abcdef0123456789abcdef0123456789abcdef".into(),
        },
        changed: true,
    };
    check(
        &outcome,
        golden!("download-outcome.choose-picture.json"),
        golden!("download-outcome.choose-picture.min.json"),
    );
}

#[test]
fn download_outcome_with_a_picture_file() {
    check(
        &DownloadOutcome::Finished {
            local_path: "/models/example__repo".into(),
            already_present: false,
            note: None,
            picture_file: Some("mmproj-F16.gguf".into()),
        },
        golden!("download-outcome.finished.picture.json"),
        golden!("download-outcome.finished.picture.min.json"),
    );
    check(
        &DownloadOutcome::Cancelled {
            note: Some("Example note.".into()),
        },
        golden!("download-outcome.cancelled.picture.json"),
        golden!("download-outcome.cancelled.picture.min.json"),
    );
}

/// Every `IonEvent` variant, in the inventory's order: its name is the
/// inventory's event name, and its bytes are its payload's golden.
#[test]
fn every_event_has_its_inventory_name_and_its_payload_bytes() {
    let events = [
        (
            IonEvent::ServerLog(LogEvent {
                id: None,
                stream: "stdout".into(),
                message: "[ion] preparing launch".into(),
                seq: 1,
                server_id: 3,
            }),
            golden!("server-log.id-null.min.json"),
        ),
        (
            IonEvent::ServerLogCleared(LogCleared { through: 42 }),
            golden!("server-log-cleared.min.json"),
        ),
        (
            IonEvent::ServerStarted(server_state(ServerPhase::Starting)),
            golden!("server-started.min.json"),
        ),
        (
            IonEvent::ServerReady(ServerState {
                config: Some(config_preset()),
                launch: Some(launch_preset()),
                ..server_state(ServerPhase::Ready)
            }),
            golden!("server-ready.min.json"),
        ),
        (
            IonEvent::ServerReadiness(server_readiness_unknown()),
            golden!("server-readiness.min.json"),
        ),
        (
            IonEvent::ServerStopping(ServerState {
                stop_error: Some("Example stop error.".into()),
                stop_reason: Some(stop_reason()),
                ..server_state(ServerPhase::Stopping)
            }),
            golden!("server-stopping.min.json"),
        ),
        (
            IonEvent::ServerExited(ExitEvent {
                id: 3,
                code: Some(1),
                signal: None,
                message: "exited with code 1".into(),
                stop_reason: None,
            }),
            golden!("server-exited.min.json"),
        ),
        (
            IonEvent::DownloadStarted(download_started_payload(
                Some("request-1"),
                "example/repo",
                2,
                4096,
            )),
            golden!("download-started.min.json"),
        ),
        (
            IonEvent::DownloadProgress(DownloadProgress {
                request_id: Some("request-1".into()),
                repo_id: "example/repo".into(),
                current_file: "example-Q4_K_M.gguf".into(),
                file_index: 1,
                total_files: 2,
                bytes_done: 1024,
                bytes_total: 2048,
                overall_bytes_done: 1024,
                overall_bytes_total: 4096,
            }),
            golden!("download-progress.min.json"),
        ),
        (
            IonEvent::DownloadFinished(DownloadFinished {
                request_id: None,
                repo_id: "example/repo".into(),
                local_path: "/models/example__repo".into(),
                already_present: false,
                note: None,
                picture_file: None,
            }),
            golden!("download-finished.min.json"),
        ),
        (
            IonEvent::DownloadError(DownloadErrorEvent {
                request_id: Some("request-1".into()),
                repo_id: "example/repo".into(),
                message: "Example failure. Retry the download.".into(),
            }),
            golden!("download-error.min.json"),
        ),
        (
            IonEvent::DownloadCancelled(download_cancelled_payload(
                "example/repo",
                Some("request-1"),
            )),
            golden!("download-cancelled.min.json"),
        ),
    ];
    let inventory: Value = serde_json::from_str(EVENT_INVENTORY).unwrap();
    let expected: Vec<&str> = inventory["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["event"].as_str().unwrap())
        .collect();
    let names: Vec<&str> = events.iter().map(|(event, _)| event.name()).collect();
    assert_eq!(names, expected);
    for (event, min) in &events {
        assert_eq!(
            format!("{}\n", serde_json::to_string(event).unwrap()),
            *min,
            "{}",
            event.name()
        );
    }
}

/// The one sent event and its bytes, followed by a single LF.
fn only_event(sink: &RecordingSink) -> (&'static str, String) {
    let events = sink.take();
    assert_eq!(events.len(), 1, "one event");
    let event = &events[0];
    (
        event.name(),
        format!("{}\n", serde_json::to_string(event).unwrap()),
    )
}

/// Clearing the kept log sends `server://log-cleared` through the sink.
#[test]
fn a_log_clear_reaches_the_sink_as_its_golden() {
    let log = LogBuffer::default();
    for i in 0..42 {
        log.push(server_log::ion_event(3, &i.to_string()));
    }
    let sink = RecordingSink::default();
    server_log::clear_log(&log, &sink);
    assert_eq!(
        only_event(&sink),
        (
            "server://log-cleared",
            golden!("server-log-cleared.min.json").to_string()
        )
    );
    assert!(log.snapshot().is_empty());
}

/// A `[ion]` preparation note, written before its server exists, is kept in
/// the log, then sent through the sink with `id` null and its start's
/// `server_id`.
#[test]
fn an_ion_note_reaches_the_sink_as_its_golden() {
    let log = LogBuffer::default();
    let sink = RecordingSink::default();
    server_log::push(
        &log,
        &sink,
        LogEvent {
            id: None,
            stream: "stdout".into(),
            message: "[ion] preparing launch".into(),
            seq: 0,
            server_id: 3,
        },
    );
    assert_eq!(
        only_event(&sink),
        (
            "server://log",
            golden!("server-log.id-null.min.json").to_string()
        )
    );
    let kept = log.snapshot();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].seq, 1);
}

/// The envelope `stop_server` returns when its server id is no longer the
/// current server's, built directly with the same constructor and message.
/// The two tests below drive `stop_server` itself to it.
#[test]
fn stale_stop_error_envelope() {
    let error = IonError::not_found(
        "The server changed during the replacement check. Review the current server and try again."
            .into(),
    );
    check(
        &error,
        golden!("error.stale-stop.json"),
        golden!("error.stale-stop.min.json"),
    );
}

/// The bytes of `get_server_state` for `state`.
async fn state_bytes(state: &AppState) -> String {
    serde_json::to_string(&state.server.lock().await.snapshot()).unwrap()
}

/// `stop_server` with an id that is not the running server's answers the
/// stale-stop golden and stops nothing.
#[tokio::test]
async fn a_stale_stop_while_another_server_runs_is_its_golden() {
    let (_root_dir, root) =
        crate::paths::root_tests::temp_root("a_stale_stop_while_another_server_runs");
    let state = AppState::with_data_root(Extensions::none(), root);
    let (kill_tx, mut kill_rx) = tokio::sync::mpsc::unbounded_channel();
    let (_exited_tx, exited) = tokio::sync::watch::channel(false);
    {
        let mut slot = state.server.lock().await;
        let id = slot.allocate_generation();
        slot.record_start(id);
        slot.current = Some(ServerHandle {
            id,
            pid: Some(4242),
            windows_creation_time: None,
            #[cfg(target_os = "linux")]
            process_pin: None,
            config: config_plain(),
            launch: None,
            model_files: Vec::new(),
            phase: ServerPhase::Ready,
            stop_error: None,
            kill_tx: Some(kill_tx),
            stop_requested: false,
            stop_reason: None,
            exited,
            readiness: Default::default(),
        });
    }
    let before = state_bytes(&state).await;
    let sink = std::sync::Arc::new(RecordingSink::default());
    let error = stop_server(state.clone(), sink.clone(), Some(2))
        .await
        .unwrap_err();
    check(
        &error,
        golden!("error.stale-stop.json"),
        golden!("error.stale-stop.min.json"),
    );
    assert!(sink.take().is_empty(), "no server://stopping");
    assert_eq!(
        state_bytes(&state).await,
        before,
        "the running server is untouched"
    );
    assert!(
        matches!(
            kill_rx.try_recv(),
            Err(tokio::sync::mpsc::error::TryRecvError::Empty)
        ),
        "no stop was requested"
    );
}

/// With no server running, `stop_server` with an id answers the stale-stop
/// golden; without one it still succeeds.
#[tokio::test]
async fn a_stale_stop_with_no_server_running_is_its_golden() {
    let (_root_dir, root) =
        crate::paths::root_tests::temp_root("a_stale_stop_with_no_server_running");
    let state = AppState::with_data_root(Extensions::none(), root);
    let before = state_bytes(&state).await;
    let sink = std::sync::Arc::new(RecordingSink::default());
    let error = stop_server(state.clone(), sink.clone(), Some(1))
        .await
        .unwrap_err();
    check(
        &error,
        golden!("error.stale-stop.json"),
        golden!("error.stale-stop.min.json"),
    );
    stop_server(state.clone(), sink.clone(), None)
        .await
        .unwrap();
    assert!(sink.take().is_empty(), "no server://stopping");
    assert_eq!(state_bytes(&state).await, before);
}
