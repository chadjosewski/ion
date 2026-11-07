//! One authenticated HTTP exchange on an already ownership-verified TCP stream.
use http_body_util::{BodyExt, Empty, Limited};
use hyper::{body::Bytes, client::conn::http1, Request};
use hyper_util::rt::TokioIo;
use tokio::net::TcpStream;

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
    let (mut sender, connection) = http1::handshake(TokioIo::new(stream)).await.ok()?;
    let mut authorization = hyper::header::HeaderValue::from_str(&format!("Bearer {key}")).ok()?;
    authorization.set_sensitive(true);
    let request = Request::builder()
        .method("GET")
        .uri("/v1/models")
        .header(hyper::header::HOST, super::host_port(host, port))
        .header(hyper::header::AUTHORIZATION, authorization)
        .header(hyper::header::CONNECTION, "close")
        .body(Empty::<Bytes>::new())
        .ok()?;
    let exchange = async move {
        let response = sender.send_request(request).await.ok()?;
        let status = response.status().as_u16();
        let body = if response.status().is_success() {
            Limited::new(response.into_body(), super::MODEL_LIST_LIMIT)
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
