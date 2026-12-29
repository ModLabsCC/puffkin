//! Outgoing WebSocket connections over the HTTP client.

use std::{sync::LazyLock, time::Duration};

use reqwest::{
    Client, StatusCode, Upgraded, Url,
    header::{
        CONNECTION, HeaderMap, SEC_WEBSOCKET_ACCEPT, SEC_WEBSOCKET_KEY, SEC_WEBSOCKET_VERSION,
        UPGRADE,
    },
    redirect::Policy,
};
use thiserror::Error;
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        handshake::{client::generate_key, derive_accept_key},
        protocol::{Role, WebSocketConfig},
    },
};

use crate::build_client;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// A WebSocket needs HTTP/1.1. A redirect could lead to a host that the caller does not allow.
static CLIENT: LazyLock<Client> = LazyLock::new(|| {
    build_client(|builder| {
        builder
            .connect_timeout(CONNECT_TIMEOUT)
            .http1_only()
            .redirect(Policy::none())
    })
    .unwrap_or_default()
});

#[derive(Debug, Error)]
pub enum WebSocketError {
    #[error("the URL has to start with ws:// or wss://")]
    InvalidUrl,
    #[error("{0}")]
    Http(#[from] reqwest::Error),
    #[error("it answered with status {0} and not as a WebSocket")]
    NoWebSocket(StatusCode),
}

/// Connects to a `ws://` or `wss://` address. The connection fails when the other side sends a
/// message with more than `max_message_bytes`.
pub async fn open_websocket(
    mut url: Url,
    mut headers: HeaderMap,
    max_message_bytes: usize,
) -> Result<WebSocketStream<Upgraded>, WebSocketError> {
    let scheme = match url.scheme() {
        "wss" => "https",
        "ws" => "http",
        _ => return Err(WebSocketError::InvalidUrl),
    };
    url.set_scheme(scheme)
        .map_err(|()| WebSocketError::InvalidUrl)?;
    for ours in [
        CONNECTION,
        UPGRADE,
        SEC_WEBSOCKET_VERSION,
        SEC_WEBSOCKET_KEY,
    ] {
        headers.remove(ours);
    }
    let key = generate_key();
    let response = CLIENT
        .get(url)
        .headers(headers)
        .header(CONNECTION, "Upgrade")
        .header(UPGRADE, "websocket")
        .header(SEC_WEBSOCKET_VERSION, "13")
        .header(SEC_WEBSOCKET_KEY, &key)
        .send()
        .await?;
    let accepts = (response.headers().get(SEC_WEBSOCKET_ACCEPT))
        .is_some_and(|accept| accept.as_bytes() == derive_accept_key(key.as_bytes()).as_bytes());
    if response.status() != StatusCode::SWITCHING_PROTOCOLS || !accepts {
        return Err(WebSocketError::NoWebSocket(response.status()));
    }
    let config = WebSocketConfig::default()
        .max_message_size(Some(max_message_bytes))
        .max_frame_size(Some(max_message_bytes));
    let stream = response.upgrade().await?;
    Ok(WebSocketStream::from_raw_socket(stream, Role::Client, Some(config)).await)
}
