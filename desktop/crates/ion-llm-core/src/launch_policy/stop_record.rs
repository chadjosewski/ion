//! The policy-stop record: the launch a runtime watch stopped. The launcher
//! refuses that launch until the stop is acknowledged.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::StopReason;
use crate::{IonError, IonResult};

/// The record's file name, in ion's local data folder.
pub(crate) const STOP_RECORD: &str = "policy-stop.json";

/// The error for a record that cannot be read, whatever the cause.
const UNREADABLE: &str = "the policy stop record cannot be read";

/// The record version this build writes and reads.
pub(crate) const RECORD_VERSION: u8 = 1;

/// A launch stopped by policy, as the launcher recorded it. The launcher
/// refuses every launch with this `fingerprint` until the record is
/// acknowledged, which removes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "StoredPolicyStop")]
#[non_exhaustive]
pub struct PolicyStop {
    /// On-disk schema version; this build reads and writes version 1.
    pub version: u8,
    /// Digest of the effective launch and extension values; the latch identity.
    pub fingerprint: String,
    /// UTC timestamp recorded when the watch stopped the launch.
    pub stopped_at: String,
    /// Validated reason shown to the user.
    pub reason: StopReason,
}

// Accept the removed field in existing version-1 records without exposing or
// writing it. Other unknown fields still make a record unreadable.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredPolicyStop {
    version: u8,
    fingerprint: String,
    stopped_at: String,
    reason: StopReason,
    #[serde(default, rename = "preset_id")]
    _preset_id: Option<String>,
}

impl From<StoredPolicyStop> for PolicyStop {
    fn from(stored: StoredPolicyStop) -> Self {
        Self {
            version: stored.version,
            fingerprint: stored.fingerprint,
            stopped_at: stored.stopped_at,
            reason: stored.reason,
        }
    }
}

/// Where the record lives.
pub(crate) fn record_path(root: &crate::paths::DataRoot) -> IonResult<PathBuf> {
    Ok(root.local_data_dir()?.join(STOP_RECORD))
}

/// The record at `path`, or None when nothing is there. Every other read or
/// parse failure is an error, never None, so an unreadable record still
/// refuses. A link to a missing file is an error too, and so is a record of
/// another version (it may come from a newer build), one whose reason fails
/// validation, or one whose `stopped_at` is not a showable RFC 3339 timestamp,
/// since the launcher writes it into its log.
pub(crate) fn read_at(path: &Path) -> Result<Option<PolicyStop>, String> {
    match fs::read(path) {
        Ok(bytes) => {
            let stop: PolicyStop =
                serde_json::from_slice(&bytes).map_err(|_| UNREADABLE.to_string())?;
            if stop.version != RECORD_VERSION
                || stop.reason.validate().is_err()
                || !stop.stopped_at.chars().all(super::decision::showable)
                || chrono::DateTime::parse_from_rfc3339(&stop.stopped_at).is_err()
            {
                return Err(UNREADABLE.to_string());
            }
            Ok(Some(stop))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound && nothing_at(path) => Ok(None),
        Err(_) => Err(UNREADABLE.to_string()),
    }
}

/// Whether there is no file, folder or link at `path` itself.
fn nothing_at(path: &Path) -> bool {
    matches!(fs::symlink_metadata(path), Err(e) if e.kind() == io::ErrorKind::NotFound)
}

/// Writes `stop` to `path` as pretty JSON, replacing any earlier record.
pub(crate) fn write_at(path: &Path, stop: &PolicyStop) -> IonResult<()> {
    let bytes = serde_json::to_vec_pretty(stop)
        .map_err(|e| IonError::internal(format!("policy stop serialization: {e}")))?;
    crate::paths::atomic_write(path, &bytes)
}

/// Removes the record at `path`, readable or not; true when one was there.
pub(crate) fn clear_at(path: &Path) -> IonResult<bool> {
    match fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(IonError::io(path, e)),
    }
}

/// What the record means for one launch.
pub(crate) enum Latch {
    /// No record stops this launch.
    Clear,
    /// The record stopped this launch.
    Stopped(PolicyStop),
    /// The record cannot be read, so it may have stopped this launch.
    Unreadable,
}

/// The launcher's latch decision for the launch with `fingerprint`, given
/// the record as `read_at` returned it.
pub(crate) fn latch(record: Result<Option<PolicyStop>, String>, fingerprint: &str) -> Latch {
    match record {
        Ok(Some(stop)) if stop.fingerprint == fingerprint => Latch::Stopped(stop),
        Ok(_) => Latch::Clear,
        Err(_) => Latch::Unreadable,
    }
}

