//! `herd-daemon`, Herd's headless server.
//!
//! This build is a shell. It reports its version and refuses every other
//! invocation, `serve` included, with exit status 2 (SDD-03 FR-3): it has no
//! listener before MS-4.

use std::io::Write;
use std::process::ExitCode;

use herd_core::launch_policy::Extensions;

/// The exit status of a refused invocation.
pub const EXIT_REFUSED: i32 = 2;

/// Runs the command line `args`, without the program name, and returns the
/// process exit status.
pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    match args {
        [flag] if flag == "--version" => {
            match writeln!(out, "herd-daemon {}", env!("CARGO_PKG_VERSION")) {
                Ok(()) => 0,
                Err(_) => 1,
            }
        }
        _ => refuse(err),
    }
}

/// Serves with the launch policy providers in `extensions`: the daemon
/// composition root's entry point.
///
/// Before MS-4 it builds no listener and no core state, and refuses with
/// exit status 2 (SDD-03 FR-3).
///
/// Note for MS-2: before serving, this entry must also call
/// `herd_core::engine::draft_vocab::dispatch`, as the desktop `startup` does.
pub fn serve_with(extensions: Extensions) -> ExitCode {
    ExitCode::from(serve_status(extensions, &mut std::io::stderr().lock()))
}

fn serve_status(_extensions: Extensions, err: &mut dyn Write) -> u8 {
    refuse(err) as u8
}

fn refuse(err: &mut dyn Write) -> i32 {
    let _ = writeln!(
        err,
        "herd-daemon: this build does not serve; the daemon serves from MS-4 onward"
    );
    EXIT_REFUSED
}

#[cfg(test)]
mod tests {
    use super::*;

    fn invoke(args: &[&str]) -> (i32, String, String) {
        let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let status = run(&args, &mut out, &mut err);
        (
            status,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }

    #[test]
    fn version_prints_the_package_version_and_exits_0() {
        let (status, out, err) = invoke(&["--version"]);
        assert_eq!(status, 0);
        assert_eq!(out, format!("herd-daemon {}\n", env!("CARGO_PKG_VERSION")));
        assert_eq!(err, "");
    }

    #[test]
    fn serve_is_refused_with_exit_2() {
        let (status, out, err) = invoke(&["serve"]);
        assert_eq!(status, EXIT_REFUSED);
        assert_eq!(out, "");
        assert!(err.contains("does not serve"), "{err}");
    }

    #[test]
    fn serve_with_refuses_with_exit_2_and_builds_no_core_state() {
        // serve_with constructs no AppState before MS-2; any known-folder
        // lookup in this process would panic instead of touching the
        // user's folders.
        std::env::set_var("HERD_DENY_KNOWN_FOLDERS", "1");
        let mut err = Vec::new();
        let status = serve_status(Extensions::none(), &mut err);
        assert_eq!(i32::from(status), EXIT_REFUSED);
        let err = String::from_utf8(err).unwrap();
        assert!(err.contains("does not serve"), "{err}");
    }

    #[test]
    fn an_unknown_argument_is_refused_with_exit_2() {
        for args in [&["--bogus"][..], &[], &["--version", "extra"]] {
            let (status, out, err) = invoke(args);
            assert_eq!(status, EXIT_REFUSED, "{args:?}");
            assert_eq!(out, "", "{args:?}");
            assert!(err.contains("does not serve"), "{args:?}: {err}");
        }
    }
}
