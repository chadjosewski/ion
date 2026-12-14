//! A version-bound vocabulary diagnostic, not model readiness or resource admission.
//! Native code runs only in a separate, contained diagnostic process.
#![cfg_attr(
    not(all(windows, target_arch = "x86_64", target_env = "msvc")),
    allow(dead_code)
)]
use serde::{Deserialize, Serialize};
use std::{ffi::OsString, path::Path};

const REVISION: &str = "cd959bae99ff4bed22bef2604f45241c09bbb8c8";
const CHECK_MODE: &str = "--ion-llm-draft-vocab-check-v1";
const WORKER_MODE: &str = "--ion-llm-draft-vocab-worker-v1";
const OUTPUT_LIMIT: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Reason {
    SimpleVocabMatch,
    SimpleVocabMismatch,
    LibraryIdentity,
    Model,
    Runtime,
    Unsupported,
    Arguments,
    Containment,
    Handshake,
    Deadline,
    OutputLimit,
    Protocol,
    Process,
    Cleanup,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    Compatible,
    Incompatible,
    Unavailable(Reason),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Reply {
    protocol: u8,
    revision: String,
    status: String,
    reason: Reason,
}

impl Outcome {
    fn code(self) -> i32 {
        if matches!(self, Self::Unavailable(_)) {
            2
        } else {
            0
        }
    }

    fn bytes(self) -> Vec<u8> {
        let (status, reason) = match self {
            Self::Compatible => ("compatible", Reason::SimpleVocabMatch),
            Self::Incompatible => ("incompatible", Reason::SimpleVocabMismatch),
            Self::Unavailable(reason) => ("unavailable", reason),
        };
        let mut bytes = serde_json::to_vec(&Reply {
            protocol: 1,
            revision: REVISION.into(),
            status: status.into(),
            reason,
        })
        .expect("fixed diagnostic response");
        bytes.push(b'\n');
        bytes
    }
}

fn decode(stdout: &[u8], stderr: &[u8], code: Option<i32>) -> Outcome {
    if stdout.len() > OUTPUT_LIMIT || stderr.len() > OUTPUT_LIMIT {
        return Outcome::Unavailable(Reason::OutputLimit);
    }
    let bad = Outcome::Unavailable(Reason::Protocol);
    if !stderr.is_empty() {
        return bad;
    }
    let Ok(reply) = serde_json::from_slice::<Reply>(stdout) else {
        return bad;
    };
    if reply.protocol != 1 || reply.revision != REVISION {
        return bad;
    }
    match (reply.status.as_str(), reply.reason, code) {
        ("compatible", Reason::SimpleVocabMatch, Some(0)) => Outcome::Compatible,
        ("incompatible", Reason::SimpleVocabMismatch, Some(0)) => Outcome::Incompatible,
        ("unavailable", Reason::SimpleVocabMatch | Reason::SimpleVocabMismatch, _) => bad,
        ("unavailable", reason, Some(2)) => Outcome::Unavailable(reason),
        _ => bad,
    }
}

enum Mode {
    Check([OsString; 3]),
    Worker([OsString; 3]),
    Invalid,
}

fn mode(args: &[OsString]) -> Option<Mode> {
    let first = args.first()?.to_string_lossy();
    if !first.starts_with("--ion-llm-draft-vocab-") {
        return None;
    }
    if args.len() != 4 {
        return Some(Mode::Invalid);
    }
    let paths = [args[1].clone(), args[2].clone(), args[3].clone()];
    Some(match first.as_ref() {
        CHECK_MODE => Mode::Check(paths),
        WORKER_MODE => Mode::Worker(paths),
        _ => Mode::Invalid,
    })
}

/// Called before launcher or Tauri startup; recognized malformed modes never
/// fall through into an application window or settings access.
pub fn dispatch() -> Option<i32> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    dispatch_args(&args)
}

pub(crate) fn dispatch_args(args: &[OsString]) -> Option<i32> {
    let selected = mode(args)?;
    #[cfg(all(windows, target_arch = "x86_64", target_env = "msvc"))]
    {
        Some(windows::dispatch(selected))
    }
    #[cfg(not(all(windows, target_arch = "x86_64", target_env = "msvc")))]
    {
        use std::io::Write;
        let reason = match selected {
            Mode::Invalid => Reason::Arguments,
            Mode::Check(paths) | Mode::Worker(paths) => {
                let _ = paths;
                Reason::Unsupported
            }
        };
        let outcome = Outcome::Unavailable(reason);
        let _ = std::io::stdout().write_all(&outcome.bytes());
        Some(outcome.code())
    }
}

/// Synchronous and independently bounded. Future async callers must keep this
/// off their executor. A vocabulary match grants no permission to launch.
#[cfg_attr(
    not(all(windows, target_arch = "x86_64", target_env = "msvc")),
    allow(dead_code)
)]
pub(crate) fn compare(server: &Path, target: &Path, draft: &Path) -> Outcome {
    #[cfg(all(windows, target_arch = "x86_64", target_env = "msvc"))]
    {
        windows::compare(server, target, draft)
    }
    #[cfg(not(all(windows, target_arch = "x86_64", target_env = "msvc")))]
    {
        let _ = (server, target, draft);
        Outcome::Unavailable(Reason::Unsupported)
    }
}

#[cfg(all(windows, target_arch = "x86_64", target_env = "msvc"))]
mod windows;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protocol_accepts_only_consistent_fixed_results() {
        for outcome in [
            Outcome::Compatible,
            Outcome::Incompatible,
            Outcome::Unavailable(Reason::Model),
        ] {
            assert_eq!(decode(&outcome.bytes(), b"", Some(outcome.code())), outcome);
        }
    }

    #[test]
    fn protocol_rejects_exit_mismatch_unknown_fields_and_multiple_records() {
        let good = Outcome::Compatible.bytes();
        assert_eq!(
            decode(&good, b"", Some(2)),
            Outcome::Unavailable(Reason::Protocol)
        );
        assert_eq!(
            decode(&good, b"noise", Some(0)),
            Outcome::Unavailable(Reason::Protocol)
        );
        let text = String::from_utf8(good.clone()).unwrap();
        for bad in [
            text.replace("\"protocol\":1", "\"protocol\":true"),
            text.replace("\"protocol\":1", "\"protocol\":1,\"protocol\":1"),
            text.replace("\"protocol\":1", "\"extra\":1,\"protocol\":1"),
            text.replace("simple_vocab_match", "model"),
            format!("{text}{text}"),
        ] {
            assert_eq!(
                decode(bad.as_bytes(), b"", Some(0)),
                Outcome::Unavailable(Reason::Protocol)
            );
        }
        assert_eq!(
            decode(&vec![b' '; OUTPUT_LIMIT + 1], b"", Some(0)),
            Outcome::Unavailable(Reason::OutputLimit)
        );
    }

    #[test]
    fn recognized_malformed_modes_cannot_fall_through_to_gui() {
        let args = |v: &[&str]| v.iter().map(OsString::from).collect::<Vec<_>>();
        assert!(mode(&args(&["--serve-preset", "example"])).is_none());
        for v in [
            vec![CHECK_MODE],
            vec![WORKER_MODE, "a", "b"],
            vec!["--ion-llm-draft-vocab-worker-v2", "a", "b", "c"],
        ] {
            assert!(matches!(mode(&args(&v)), Some(Mode::Invalid)));
        }
        assert!(matches!(
            mode(&args(&[CHECK_MODE, "a", "b", "c"])),
            Some(Mode::Check(_))
        ));
    }
}
