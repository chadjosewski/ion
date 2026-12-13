//! The one way Herd opens a page outside its window (SDD-02 FR-6, FR-33):
//! the system browser, for `https://huggingface.co/` pages and `http://`
//! addresses on this computer. Every other URL is refused before anything
//! runs, and no shell interprets the URL.

use reqwest::Url;

use crate::{HerdError, HerdResult};

/// `raw` as the URL Herd opens, or a validation error. The parsed URL's own
/// serialization is what gets opened, so the checked form is the launched
/// form: https with the host exactly `huggingface.co` on its default port,
/// or http to `127.0.0.0/8`, `[::1]` or `localhost` on any port. Neither may
/// carry a user name or password.
pub fn allowed_external_url(raw: &str) -> HerdResult<Url> {
    let refused = || {
        HerdError::validation(
            "Herd opens only https://huggingface.co/ pages and http:// addresses on this \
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
pub async fn open_external_url(url: String) -> HerdResult<()> {
    let url = allowed_external_url(&url)?;
    tokio::task::spawn_blocking(move || os::open(url.as_str()))
        .await
        .map_err(|e| {
            HerdError::internal(format!(
                "Opening the page stopped: {e}. Open the address in your browser yourself."
            ))
        })?
}

fn open_failed(url: &str, why: impl std::fmt::Display) -> HerdError {
    HerdError::dependency(format!(
        "Herd could not open {url} in the default browser ({why}). Check that a default \
         browser is set, or open the address in your browser yourself."
    ))
}

#[cfg(windows)]
mod os {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;

    use windows_sys::Win32::System::Com::{
        CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    };
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    use crate::HerdResult;

    fn wide(text: &str) -> Vec<u16> {
        OsStr::new(text).encode_wide().chain(Some(0)).collect()
    }

    /// ShellExecuteW hands the URL to its registered protocol handler, the
    /// default browser; COM is initialized first, as its documentation asks.
    pub(super) fn open(url: &str) -> HerdResult<()> {
        let verb = wide("open");
        let file = wide(url);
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
            Err(super::open_failed(
                url,
                format!("ShellExecute error {code}"),
            ))
        }
    }
}

#[cfg(unix)]
mod os {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    use crate::HerdResult;

    #[cfg(target_os = "macos")]
    const OPENER: &str = "/usr/bin/open";
    #[cfg(not(target_os = "macos"))]
    const OPENER: &str = "xdg-open";

    /// Runs the desktop's opener with the URL as its one argument. A quick
    /// failure is reported; an opener still running after a few seconds
    /// (xdg-open can wait for the browser it started) is left to exit on
    /// its own, reaped by a thread.
    pub(super) fn open(url: &str) -> HerdResult<()> {
        let mut child = Command::new(OPENER)
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| super::open_failed(url, format!("{OPENER}: {e}")))?;
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(3) {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => return Ok(()),
                Ok(Some(status)) => {
                    return Err(super::open_failed(url, format!("{OPENER} {status}")))
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                Err(e) => return Err(super::open_failed(url, format!("{OPENER}: {e}"))),
            }
        }
        std::thread::spawn(move || child.wait());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            "http://192.168.1.20:8080/",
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
