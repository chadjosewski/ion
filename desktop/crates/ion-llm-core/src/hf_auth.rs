//! One Hugging Face credential source for Settings, Doctor and downloads.
//! No token value is serialized, logged or included in an error.
use serde::Serialize;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use crate::{IonError, IonResult};

static AUTH_LOCK: Mutex<()> = Mutex::new(());
static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Serialize)]
pub struct AuthStatus {
    pub configured: bool,
    pub source: Option<&'static str>,
    pub token_path: String,
    pub environment_override: bool,
}

// Deliberately no Debug or Serialize: this may contain a credential.
struct Inputs {
    token_path: PathBuf,
    environment: Option<(String, &'static str)>,
}

fn lock() -> IonResult<MutexGuard<'static, ()>> {
    AUTH_LOCK.lock().map_err(|_| {
        IonError::internal("Hugging Face credential storage is unavailable. Restart Herd.".into())
    })
}

fn token_value(raw: &str) -> IonResult<String> {
    let token = raw.trim();
    let valid = token.len() <= 512
        && token.strip_prefix("hf_").is_some_and(|rest| {
            !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_alphanumeric())
        });
    if !valid {
        return Err(IonError::validation("Enter a Hugging Face access token beginning with hf_ in Settings. It must contain no spaces or control characters.".into()));
    }
    Ok(token.to_string())
}

fn inputs(env: impl Fn(&str) -> Option<OsString>, home: Option<PathBuf>) -> IonResult<Inputs> {
    let nonempty = |name| env(name).filter(|v| !v.is_empty());
    let no_home = || {
        IonError::internal(
        "Cannot resolve the home directory for Hugging Face token storage. Set HF_TOKEN_PATH and restart Herd.".into()
    )
    };
    let expand = |value: OsString| -> IonResult<PathBuf> {
        let path = PathBuf::from(value);
        if let Ok(rest) = path.strip_prefix("~") {
            Ok(home.as_ref().ok_or_else(no_home)?.join(rest))
        } else {
            Ok(path)
        }
    };
    let token_path = if let Some(path) = nonempty("HF_TOKEN_PATH") {
        expand(path)?
    } else if let Some(path) = nonempty("HF_HOME") {
        expand(path)?.join("token")
    } else if let Some(path) = nonempty("XDG_CACHE_HOME") {
        expand(path)?.join("huggingface/token")
    } else {
        home.ok_or_else(no_home)?.join(".cache/huggingface/token")
    };
    let mut environment = None;
    for name in ["HF_TOKEN", "HUGGING_FACE_HUB_TOKEN"] {
        if let Some(value) = nonempty(name) {
            let invalid_env = || {
                IonError::validation(format!(
                "{name} is not a valid Hugging Face token. Update or remove that environment variable and restart Herd. A token saved in Settings cannot override it."
            ))
            };
            let raw = value.to_str().ok_or_else(invalid_env)?;
            if !raw.trim().is_empty() {
                let token = token_value(raw).map_err(|_| invalid_env())?;
                environment = Some((token, name));
            }
            // HF_TOKEN's presence also masks the legacy variable when its
            // content is only whitespace; the token file is the next source.
            break;
        }
    }
    Ok(Inputs {
        token_path,
        environment,
    })
}

fn current_inputs() -> IonResult<Inputs> {
    inputs(|name| std::env::var_os(name), dirs::home_dir())
}

fn resolve(input: &Inputs) -> IonResult<Option<String>> {
    if let Some((token, _)) = &input.environment {
        return Ok(Some(token.clone()));
    }
    match fs::read_to_string(&input.token_path) {
        Ok(raw) if raw.trim().is_empty() => Ok(None),
        Ok(raw) => token_value(&raw).map(Some).map_err(|_| {
            IonError::validation(format!(
                "The Hugging Face token file {} contains an invalid token. Replace it in Settings.",
                input.token_path.display()
            ))
        }),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(IonError::io(&input.token_path, e)),
    }
}

fn status_for(input: &Inputs) -> IonResult<AuthStatus> {
    let configured = resolve(input)?.is_some();
    Ok(AuthStatus {
        configured,
        source: configured.then(|| {
            input
                .environment
                .as_ref()
                .map_or("token_file", |(_, source)| *source)
        }),
        token_path: input.token_path.to_string_lossy().into_owned(),
        environment_override: input.environment.is_some(),
    })
}

pub(crate) fn resolve_token() -> IonResult<Option<String>> {
    let _guard = lock()?;
    resolve(&current_inputs()?)
}

