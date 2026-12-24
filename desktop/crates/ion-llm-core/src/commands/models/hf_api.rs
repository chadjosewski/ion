//! Requests to Hugging Face: a repo's commit, file listing and files, and what
//! a refused request means.

use serde::Deserialize;
use std::time::Duration;

use super::mlx_folder;
use crate::{IonError, IonResult};

#[derive(Debug, Deserialize)]
pub(super) struct HfTreeEntry {
    #[serde(rename = "type")]
    pub(super) entry_type: String,
    pub(super) path: String,
    pub(super) size: Option<u64>,
    /// Git blob id. For a file stored in LFS it is the id of the pointer,
    /// which names the content's sha256, so it changes with the content.
    pub(super) oid: Option<String>,
    pub(super) lfs: Option<HfLfs>,
    /// Set for a file in Xet storage, whose oid is a pointer's too.
    #[serde(rename = "xetHash")]
    pub(super) xet_hash: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct HfLfs {
    /// The content's sha256.
    pub(super) oid: Option<String>,
}

pub(super) const HUGGING_FACE: &str = "https://huggingface.co";

/// A client for Hugging Face. A test's stub server is never behind a proxy.
pub(super) fn hf_client() -> reqwest::ClientBuilder {
    let builder = reqwest::Client::builder();
    if cfg!(test) {
        builder.no_proxy()
    } else {
        builder
    }
}

/// GET a Hugging Face API URL; the statuses a repo answers with become clear
/// errors. `what` names the call in the others.
pub(super) async fn hf_api_get(
    client: &reqwest::Client,
    token: Option<&str>,
    url: &str,
    repo_id: &str,
    what: &str,
) -> IonResult<reqwest::Response> {
    let resp = with_hf_auth(client.get(url), token)
        .send()
        .await
        .map_err(|_| {
            IonError::upstream(
                format!("The Hugging Face {what} request failed. Check your connection and retry."),
                true,
            )
        })?;
    if !resp.status().is_success() {
        return Err(hf_refusal(client, url, resp, token, repo_id).await);
    }
    Ok(resp)
}

/// Every file of the repo at `revision`. The Hub lists a large repo in pages,
/// and a page that cannot be read fails the whole listing.
pub(super) async fn list_tree(
    client: &reqwest::Client,
    hub: &str,
    token: Option<&str>,
    repo_id: &str,
    revision: &str,
) -> IonResult<Vec<HfTreeEntry>> {
    let unreadable = || {
        IonError::upstream(
            "The Hugging Face file listing could not be read. Retry the download.".into(),
            true,
        )
    };
    let mut tree = Vec::new();
    let mut next = Some(format!(
        "{hub}/api/models/{repo_id}/tree/{revision}?recursive=true"
    ));
    while let Some(url) = next {
        let page = hf_api_get(client, token, &url, repo_id, "tree listing").await?;
        next = next_page(page.headers());
        // The token goes to no other server.
        if next
            .as_ref()
            .is_some_and(|url| !url.starts_with(&format!("{hub}/")))
        {
            return Err(unreadable());
        }
        let entries: Vec<HfTreeEntry> = page.json().await.map_err(|_| unreadable())?;
        tree.extend(entries);
    }
    Ok(tree)
}

/// More than any repo's weight index holds.
pub(super) const INDEX_MAX_BYTES: usize = 100_000_000;

pub(super) fn index_unreadable(repo_id: &str) -> IonError {
    IonError::upstream(
        format!("The weight index of {repo_id} could not be read from Hugging Face. Check your connection and retry the download."),
        true,
    )
}

/// The content of the repo's `mlx_folder::INDEX` at `commit`.
pub(super) async fn weight_index(
    client: &reqwest::Client,
    hub: &str,
    token: Option<&str>,
    repo_id: &str,
    commit: &str,
) -> IonResult<Vec<u8>> {
    let url = format!("{hub}/{repo_id}/resolve/{commit}/{}", mlx_folder::INDEX);
    let mut resp = hf_api_get(client, token, &url, repo_id, "weight index").await?;
    let mut index = Vec::new();
    let unreadable = |_| index_unreadable(repo_id);
    while let Some(chunk) = resp.chunk().await.map_err(unreadable)? {
        if index.len() + chunk.len() > INDEX_MAX_BYTES {
            return Err(index_unreadable(repo_id));
        }
        index.extend_from_slice(&chunk);
    }
    Ok(index)
}

/// The URL a `Link` header names as `rel="next"`.
pub(super) fn next_page(headers: &reqwest::header::HeaderMap) -> Option<String> {
    let links = headers.get(reqwest::header::LINK)?.to_str().ok()?;
    links.split(',').find_map(|link| {
        let (url, rel) = link.trim().strip_prefix('<')?.split_once('>')?;
        rel.contains("rel=\"next\"").then(|| url.to_string())
    })
}

/// The commit `main` points at now. A download takes the tree and every file
/// from it, so a resumed `.part` never mixes two uploads of a file
/// that was replaced under the same name.
pub(super) async fn main_commit(
    client: &reqwest::Client,
    hub: &str,
    token: Option<&str>,
    repo_id: &str,
) -> IonResult<String> {
    let url = format!("{hub}/api/models/{repo_id}/revision/main?expand%5B%5D=sha");
    let info: serde_json::Value = hf_api_get(client, token, &url, repo_id, "revision lookup")
        .await?
        .json()
        .await
        .map_err(|_| {
            IonError::upstream(
                "The Hugging Face revision details could not be read. Retry the download.".into(),
                true,
            )
        })?;
    info.get("sha")
        .and_then(|sha| sha.as_str())
        .filter(|sha| is_commit_id(sha))
        .map(String::from)
        .ok_or_else(|| {
            IonError::upstream(
                format!(
                    "Hugging Face names no commit for {repo_id}. Check the model page and retry."
                ),
                true,
            )
        })
}

/// A full git commit id: 40 lowercase hex digits.
pub(super) fn is_commit_id(s: &str) -> bool {
    s.len() == 40
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// GET a repo file for a `.part` that holds `have` bytes of it. Returns the
/// response and the offset its body starts at: `have` for a 206 whose
/// Content-Range starts there, else 0, the whole file. A 206 for any other
/// range is not trusted, nor is a 416: then the whole file is asked for.
pub(super) async fn open_from(
    client: &reqwest::Client,
    url: &str,
    token: Option<&str>,
    have: u64,
    repo_path: &str,
) -> IonResult<(reqwest::Response, u64)> {
    if have > 0 {
        let resp = request_from(client, url, token, have).await?;
        match resp.status() {
            reqwest::StatusCode::PARTIAL_CONTENT => {
                let start = resp
                    .headers()
                    .get(reqwest::header::CONTENT_RANGE)
                    .and_then(|v| v.to_str().ok())
                    .and_then(content_range_start);
                if start == Some(have) {
                    return Ok((resp, have));
                }
            }
            reqwest::StatusCode::RANGE_NOT_SATISFIABLE => {}
            // The range was ignored (the whole file follows) or refused.
            _ => {
                return whole_file(client, url, resp, repo_path, token)
                    .await
                    .map(|resp| (resp, 0))
            }
        }
    }
    let resp = request_from(client, url, token, 0).await?;
    whole_file(client, url, resp, repo_path, token)
        .await
        .map(|resp| (resp, 0))
}

/// `resp` if it carries a whole file: a 2xx other than 206. `url` is the
/// request's, for `hf_refusal`.
pub(super) async fn whole_file(
    client: &reqwest::Client,
    url: &str,
    resp: reqwest::Response,
    repo_path: &str,
    token: Option<&str>,
) -> IonResult<reqwest::Response> {
    let status = resp.status();
    if status.is_success() && status != reqwest::StatusCode::PARTIAL_CONTENT {
        return Ok(resp);
    }
    Err(hf_refusal(client, url, resp, token, repo_path).await)
}

/// GET a repo file, from byte `from` on when that is above zero.
pub(super) async fn request_from(
    client: &reqwest::Client,
    url: &str,
    token: Option<&str>,
    from: u64,
) -> IonResult<reqwest::Response> {
    let mut req = with_hf_auth(client.get(url), token);
    if from > 0 {
        req = req.header(reqwest::header::RANGE, format!("bytes={from}-"));
    }
    req.send().await.map_err(|_| {
        IonError::upstream(
            "A Hugging Face file request failed. Check your connection and retry the download."
                .into(),
            true,
        )
    })
}

pub(super) fn with_hf_auth(
    request: reqwest::RequestBuilder,
    token: Option<&str>,
) -> reqwest::RequestBuilder {
    match token {
        Some(token) => request.bearer_auth(token),
        None => request,
    }
}

/// How long a refused request waits for `/api/whoami-v2`. Short in tests, so
/// the case of a Hub that never answers stays quick, but well above
/// `CANCEL_POLL`, so a cancel during the wait is seen before it ends.
pub(super) const HF_WHOAMI_TIMEOUT: Duration = if cfg!(test) {
    Duration::from_millis(1500)
} else {
    Duration::from_secs(10)
};

/// The error for an unsuccessful Hugging Face `response` to a GET of `url`.
/// Since at least 2026-12-12 the Hub answers a missing repo and a refused
/// token alike: 401, no `X-Error-Code`, "Invalid username or password.". So a
/// request that sent a token and got such a 401 asks `/api/whoami-v2` once,
/// with the same token, on the host `url` names; the token goes to no other
/// host. A 401 there means the token was refused; any other answer, or none,
/// leaves the mapping as it was.
pub(super) async fn hf_refusal(
    client: &reqwest::Client,
    url: &str,
    response: reqwest::Response,
    token: Option<&str>,
    resource: &str,
) -> IonError {
    let headers = response.headers();
    let ambiguous = response.status() == reqwest::StatusCode::UNAUTHORIZED
        && known_hf_code(headers).is_none()
        && !says_invalid_credentials(headers);
    let token_refused = match token {
        Some(token) if ambiguous => hf_whoami_refuses(client, url, token).await,
        _ => false,
    };
    hf_response_error(&response, token.is_some(), token_refused, resource)
}

/// Whether `/api/whoami-v2` on `url`'s host answers 401 to `token`. A failed
/// or slow request is no answer: false.
pub(super) async fn hf_whoami_refuses(client: &reqwest::Client, url: &str, token: &str) -> bool {
    let Ok(mut whoami) = reqwest::Url::parse(url) else {
        return false;
    };
    whoami.set_path("/api/whoami-v2");
    whoami.set_query(None);
    whoami.set_fragment(None);
    with_hf_auth(client.get(whoami), Some(token))
        .timeout(HF_WHOAMI_TIMEOUT)
        .send()
        .await
        .is_ok_and(|resp| resp.status() == reqwest::StatusCode::UNAUTHORIZED)
}

/// The `X-Error-Code` values ion maps, if `headers` carry one.
pub(super) fn known_hf_code(headers: &reqwest::header::HeaderMap) -> Option<&str> {
    match headers
        .get("x-error-code")
        .and_then(|value| value.to_str().ok())
    {
        Some(code @ ("GatedRepo" | "RepoNotFound" | "RevisionNotFound" | "EntryNotFound")) => {
            Some(code)
        }
        _ => None,
    }
}

/// The message the Hub gave a refused token before 2026-12-12.
pub(super) fn says_invalid_credentials(headers: &reqwest::header::HeaderMap) -> bool {
    headers
        .get("x-error-message")
        .is_some_and(|value| value.as_bytes() == b"Invalid credentials in Authorization header")
}

/// `token_refused`: `/api/whoami-v2` refused the request's token.
pub(super) fn hf_response_error(
    response: &reqwest::Response,
    authenticated: bool,
    token_refused: bool,
    resource: &str,
) -> IonError {
    use reqwest::StatusCode;

    let status = response.status();
    let headers = response.headers();
    let error_code = headers.get("x-error-code");
    let known_code = known_hf_code(headers);
    let credentials_refused = || token_refused || says_invalid_credentials(headers);
    let not_found = || {
        IonError::not_found(format!(
        "Hugging Face could not find {resource}: it may be missing, private or gated. Check the repository ID and your access in Settings."
    ))
    };
    let error = match (known_code, status) {
        (Some("GatedRepo"), _) if authenticated => IonError::dependency(format!(
            "Access to {resource} is gated. Request access or accept the license on the Hugging Face model page, then retry."
        )),
        (Some("GatedRepo"), _) => IonError::dependency(format!(
            "Access to {resource} is gated. Sign in on the Hugging Face model page, request access, and save your token in Settings."
        )),
        (Some("RepoNotFound"), _) => not_found(),
        (Some("RevisionNotFound" | "EntryNotFound"), _) => IonError::not_found(format!(
            "Hugging Face could not find the requested revision or file for {resource}. Check the model page and retry the download."
        )),
        (_, StatusCode::UNAUTHORIZED) if credentials_refused() => IonError::dependency(
            "The Hugging Face token was refused. Sign in again and update the token in Settings or its environment variable.".into()
        ),
        (_, StatusCode::UNAUTHORIZED) if error_code.is_none() => not_found(),
        (_, StatusCode::NOT_FOUND) => not_found(),
        (_, StatusCode::FORBIDDEN | StatusCode::UNAUTHORIZED) => IonError::upstream(format!(
            "Hugging Face denied access to {resource}. Check repository access and token permissions in Settings."
        ), false),
        _ => IonError::upstream(
            format!("Hugging Face returned status {} for {resource}. Retry the download or check the model page.", status.as_u16()),
            status.is_server_error() || matches!(status, StatusCode::REQUEST_TIMEOUT | StatusCode::TOO_MANY_REQUESTS | StatusCode::PARTIAL_CONTENT),
        ),
    };
    let mut details = serde_json::Map::new();
    details.insert("upstream_status".into(), status.as_u16().into());
    if let Some(code) = known_code {
        details.insert("hf_error_code".into(), code.into());
    }
    error.with_details(details)
}

/// First byte of a partial response: "bytes 1000-1999/2000" → 1000.
pub(super) fn content_range_start(value: &str) -> Option<u64> {
    value
        .strip_prefix("bytes ")?
        .split('-')
        .next()?
        .trim()
        .parse()
        .ok()
}
