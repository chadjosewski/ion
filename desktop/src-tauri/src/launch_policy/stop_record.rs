//! The policy-stop record: the launch a runtime watch stopped. The launcher
//! refuses that launch until the stop is acknowledged.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::StopReason;
use crate::{HerdError, HerdResult};

/// The record's file name, in Herd's local data folder.
pub(crate) const STOP_RECORD: &str = "policy-stop.json";

/// The error for a record that cannot be read, whatever the cause.
const UNREADABLE: &str = "the policy stop record cannot be read";

/// A launch stopped by policy, as the launcher recorded it. The launcher
/// refuses every launch with this `fingerprint` until the record is
/// acknowledged, which removes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyStop {
    pub version: u8,
    pub fingerprint: String,
    pub preset_id: String,
    pub stopped_at: String,
    pub reason: StopReason,
}

/// Where the record lives.
pub(crate) fn record_path() -> HerdResult<PathBuf> {
    Ok(crate::paths::local_data_dir()?.join(STOP_RECORD))
}

/// The record at `path`, or None when nothing is there. Every other read or
/// parse failure is an error, never None, so an unreadable record still
/// refuses. A link to a missing file is an error too.
pub(crate) fn read_at(path: &Path) -> Result<Option<PolicyStop>, String> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map(Some).map_err(|_| UNREADABLE.to_string()),
        Err(e) if e.kind() == io::ErrorKind::NotFound && nothing_at(path) => Ok(None),
        Err(_) => Err(UNREADABLE.to_string()),
    }
}

/// Whether there is no file, folder or link at `path` itself.
fn nothing_at(path: &Path) -> bool {
    matches!(fs::symlink_metadata(path), Err(e) if e.kind() == io::ErrorKind::NotFound)
}

/// Writes `stop` to `path` as pretty JSON, replacing any earlier record.
pub(crate) fn write_at(path: &Path, stop: &PolicyStop) -> HerdResult<()> {
    let bytes = serde_json::to_vec_pretty(stop)
        .map_err(|e| HerdError::System(format!("policy stop serialization: {e}")))?;
    crate::paths::atomic_write(path, &bytes)
}

/// Removes the record at `path`, readable or not; true when one was there.
pub(crate) fn clear_at(path: &Path) -> HerdResult<bool> {
    match fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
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

/// The fingerprint the launcher latches on: what Herd would start, with the
/// preset's and Settings' extension values (control settings, never keys).
pub(crate) fn launch_fingerprint(
    record: &super::LaunchRecord,
    preset: &super::ExtensionValues,
    settings: &super::ExtensionValues,
) -> String {
    super::fingerprint(&(record, preset, settings))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::models::test_dirs::TempDir;
    use crate::launch_policy::{ExtensionValues, LaunchRecord};

    #[test]
    fn the_latch_fingerprint_covers_extension_values() {
        let (record, none) = (LaunchRecord::default(), ExtensionValues::new());
        let some: ExtensionValues = [("example.policy".to_string(), serde_json::json!({"flavor": "plain"}))].into();
        assert_eq!(launch_fingerprint(&record, &none, &none), launch_fingerprint(&record, &none, &none));
        assert_ne!(launch_fingerprint(&record, &none, &none), launch_fingerprint(&record, &some, &none));
        assert_ne!(launch_fingerprint(&record, &none, &none), launch_fingerprint(&record, &none, &some));
    }

    #[test]
    fn policy_stop_records_round_trip_and_clear() {
        let dir = TempDir::new("policy-stop");
        let path = dir.path().join(STOP_RECORD);
        assert_eq!(read_at(&path), Ok(None));
        let stop = PolicyStop { version: 1, fingerprint: "00ff".into(), preset_id: "p1".into(), stopped_at: "2026-11-13T10:00:00Z".into(), reason: StopReason::new("Example stop.") };
        assert_eq!(serde_json::to_string(&stop).unwrap(), r#"{"version":1,"fingerprint":"00ff","preset_id":"p1","stopped_at":"2026-11-13T10:00:00Z","reason":{"headline":"Example stop.","findings":[],"working":[],"immediate":false}}"#);
        write_at(&path, &stop).unwrap();
        assert_eq!(read_at(&path), Ok(Some(stop)));
        assert!(clear_at(&path).unwrap() && !clear_at(&path).unwrap());
    }
    #[test]
    fn only_the_stopped_launch_or_an_unreadable_record_is_latched() {
        let stop = PolicyStop { version: 1, fingerprint: "00ff".into(), preset_id: "p1".into(), stopped_at: "2026-11-13T10:00:00Z".into(), reason: StopReason::new("Example stop.") };
        assert!(matches!(latch(Ok(Some(stop.clone())), "00ff"), Latch::Stopped(_)));
        assert!(matches!(latch(Ok(Some(stop)), "0100"), Latch::Clear) && matches!(latch(Ok(None), "00ff"), Latch::Clear));
        assert!(matches!(latch(Err("the policy stop record cannot be read".into()), "00ff"), Latch::Unreadable));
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
