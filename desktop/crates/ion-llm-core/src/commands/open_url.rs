//! The one way ion opens a page outside its window (SDD-02 FR-6, FR-33):
//! the system browser, for `https://huggingface.co/` pages and `http://`
//! addresses on this computer. Every other URL is refused before anything
//! runs, and no shell interprets the URL. Show in folder shows the folder
//! that holds a model in the system file manager; only folders inside the
//! models folder are shown, and never through a path the shell could take
//! for a program of the same name (`<folder>.bat` beside `<folder>`).

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use reqwest::Url;

use crate::state::AppState;
use crate::{IonError, IonResult};

/// `raw` as the URL ion opens, or a validation error. The parsed URL's own
/// serialization is what gets opened, so the checked form is the launched
/// form: https with the host exactly `huggingface.co` on its default port,
/// or http to `127.0.0.0/8`, `[::1]` or `localhost` on any port. Neither may
/// carry a user name or password.
pub fn allowed_external_url(raw: &str) -> IonResult<Url> {
    let refused = || {
        IonError::validation(
            "ion opens only https://huggingface.co/ pages and http:// addresses on this \
             computer (127.0.0.1, [::1] or localhost). Open other addresses in your browser \
             yourself."
                .into(),
        )
    };
    if raw.is_empty() || raw.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(refused());
    }
    let url = Url::parse(raw).map_err(|_| refused())?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(refused());
    }
    let allowed = match url.scheme() {
        "https" => url.host_str() == Some("huggingface.co") && url.port().is_none(),
        "http" => url.host_str().is_some_and(crate::net::is_loopback),
        _ => false,
    };
    if allowed {
        Ok(url)
    } else {
        Err(refused())
    }
}

/// Opens `url` in the system browser once `allowed_external_url` accepts it.
pub async fn open_external_url(url: String) -> IonResult<()> {
    let url = allowed_external_url(&url)?;
    tokio::task::spawn_blocking(move || {
        os::open(OsStr::new(url.as_str())).map_err(|why| open_failed(url.as_str(), why))
    })
    .await
    .map_err(|e| {
        IonError::internal(format!(
            "Opening the page stopped: {e}. Open the address in your browser yourself."
        ))
    })?
}

fn open_failed(url: &str, why: impl std::fmt::Display) -> IonError {
    IonError::dependency(format!(
        "ion could not open {url} in the default browser ({why}). Check that a default \
         browser is set, or open the address in your browser yourself."
    ))
}

/// The canonical folder that holds the model at `path`, once `path` lies
/// strictly inside `models_dir`, every step below it a plain name, and what
/// holds it is a folder. Folder symlinks on the way are followed, so a folder
/// that links out of the models folder is refused; the model's own name is
/// kept, so a model that is itself a link shows the folder holding the link.
/// A top-level model shows the models folder itself. A path whose parent is
/// a file (`<models>/org__repo/run.bat/x`) is refused: only folders are shown.
pub(crate) fn model_folder(models_dir: &Path, path: &Path) -> IonResult<PathBuf> {
    let refused = || {
        IonError::validation(format!(
            "ion shows only folders inside the models folder, and {} is not in it. Choose a \
             model from the model list.",
            path.display()
        ))
    };
    let base = fs::canonicalize(models_dir).map_err(|e| IonError::io(models_dir, e))?;
    let (Some(name), Some(parent)) = (path.file_name(), path.parent()) else {
        return Err(refused());
    };
    if parent.as_os_str().is_empty() {
        return Err(refused());
    }
    let folder = fs::canonicalize(parent).map_err(|e| {
        if e.kind() == io::ErrorKind::NotFound {
            IonError::not_found(format!(
                "{} no longer exists. Refresh the model list and try again.",
                parent.display()
            ))
        } else {
            IonError::io(parent, e)
        }
    })?;
    let inside = folder.join(name).strip_prefix(&base).is_ok_and(|rel| {
        rel.components().next().is_some()
            && rel.components().all(|c| matches!(c, Component::Normal(_)))
    });
    let is_folder = fs::metadata(&folder).is_ok_and(|meta| meta.is_dir());
    if inside && is_folder {
        Ok(folder)
    } else {
        Err(refused())
    }
}

