//! `ion-llm-daemon serve` run as its own process: before MS-4 it refuses with
//! exit status 2 and its reason on stderr, and looks up no known folder.

use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

/// A scratch directory for the child's home and XDG roots, removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn create() -> Scratch {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or_default();
        let path = std::env::temp_dir().join(format!(
            "ion-llm-daemon-serve-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir(&path).expect("create the scratch root");
        Scratch(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn serve_refuses_with_exit_2_and_its_reason_on_stderr() {
    let scratch = Scratch::create();
    let root = &scratch.0;
    // Any known-folder lookup in the child panics (exit 101) instead of
    // touching the user's folders; the roots it could fall back to are
    // scratch ones.
    let output = Command::new(env!("CARGO_BIN_EXE_ion-llm-daemon"))
        .arg("serve")
        .env("HERD_DENY_KNOWN_FOLDERS", "1")
        .env("HOME", root.join("home"))
        .env("USERPROFILE", root.join("home"))
        .env("XDG_CONFIG_HOME", root.join("xdg-config"))
        .env("XDG_DATA_HOME", root.join("xdg-data"))
        .env("XDG_STATE_HOME", root.join("xdg-state"))
        .env("XDG_CACHE_HOME", root.join("xdg-cache"))
        .env("LOCALAPPDATA", root.join("localappdata"))
        .env("APPDATA", root.join("appdata"))
        .output()
        .expect("run ion-llm-daemon serve");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    // SDD-03 FR-3 fixes the status at 2, whatever the constant says.
    assert_eq!(
        output.status.code(),
        Some(2),
        "stdout: {stdout}\nstderr: {stderr}"
    );
    assert_eq!(stdout, "");
    assert_eq!(
        stderr,
        "ion-llm-daemon: this build does not serve; the daemon serves from MS-4 onward\n"
    );
    let left: Vec<_> = std::fs::read_dir(root)
        .expect("read the scratch root")
        .collect();
    assert!(
        left.is_empty(),
        "serve wrote under the scratch root: {left:?}"
    );
}