/// The fingerprint the launcher latches on: what ion would start, with the
/// preset's and Settings' extension values (control settings, never keys).
/// What keeps every MLX engine from downloading is left out, so a stop
/// recorded before ion did that still stops the launch. The exception is one
/// recorded while ion's own environment held `HF_HUB_OFFLINE`: it counted that
/// variable as inherited, which it no longer is, so the launch can start again.
/// An ion-default group is hashed as the Settings group it is, so recording
/// which Settings values hold ion's defaults, keeping one or restoring one
/// at the same value leaves the fingerprint, and any recorded stop, as it was.
/// ion's limit on the web pages that may read the answers, with the pages
/// Settings names, is left out: a stop recorded before ion passed it, while the
/// engine's `--help` could not be read, or before a page was allowed still
/// stops the launch.
pub(crate) fn launch_fingerprint(
    record: &super::LaunchRecord,
    preset: &super::ExtensionValues,
    settings: &super::ExtensionValues,
) -> String {
    let mut record = record.clone();
    record.preset = None;
    let engine = record.engine.clone();
    (record.env).retain(|var| !crate::engine::mlx_options::stops_downloads(&engine, var));
    record.ion_defaults_as_settings();
    record
        .args
        .retain(|group| !crate::engine::origins::is_limit(group.provenance, &group.words));
    super::fingerprint(&(&record, preset, settings))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::models::test_dirs::TempDir;
    use crate::launch_policy::{ExtensionValues, LaunchRecord, Provenance};

    #[test]
    fn the_latch_fingerprint_covers_extension_values() {
        let (record, none) = (LaunchRecord::default(), ExtensionValues::new());
        let some: ExtensionValues = [(
            "example.policy".to_string(),
            serde_json::json!({"flavor": "plain"}),
        )]
        .into();
        assert_eq!(
            launch_fingerprint(&record, &none, &none),
            launch_fingerprint(&record, &none, &none)
        );
        assert_ne!(
            launch_fingerprint(&record, &none, &none),
            launch_fingerprint(&record, &some, &none)
        );
        assert_ne!(
            launch_fingerprint(&record, &none, &none),
            launch_fingerprint(&record, &none, &some)
        );
    }

    #[test]
    fn a_stop_recorded_before_mlx_started_without_downloads_still_holds() {
        use crate::launch_policy::{EnvAction, RecordedEnv};
        let none = ExtensionValues::new();
        let of = |engine: &str, env: &[(&str, EnvAction)]| LaunchRecord {
            engine: engine.into(),
            env: env
                .iter()
                .map(|(name, action)| RecordedEnv::new(*name, action.clone(), None))
                .collect(),
            ..Default::default()
        };
        use EnvAction::{Inherited, Removed, Set};
        let home = ("HF_HOME", Inherited);
        let before = of("mlx", std::slice::from_ref(&home));
        let recorded = crate::launch_policy::fingerprint(&(&before, &none, &none));
        let ours = [("HF_HUB_OFFLINE", Set), ("MLXLM_USE_MODELSCOPE", Removed)];
        let now = [ours.as_slice(), &[home]].concat();
        assert_eq!(launch_fingerprint(&of("mlx", &now), &none, &none), recorded);
        // Every other variable still counts, and every one of another engine.
        for (engine, env) in [
            ("mlx", ("HF_HOME", Set)),
            ("mlx", ("HF_HUB_OFFLINE", Inherited)),
            ("llamacpp", ours[0].clone()),
            ("llamacpp", ours[1].clone()),
        ] {
            let record = of(engine, &[env]);
            assert_eq!(
                launch_fingerprint(&record, &none, &none),
                crate::launch_policy::fingerprint(&(&record, &none, &none))
            );
        }
    }

    #[test]
    fn an_ion_default_is_fingerprinted_exactly_as_settings() {
        use crate::launch_policy::RecordedArgs;
        let none = ExtensionValues::new();
        let with = |provenance| LaunchRecord {
            args: vec![
                RecordedArgs::new(Provenance::Ion, vec!["--port".into(), "8080".into()]),
                RecordedArgs::new(provenance, vec!["--ctx-size".into(), "8192".into()]),
            ],
            ..Default::default()
        };
        let settings = launch_fingerprint(&with(Provenance::Settings), &none, &none);
        // The fingerprint a stop recorded before the marker existed.
        assert_eq!(
            settings,
            crate::launch_policy::fingerprint(&(&with(Provenance::Settings), &none, &none))
        );
        assert_eq!(
            launch_fingerprint(&with(Provenance::IonDefault), &none, &none),
            settings
        );
        // Every other source still counts.
        for other in [
            Provenance::Launch,
            Provenance::ExtraArgsSettings,
            Provenance::Extension,
        ] {
            assert_ne!(
                launch_fingerprint(&with(other), &none, &none),
                settings,
                "{other:?}"
            );
        }
        let stop = PolicyStop {
            version: 1,
            fingerprint: settings,
            stopped_at: "2026-11-13T10:00:00Z".into(),
            reason: StopReason::new("Example stop."),
        };
        assert!(matches!(
            latch(
                Ok(Some(stop)),
                &launch_fingerprint(&with(Provenance::IonDefault), &none, &none)
            ),
            Latch::Stopped(_)
        ));
    }

    #[test]
    fn a_stop_recorded_before_ion_limited_the_web_pages_still_applies() {
        use crate::launch_policy::RecordedArgs;
        let none = ExtensionValues::new();
        let fingerprint = |args: &[(Provenance, &[&str])]| {
            let args = args
                .iter()
                .map(|(provenance, words)| {
                    RecordedArgs::new(*provenance, words.iter().map(|w| w.to_string()).collect())
                })
                .collect();
            let record = LaunchRecord {
                args,
                ..Default::default()
            };
            launch_fingerprint(&record, &none, &none)
        };
        let port: (Provenance, &[&str]) = (Provenance::Ion, &["--port", "8080"]);
        let before = fingerprint(&[port]);
        for option in ["--cors-origins", "--allowed-origins"] {
            let words = &[option, "http://127.0.0.1:8080"][..];
            for provenance in [Provenance::Ion, Provenance::Settings] {
                assert_eq!(fingerprint(&[port, (provenance, words)]), before);
            }
            // The user's own choice is part of the launch, as every argument is.
            let own = fingerprint(&[port, (Provenance::ExtraArgsSettings, words)]);
            assert_ne!(own, before);
        }
    }

    #[test]
    fn a_stop_record_lands_under_a_fixed_root() {
        let (dir, root) = crate::paths::root_tests::temp_root("root-stop-record");
        let state = crate::AppState::with_data_root(crate::Extensions::none(), root);
        let path = record_path(&state.data_root).unwrap();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let stop = PolicyStop {
            version: 1,
            fingerprint: "00ff".into(),
            stopped_at: "2026-11-13T10:00:00Z".into(),
            reason: StopReason::new("Example stop."),
        };
        write_at(&path, &stop).unwrap();
        assert_eq!(read_at(&path), Ok(Some(stop)));
        assert_eq!(
            crate::paths::root_tests::files(dir.path()),
            ["local/policy-stop.json"]
        );
    }

    #[test]
    fn policy_stop_records_round_trip_and_clear() {
        let dir = TempDir::new("policy-stop");
        let path = dir.path().join(STOP_RECORD);
        assert_eq!(read_at(&path), Ok(None));
        let stop = PolicyStop {
            version: 1,
            fingerprint: "00ff".into(),
            stopped_at: "2026-11-13T10:00:00Z".into(),
            reason: StopReason::new("Example stop."),
        };
        assert_eq!(
            serde_json::to_string(&stop).unwrap(),
            r#"{"version":1,"fingerprint":"00ff","stopped_at":"2026-11-13T10:00:00Z","reason":{"headline":"Example stop.","findings":[],"working":[],"immediate":false}}"#
        );
        write_at(&path, &stop).unwrap();
        assert_eq!(read_at(&path), Ok(Some(stop)));
        assert!(clear_at(&path).unwrap() && !clear_at(&path).unwrap());
    }
    #[test]
    fn legacy_preset_ids_are_read_but_never_written_and_unknown_fields_still_refuse() {
        let dir = TempDir::new("policy-stop-legacy");
        let path = dir.path().join(STOP_RECORD);
        let legacy = serde_json::json!({
            "version": 1, "fingerprint": "00ff", "preset_id": "old-preset",
            "stopped_at": "2026-11-13T10:00:00Z", "reason": { "headline": "Example stop." }
        });
        fs::write(&path, serde_json::to_vec(&legacy).unwrap()).unwrap();
        assert!(matches!(latch(read_at(&path), "00ff"), Latch::Stopped(_)));
        assert!(matches!(latch(read_at(&path), "different"), Latch::Clear));
        let stop = read_at(&path).unwrap().unwrap();
        write_at(&path, &stop).unwrap();
        assert!(!fs::read_to_string(&path).unwrap().contains("preset_id"));
        assert_eq!(read_at(&path).unwrap(), Some(stop));
        let mut unknown = legacy;
        unknown["unexpected"] = true.into();
        fs::write(&path, serde_json::to_vec(&unknown).unwrap()).unwrap();
        assert!(matches!(latch(read_at(&path), "00ff"), Latch::Unreadable));
    }
    #[test]
    fn only_the_stopped_launch_or_an_unreadable_record_is_latched() {
        let stop = PolicyStop {
            version: 1,
            fingerprint: "00ff".into(),
            stopped_at: "2026-11-13T10:00:00Z".into(),
            reason: StopReason::new("Example stop."),
        };
        assert!(matches!(
            latch(Ok(Some(stop.clone())), "00ff"),
            Latch::Stopped(_)
        ));
        assert!(
            matches!(latch(Ok(Some(stop)), "0100"), Latch::Clear)
                && matches!(latch(Ok(None), "00ff"), Latch::Clear)
        );
        assert!(matches!(
            latch(Err("the policy stop record cannot be read".into()), "00ff"),
            Latch::Unreadable
        ));
    }
    #[test]
    fn a_record_of_another_version_or_with_a_bad_reason_is_unreadable() {
        let dir = TempDir::new("policy-stop-invalid");
        let path = dir.path().join(STOP_RECORD);
        let record = |version: u8, reason: &str| {
            format!(
                r#"{{"version":{version},"fingerprint":"00ff","stopped_at":"2026-11-13T10:00:00Z","reason":{reason}}}"#
            )
        };
        // A newer build's record, a reason with no headline, and a headline that would split a log line.
        for text in [
            record(2, r#"{"headline":"Example stop."}"#),
            record(1, "{}"),
            record(1, r#"{"headline":"Example\nstop."}"#),
        ] {
            fs::write(&path, &text).unwrap();
            assert!(read_at(&path).is_err(), "{text}");
            assert!(
                matches!(latch(read_at(&path), "00ff"), Latch::Unreadable),
                "{text}"
            );
        }
        fs::write(&path, record(1, r#"{"headline":"Example stop."}"#)).unwrap();
        assert!(matches!(latch(read_at(&path), "00ff"), Latch::Stopped(_)));
    }
    #[test]
    fn a_record_whose_stop_time_cannot_be_shown_is_unreadable() {
        let dir = TempDir::new("policy-stop-time");
        let path = dir.path().join(STOP_RECORD);
        // A hand edit that would forge a log line, or reverse the rest of it.
        let read: Vec<String> = [
            "2026\n[ion] Engine started; launcher owns its lifetime.",
            "2026-11-13T10:00:00Z\u{202e}",
            "",
            "not a date",
            "2026-99-99T99:99:99Z",
        ]
        .into_iter()
        .filter(|stopped_at| {
            let stop = PolicyStop {
                version: 1,
                fingerprint: "00ff".into(),
                stopped_at: (*stopped_at).into(),
                reason: StopReason::new("Example stop."),
            };
            write_at(&path, &stop).unwrap();
            !matches!(latch(read_at(&path), "00ff"), Latch::Unreadable)
        })
        .map(|stopped_at| format!("{stopped_at:?}"))
        .collect();
        assert!(read.is_empty(), "{read:#?}");
    }
    #[test]
    fn an_unreadable_record_refuses_until_acknowledged() {
        let dir = TempDir::new("policy-stop-bad");
        let path = dir.path().join(STOP_RECORD);
        fs::write(&path, b"{\"version\":1,").unwrap();
        assert!(read_at(&path).is_err(), "never read as absent");
        assert!(clear_at(&path).unwrap());
        assert_eq!(read_at(&path), Ok(None));
    }
    #[cfg(unix)]
    #[test]
    fn a_link_to_a_missing_record_is_unreadable_not_absent() {
        let dir = TempDir::new("policy-stop-link");
        let path = dir.path().join(STOP_RECORD);
        std::os::unix::fs::symlink(dir.path().join("missing.json"), &path).unwrap();
        assert!(read_at(&path).is_err(), "never read as absent");
        assert!(clear_at(&path).unwrap());
        assert_eq!(read_at(&path), Ok(None));
    }
}