pub fn status() -> IonResult<AuthStatus> {
    let _guard = lock()?;
    status_for(&current_inputs()?)
}

pub fn save_token(raw: &str) -> IonResult<AuthStatus> {
    let token = token_value(raw)?;
    let _guard = lock()?;
    let input = current_inputs()?;
    write_private(&input.token_path, &token)?;
    status_for(&input)
}

pub fn clear_token() -> IonResult<AuthStatus> {
    let _guard = lock()?;
    let input = current_inputs()?;
    clear_file(&input.token_path)?;
    // An inherited environment credential remains active; report it truthfully.
    status_for(&input)
}

fn clear_file(path: &Path) -> IonResult<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(IonError::io(path, e)),
    }
}

fn write_private(path: &Path, token: &str) -> IonResult<()> {
    write_private_with_cleanup(path, token, |path| fs::remove_file(path))
}

fn write_private_with_cleanup(
    path: &Path,
    token: &str,
    remove_temp: impl FnOnce(&Path) -> io::Result<()>,
) -> IonResult<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|e| IonError::io(parent, e))?;
    let mut created = None;
    for _ in 0..16 {
        let sequence = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let temp = parent.join(format!(
            ".ion-llm-token-{}-{sequence}.tmp",
            std::process::id()
        ));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&temp) {
            Ok(file) => {
                created = Some((temp, file));
                break;
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(IonError::io(&temp, e)),
        }
    }
    let (temp, mut file) = created.ok_or_else(|| {
        IonError::internal(format!(
            "Cannot create a temporary Hugging Face token file in {}. Check access and try again.",
            parent.display()
        ))
    })?;
    // On Windows the file inherits its destination directory's ACL. No claim
    // of owner-only access is made for user-selected or shared cache folders.
    let written = file
        .write_all(token.as_bytes())
        .and_then(|_| file.sync_all())
        .map_err(|e| (temp.as_path(), e));
    drop(file);
    let result = written.and_then(|_| fs::rename(&temp, path).map_err(|e| (path, e)));
    let Err((failed_path, source)) = result else {
        return Ok(());
    };
    match remove_temp(&temp) {
        Err(cleanup) if cleanup.kind() != io::ErrorKind::NotFound => Err(IonError::internal(format!(
            "Could not save the Hugging Face token at {}: {source}. Could not remove the temporary token file {}: {cleanup}. Remove the temporary file before retrying.",
            failed_path.display(), temp.display()
        ))),
        _ => Err(IonError::io(failed_path, source)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::models::test_dirs::TempDir;

    #[test]
    fn fr10_failed_token_save_reports_retained_temporary_file() {
        let dir = TempDir::new("hf-retained-temporary");
        let target = dir.path().join("token");
        fs::create_dir(&target).unwrap();
        let token = "hf_RetainedFixture";
        let mut retained = None;
        let error = write_private_with_cleanup(&target, token, |temp| {
            retained = Some(temp.to_path_buf());
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "fixture cleanup access denied",
            ))
        })
        .unwrap_err();

        let retained = retained.unwrap();
        assert!(retained.is_file());
        let message = error.detail();
        assert!(message.contains(&*target.to_string_lossy()), "{message}");
        assert!(message.contains(&*retained.to_string_lossy()), "{message}");
        assert!(
            message.contains("fixture cleanup access denied"),
            "{message}"
        );
        let payload = serde_json::to_value(&error).unwrap();
        assert_eq!(payload["error"]["code"], "internal", "{payload}");
        assert_eq!(payload["error"]["retryable"], false, "{payload}");
        assert!(!payload.to_string().contains(token));
    }

    fn fixture_inputs(home: &Path, pairs: &[(&str, &str)]) -> Inputs {
        inputs(
            |name| {
                pairs
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| OsString::from(value))
            },
            Some(home.to_path_buf()),
        )
        .unwrap()
    }

    #[test]
    fn environment_and_file_path_precedence_match_hugging_face() {
        let dir = TempDir::new("hf-precedence");
        let home = dir.path();
        let input = fixture_inputs(home, &[]);
        assert_eq!(input.token_path, home.join(".cache/huggingface/token"));
        assert_eq!(
            fixture_inputs(home, &[("XDG_CACHE_HOME", "xdg")]).token_path,
            PathBuf::from("xdg/huggingface/token")
        );
        assert_eq!(
            fixture_inputs(home, &[("XDG_CACHE_HOME", "xdg"), ("HF_HOME", "cache")]).token_path,
            PathBuf::from("cache/token")
        );
        assert_eq!(
            fixture_inputs(home, &[("HF_HOME", "cache"), ("HF_TOKEN_PATH", "chosen")]).token_path,
            PathBuf::from("chosen")
        );
        assert_eq!(
            fixture_inputs(home, &[("HF_HOME", "~/hf")]).token_path,
            home.join("hf/token")
        );
        write_private(&input.token_path, "hf_FileFixture").unwrap();
        let environment = fixture_inputs(
            home,
            &[
                ("HF_TOKEN", "hf_CurrentFixture"),
                ("HUGGING_FACE_HUB_TOKEN", "hf_LegacyFixture"),
            ],
        );
        assert_eq!(
            resolve(&environment).unwrap().as_deref(),
            Some("hf_CurrentFixture")
        );
        assert_eq!(status_for(&environment).unwrap().source, Some("HF_TOKEN"));
        let legacy = fixture_inputs(
            home,
            &[
                ("HF_TOKEN", ""),
                ("HUGGING_FACE_HUB_TOKEN", "hf_LegacyFixture"),
            ],
        );
        assert_eq!(
            resolve(&legacy).unwrap().as_deref(),
            Some("hf_LegacyFixture")
        );
        let whitespace = fixture_inputs(
            home,
            &[
                ("HF_TOKEN", " "),
                ("HUGGING_FACE_HUB_TOKEN", "hf_LegacyFixture"),
            ],
        );
        assert_eq!(
            resolve(&whitespace).unwrap().as_deref(),
            Some("hf_FileFixture")
        );
    }

    #[test]
    fn save_replace_clear_and_status_never_disclose_the_token() {
        let dir = TempDir::new("hf-save-clear");
        let input = fixture_inputs(dir.path(), &[]);
        assert!(!status_for(&input).unwrap().configured);
        write_private(
            &input.token_path,
            &token_value(" hf_FirstFixture\n").unwrap(),
        )
        .unwrap();
        write_private(&input.token_path, "hf_SecondFixture").unwrap();
        assert_eq!(
            resolve(&input).unwrap().as_deref(),
            Some("hf_SecondFixture")
        );
        let status = status_for(&input).unwrap();
        assert!(status.configured);
        assert_eq!(status.source, Some("token_file"));
        assert!(!serde_json::to_string(&status)
            .unwrap()
            .contains("hf_SecondFixture"));
        assert!(!format!("{status:?}").contains("hf_SecondFixture"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&input.token_path)
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }
        clear_file(&input.token_path).unwrap();
        clear_file(&input.token_path).unwrap();
        assert!(!status_for(&input).unwrap().configured);
        let env = fixture_inputs(dir.path(), &[("HF_TOKEN", "hf_EnvironmentFixture")]);
        assert!(status_for(&env).unwrap().environment_override);
        assert!(status_for(&env).unwrap().configured);
    }

    #[test]
    fn invalid_tokens_and_unreadable_files_fail_without_secret_in_errors() {
        for raw in [
            "",
            "not-a-token",
            "hf_bad token",
            "hf_bad\r\nInjected",
            "hf_",
        ] {
            let payload = serde_json::to_value(token_value(raw).unwrap_err()).unwrap();
            assert_eq!(payload["error"]["code"], "validation.failed");
            assert!(payload["error"]["message"]
                .as_str()
                .unwrap()
                .contains("Settings"));
            if raw.len() > 5 {
                assert!(!payload.to_string().contains(raw));
            }
        }
        let dir = TempDir::new("hf-read-fail");
        let input = fixture_inputs(dir.path(), &[]);
        fs::create_dir_all(&input.token_path).unwrap();
        let error = resolve(&input).unwrap_err();
        assert!(error
            .detail()
            .contains(&*input.token_path.to_string_lossy()));
        let payload = serde_json::to_value(error).unwrap();
        assert_eq!(payload["error"]["code"], "internal");
        assert_eq!(
            payload["error"]["details"]["path"],
            input.token_path.to_string_lossy().as_ref()
        );
        let result = inputs(
            |name| (name == "HF_TOKEN").then(|| OsString::from("invalid-secret-fixture")),
            Some(dir.path().to_path_buf()),
        );
        let message = result.err().unwrap().to_string();
        assert!(message.contains("HF_TOKEN"));
        assert!(message.contains("restart Herd"));
        assert!(!message.contains("invalid-secret-fixture"));
    }
}
