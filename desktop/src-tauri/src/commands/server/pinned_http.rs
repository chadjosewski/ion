//! One authenticated HTTP exchange on an already ownership-verified TCP stream.
use http_body_util::{BodyExt, Empty, Limited};
use hyper::{body::Bytes, client::conn::http1, Request};
use hyper_util::rt::TokioIo;
use tokio::net::TcpStream;

#[derive(Clone, Copy)]
pub(super) enum Target {
    Models,
    Slots,
}

pub(super) const SLOTS_LIMIT: usize = 1024 * 1024;

pub(super) async fn send_target(
    stream: TcpStream,
    host: &str,
    port: u16,
    key: &str,
    target: Target,
) -> Option<Reply> {
    match target {
        Target::Models => send_on_stream(stream, host, port, key).await,
        Target::Slots => get_on_stream(stream, host, port, "/slots", Some(key)).await,
    }
}

#[derive(Debug)]
pub(super) struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
}

pub(super) async fn send_on_stream(
    stream: TcpStream,
    host: &str,
    port: u16,
    key: &str,
) -> Option<Reply> {
    get_on_stream(stream, host, port, "/v1/models", Some(key)).await
}

#[cfg(windows)]
pub(super) async fn healthy_on_stream(stream: TcpStream, host: &str, port: u16) -> bool {
    get_on_stream(stream, host, port, "/health", None)
        .await
        .is_some_and(|reply| (200..300).contains(&reply.status))
}

async fn get_on_stream(
    stream: TcpStream,
    host: &str,
    port: u16,
    path: &'static str,
    key: Option<&str>,
) -> Option<Reply> {
    let (mut sender, connection) = http1::handshake(TokioIo::new(stream)).await.ok()?;
    let mut request = Request::builder()
        .method("GET")
        .uri(path)
        .header(hyper::header::HOST, super::host_port(host, port))
        .header(hyper::header::CONNECTION, "close");
    if let Some(key) = key {
        let mut authorization =
            hyper::header::HeaderValue::from_str(&format!("Bearer {key}")).ok()?;
        authorization.set_sensitive(true);
        request = request.header(hyper::header::AUTHORIZATION, authorization);
    }
    let request = request.body(Empty::<Bytes>::new()).ok()?;
    let exchange = async move {
        let response = sender.send_request(request).await.ok()?;
        let status = response.status().as_u16();
        let body = if response.status().is_success() {
            Limited::new(
                response.into_body(),
                if path == "/slots" {
                    SLOTS_LIMIT
                } else {
                    super::MODEL_LIST_LIMIT
                },
            )
            .collect()
            .await
            .ok()?
            .to_bytes()
            .to_vec()
        } else {
            Vec::new()
        };
        Some(Reply { status, body })
    };
    // Both futures belong to the outer deadline. Dropping/cancelling a probe
    // drops its socket too; no detached connection task or pool can reconnect.
    let (reply, _) = tokio::join!(exchange, connection);
    reply
}