/// Shows the folder that holds the model at `path` in the system file
/// manager, once `model_folder` accepts it against the configured models
/// folder.
pub async fn open_model_folder(state: AppState, path: String) -> IonResult<()> {
    let root = state.data_root.clone();
    tokio::task::spawn_blocking(move || {
        let models = crate::commands::models::models_dir(&root)?;
        let path = Path::new(&path);
        let folder = shell_path(model_folder(&models, path)?);
        let item = folder.join(path.file_name().unwrap_or_default());
        os::show_folder(&folder, &item).map_err(|why| {
            IonError::dependency(format!(
                "ion could not open the folder {} ({why}). Open it in your file manager yourself.",
                folder.display()
            ))
        })
    })
    .await
    .map_err(|e| {
        IonError::internal(format!(
            "Opening the folder stopped: {e}. Open it in your file manager yourself."
        ))
    })?
}

/// What Windows is asked to do to show `folder`: the "explore" verb on the
/// folder with one trailing separator. The "open" verb on a bare folder path
/// lets the shell look for a program first, so `<folder>.bat` (or .cmd, .exe,
/// .com) beside the folder would run in its place; a path ending in a
/// separator names only the folder.
#[cfg(windows)]
fn explore_request(folder: &Path) -> (&'static str, std::ffi::OsString) {
    let mut target = folder.as_os_str().to_owned();
    if !target.to_string_lossy().ends_with('\\') {
        target.push("\\");
    }
    ("explore", target)
}

/// `path` as the file manager takes it: on Windows, without the `\\?\`
/// prefix a canonical path carries.
fn shell_path(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    if let Some(text) = path.to_str() {
        if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{share}"));
        }
        if let Some(local) = text.strip_prefix(r"\\?\") {
            return PathBuf::from(local);
        }
    }
    path
}

#[cfg(windows)]
mod os {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr;

    use windows_sys::Win32::System::Com::{
        CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    };
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    fn wide(text: &OsStr) -> Vec<u16> {
        text.encode_wide().chain(Some(0)).collect()
    }

    /// ShellExecuteW with "open" hands a URL to its registered protocol
    /// handler, the default browser. An error is why it failed.
    pub(super) fn open(target: &OsStr) -> Result<(), String> {
        shell_execute("open", target)
    }

    /// Shows `folder` in File Explorer through `explore_request`, never the
    /// "open" verb on a bare folder path. `_item` is for macOS's reveal.
    pub(super) fn show_folder(folder: &Path, _item: &Path) -> Result<(), String> {
        let (verb, target) = super::explore_request(folder);
        shell_execute(verb, &target)
    }

    /// ShellExecuteW with `verb` on `target`; COM is initialized first, as
    /// its documentation asks. An error is why it failed.
    fn shell_execute(verb: &str, target: &OsStr) -> Result<(), String> {
        let verb = wide(OsStr::new(verb));
        let file = wide(target);
        // SAFETY: both strings are NUL-terminated and outlive the calls;
        // CoUninitialize balances only a successful CoInitializeEx.
        let code = unsafe {
            let com = CoInitializeEx(
                ptr::null(),
                (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
            );
            let instance = ShellExecuteW(
                ptr::null_mut(),
                verb.as_ptr(),
                file.as_ptr(),
                ptr::null(),
                ptr::null(),
                SW_SHOWNORMAL,
            );
            if com >= 0 {
                CoUninitialize();
            }
            instance as isize
        };
        // Values above 32 mean success.
        if code > 32 {
            Ok(())
        } else {
            Err(format!("ShellExecute error {code}"))
        }
    }
}

#[cfg(unix)]
mod os {
    use std::ffi::OsStr;
    use std::path::Path;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    #[cfg(target_os = "macos")]
    const OPENER: &str = "/usr/bin/open";
    #[cfg(not(target_os = "macos"))]
    const OPENER: &str = "xdg-open";

    /// Runs the desktop's opener with the URL as its one argument.
    pub(super) fn open(target: &OsStr) -> Result<(), String> {
        run_opener(&[target])
    }

    /// Shows `folder` in the file manager. On macOS the model `item` is
    /// revealed in it (`open -R`), so a folder that is an app bundle
    /// (`<name>.app`) is shown, never launched; elsewhere the folder is the
    /// opener's one argument.
    pub(super) fn show_folder(folder: &Path, item: &Path) -> Result<(), String> {
        if cfg!(target_os = "macos") {
            run_opener(&[OsStr::new("-R"), item.as_os_str()])
        } else {
            run_opener(&[folder.as_os_str()])
        }
    }

    /// Runs the desktop's opener with `args`. A quick failure is reported,
    /// as why it failed; an opener still running after a few seconds
    /// (xdg-open can wait for the browser it started) is left to exit on its
    /// own, reaped by a thread.
    fn run_opener(args: &[&OsStr]) -> Result<(), String> {
        let mut child = Command::new(OPENER)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("{OPENER}: {e}"))?;
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(3) {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => return Ok(()),
                Ok(Some(status)) => return Err(format!("{OPENER} {status}")),
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                Err(e) => return Err(format!("{OPENER}: {e}")),
            }
        }
        std::thread::spawn(move || child.wait());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::models::test_dirs::{write_file, TempDir};

    fn folder_code(models: &Path, path: &Path) -> serde_json::Value {
        let err = model_folder(models, path).unwrap_err();
        serde_json::to_value(&err).unwrap()["error"]["code"].clone()
    }

    #[test]
    fn a_model_shows_the_canonical_folder_that_holds_it() {
        let dir = TempDir::new("open-folder");
        let models = dir.path().join("models");
        write_file(&models.join("a.gguf"), 1);
        write_file(&models.join("org__repo").join("b.gguf"), 1);
        let base = fs::canonicalize(&models).unwrap();
        assert_eq!(model_folder(&models, &models.join("a.gguf")).unwrap(), base);
        assert_eq!(
            model_folder(&models, &models.join("org__repo").join("b.gguf")).unwrap(),
            base.join("org__repo")
        );
        // An MLX model is a folder: the folder that holds it shows.
        fs::create_dir_all(models.join("mlx-model")).unwrap();
        assert_eq!(
            model_folder(&models, &models.join("mlx-model")).unwrap(),
            base
        );
    }

    #[test]
    fn a_path_outside_the_models_folder_is_refused_as_a_validation_error() {
        let dir = TempDir::new("open-folder-outside");
        let models = dir.path().join("models");
        write_file(&models.join("a.gguf"), 1);
        fs::create_dir_all(models.join("org")).unwrap();
        write_file(&models.join("org__repo").join("run.bat"), 1);
        write_file(&dir.path().join("elsewhere").join("x.gguf"), 1);
        for path in [
            dir.path().join("elsewhere").join("x.gguf"),
            models.join("..").join("elsewhere").join("x.gguf"),
            models
                .join("org")
                .join("..")
                .join("..")
                .join("elsewhere")
                .join("x.gguf"),
            models.clone(),
            models.join(".."),
            PathBuf::new(),
            PathBuf::from("a.gguf"),
            // What holds the path is a file, not a folder: never handed to the opener.
            models.join("org__repo").join("run.bat").join("x"),
            models.join("a.gguf").join("x"),
        ] {
            assert_eq!(folder_code(&models, &path), "validation.failed", "{path:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_link_out_of_the_models_folder_is_refused() {
        let dir = TempDir::new("open-folder-link");
        let models = dir.path().join("models");
        write_file(&models.join("a.gguf"), 1);
        write_file(&dir.path().join("elsewhere").join("x.gguf"), 1);
        std::os::unix::fs::symlink(dir.path().join("elsewhere"), models.join("link")).unwrap();
        assert_eq!(
            folder_code(&models, &models.join("link").join("x.gguf")),
            "validation.failed"
        );
    }

    /// A downloaded repo can hold `Q4/model.gguf` beside `Q4.bat`: Show in
    /// folder on that model hands the shell only the folder `Q4\` with the
    /// "explore" verb, which never resolves to a same-named program.
    #[cfg(windows)]
    #[test]
    fn a_same_named_program_beside_the_folder_is_never_what_opens() {
        let dir = TempDir::new("open-folder-sibling");
        let models = dir.path().join("models");
        let repo = models.join("org__repo");
        write_file(&repo.join("Q4").join("model.gguf"), 1);
        for ext in ["bat", "cmd", "exe", "com"] {
            write_file(&repo.join(format!("Q4.{ext}")), 1);
        }
        let folder =
            shell_path(model_folder(&models, &repo.join("Q4").join("model.gguf")).unwrap());
        let (verb, target) = explore_request(&folder);
        assert_eq!(verb, "explore");
        let text = target.to_string_lossy().into_owned();
        assert!(text.ends_with(r"Q4\") && !text.ends_with(r"\\"), "{text}");
        let opened = fs::canonicalize(&target).unwrap();
        assert!(opened.is_dir(), "{opened:?}");
        assert_eq!(opened, fs::canonicalize(repo.join("Q4")).unwrap());
        for ext in ["bat", "cmd", "exe", "com"] {
            assert_ne!(
                opened,
                fs::canonicalize(repo.join(format!("Q4.{ext}"))).unwrap()
            );
        }
        // A folder already ending in a separator (a drive or share root) gets no second one.
        assert_eq!(
            explore_request(Path::new(r"D:\")).1,
            std::ffi::OsString::from(r"D:\")
        );
        assert_eq!(
            explore_request(Path::new(r"\\server\share\models")).1,
            std::ffi::OsString::from(r"\\server\share\models\")
        );
    }

    /// The shell itself, given Show in folder's request, shows the folder and
    /// runs no `<folder>.bat` or `<folder>.cmd` beside it. It opens an
    /// Explorer window, so it runs only on request:
    /// `cargo test -p ion-llm-core -- --ignored same_named_program_never_runs`.
    #[cfg(windows)]
    #[test]
    #[ignore = "opens an Explorer window; run by hand on Windows"]
    fn a_same_named_program_never_runs_when_the_shell_shows_the_folder() {
        let dir = TempDir::new("open-folder-native");
        let repo = dir.path().join("models").join("org__repo");
        write_file(&repo.join("Q4").join("model.gguf"), 1);
        let marker = dir.path().join("ran.txt");
        for ext in ["bat", "cmd"] {
            fs::write(
                repo.join(format!("Q4.{ext}")),
                format!("@echo ran> \"{}\"\r\n", marker.display()),
            )
            .unwrap();
        }
        let folder = shell_path(fs::canonicalize(repo.join("Q4")).unwrap());
        os::show_folder(&folder, &folder.join("model.gguf")).unwrap();
        std::thread::sleep(std::time::Duration::from_secs(3));
        assert!(!marker.exists(), "a same-named program ran");
    }

    #[cfg(windows)]
    #[test]
    fn the_file_manager_gets_the_folder_without_the_verbatim_prefix() {
        assert_eq!(
            shell_path(PathBuf::from(r"\\?\D:\models")),
            PathBuf::from(r"D:\models")
        );
        assert_eq!(
            shell_path(PathBuf::from(r"\\?\UNC\server\share\models")),
            PathBuf::from(r"\\server\share\models")
        );
        assert_eq!(
            shell_path(PathBuf::from(r"D:\models")),
            PathBuf::from(r"D:\models")
        );
    }

    fn code(raw: &str) -> serde_json::Value {
        let err = allowed_external_url(raw).unwrap_err();
        serde_json::to_value(&err).unwrap()["error"]["code"].clone()
    }

    #[test]
    fn huggingface_pages_and_loopback_addresses_are_opened_as_parsed() {
        for (raw, opened) in [
            (
                "https://huggingface.co/models?library=gguf",
                "https://huggingface.co/models?library=gguf",
            ),
            ("https://huggingface.co", "https://huggingface.co/"),
            ("https://HuggingFace.co/Qwen", "https://huggingface.co/Qwen"),
            ("https://huggingface.co:443/x", "https://huggingface.co/x"),
            // A backslash is a path separator in an https URL: the host stays.
            (
                "https://huggingface.co\\@evil.example",
                "https://huggingface.co/@evil.example",
            ),
            ("http://127.0.0.1:8080/", "http://127.0.0.1:8080/"),
            ("http://127.2.3.4:9000", "http://127.2.3.4:9000/"),
            ("http://127.1:8080/", "http://127.0.0.1:8080/"),
            ("http://[::1]:8080/", "http://[::1]:8080/"),
            ("http://[0:0:0:0:0:0:0:1]:8080/", "http://[::1]:8080/"),
            ("http://localhost:8080/", "http://localhost:8080/"),
            ("http://LOCALHOST:8080/", "http://localhost:8080/"),
            ("http://localhost/", "http://localhost/"),
        ] {
            assert_eq!(
                allowed_external_url(raw).map(|u| u.to_string()).ok(),
                Some(opened.to_string()),
                "{raw}"
            );
        }
    }

    #[test]
    fn every_other_url_is_refused_as_a_validation_error() {
        for raw in [
            "",
            " ",
            "http://huggingface.co/",
            "https://huggingface.co.evil.com/",
            "https://evil.com/huggingface.co",
            "https://huggingface.co./",
            "https://huggingface.co:8443/",
            "https://user@huggingface.co/",
            "https://user:pass@huggingface.co/",
            "https://www.huggingface.co/",
            "https://127.0.0.1:8080/",
            "http://localhost@evil.com/",
            "http://user@localhost:8080/",
            "http://localhost.:8080/",
            "http://0.0.0.0:8080/",
            "http://[::]:8080/",
            "http://192.0.2.20:8080/",
            "http://10.0.0.5/",
            "http://example.test:8080/",
            "file:///C:/Windows/System32/calc.exe",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "data:text/html,hi",
            "ftp://huggingface.co/",
            "huggingface.co",
            "localhost:8080",
            " https://huggingface.co/",
            "https://huggingface.co/\n",
            "https://huggingface.co/a b",
            "http://127.0.0.1:8080/\t",
        ] {
            assert_eq!(code(raw), "validation.failed", "{raw:?}");
        }
    }
}
