//! The API that converts skins and has them signed by Mojang, because Java clients don't load
//! others. It speaks the protocol of `GeyserMC`'s Global API.

use std::time::Duration;

use futures::{SinkExt, StreamExt};
use puffkin_core::net::bedrock::skin::SkinLogin;
use puffkin_protocol::Property;
use reqwest::{
    StatusCode, Url,
    header::{CONNECTION, SEC_WEBSOCKET_ACCEPT, SEC_WEBSOCKET_KEY, SEC_WEBSOCKET_VERSION, UPGRADE},
};
use serde_json::{Value, json};
use thiserror::Error;
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        self, Message,
        handshake::{client::generate_key, derive_accept_key},
        protocol::{Role, WebSocketConfig},
    },
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Signing a skin takes a while, and others may be waiting for it as well.
const RESULT_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_MESSAGE_BYTES: usize = 1024 * 1024;
/// Errors go to the log.
const MAX_ERROR_LENGTH: usize = 200;

/// The longest property and signature that Java clients read.
const MAX_VALUE_LENGTH: usize = 32767;
const MAX_SIGNATURE_LENGTH: usize = 1024;

// The events of the protocol that matter here
const READY: i64 = 0;
const RESULT: i64 = 3;
const FAILURE: i64 = 5;

/// None of these may contain what was sent, because those are credentials.
#[derive(Debug, Error)]
pub enum ApiError {
    #[error("the URL has to start with wss://")]
    InvalidUrl,
    #[error("{0}")]
    Http(#[from] reqwest::Error),
    #[error("it answered with status {0} and not as a WebSocket")]
    NoWebSocket(StatusCode),
    #[error("{0}")]
    WebSocket(#[from] Box<tungstenite::Error>),
    #[error("it sent an invalid message")]
    InvalidMessage,
    #[error("it closed the connection")]
    Closed,
    #[error("it took too long")]
    TimedOut,
    #[error("{0}")]
    Failed(String),
}

impl From<tungstenite::Error> for ApiError {
    fn from(error: tungstenite::Error) -> Self {
        Box::new(error).into()
    }
}

pub struct SkinApi {
    url: Url,
    client: reqwest::Client,
}

impl SkinApi {
    pub fn new(url: &str) -> Result<Self, ApiError> {
        let mut url = Url::parse(url).map_err(|_| ApiError::InvalidUrl)?;
        let scheme = match url.scheme() {
            "wss" => "https",
            "ws" if is_this_machine(&url) => "http",
            _ => return Err(ApiError::InvalidUrl),
        };
        url.set_scheme(scheme).map_err(|()| ApiError::InvalidUrl)?;
        let client = puffkin_auth::build_client(|builder| {
            builder
                .connect_timeout(CONNECT_TIMEOUT)
                .http1_only()
                .redirect(reqwest::redirect::Policy::none())
        })?;
        Ok(Self { url, client })
    }

    /// Converts the skin from a login to `textures` for the Java profile.
    pub async fn convert(&self, login: &SkinLogin) -> Result<Property, ApiError> {
        tokio::time::timeout(RESULT_TIMEOUT, self.exchange(login))
            .await
            .map_err(|_| ApiError::TimedOut)?
    }

    async fn exchange(&self, login: &SkinLogin) -> Result<Property, ApiError> {
        let mut socket = self.connect().await?;
        let mut sent = false;
        while let Some(message) = socket.next().await {
            let Message::Text(text) = message? else {
                continue;
            };
            let event: Value = serde_json::from_str(&text).map_err(|_| ApiError::InvalidMessage)?;
            match event["event_id"].as_i64().ok_or(ApiError::InvalidMessage)? {
                READY if !sent => {
                    sent = true;
                    let upload = json!({
                        "token": login.token,
                        "client_data": login.client_data,
                    });
                    socket.send(Message::text(upload.to_string())).await?;
                }
                RESULT => return result(&event, &login.xuid),
                FAILURE => return Err(failure(&event)),
                _ => {}
            }
        }
        Err(ApiError::Closed)
    }

    async fn connect(&self) -> Result<WebSocketStream<reqwest::Upgraded>, ApiError> {
        let key = generate_key();
        let response = self
            .client
            .get(self.url.clone())
            .header(CONNECTION, "Upgrade")
            .header(UPGRADE, "websocket")
            .header(SEC_WEBSOCKET_VERSION, "13")
            .header(SEC_WEBSOCKET_KEY, &key)
            .send()
            .await?;
        let accepts = (response.headers().get(SEC_WEBSOCKET_ACCEPT)).is_some_and(|accept| {
            accept.as_bytes() == derive_accept_key(key.as_bytes()).as_bytes()
        });
        if response.status() != StatusCode::SWITCHING_PROTOCOLS || !accepts {
            return Err(ApiError::NoWebSocket(response.status()));
        }
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_MESSAGE_BYTES))
            .max_frame_size(Some(MAX_MESSAGE_BYTES));
        let stream = response.upgrade().await?;
        Ok(WebSocketStream::from_raw_socket(stream, Role::Client, Some(config)).await)
    }
}

fn is_this_machine(url: &Url) -> bool {
    matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
}

fn result(event: &Value, xuid: &str) -> Result<Property, ApiError> {
    let is_same_player = match &event["xuid"] {
        Value::String(of) => of == xuid,
        Value::Number(of) => of.to_string() == xuid,
        _ => false,
    };
    if !is_same_player {
        return Err(ApiError::InvalidMessage);
    }
    if event["success"] != true {
        return Err(failure(event));
    }
    let data = &event["data"];
    match (data["value"].as_str(), data["signature"].as_str()) {
        (Some(value), Some(signature)) => textures(value, signature),
        _ => None,
    }
    .ok_or(ApiError::InvalidMessage)
}

fn failure(event: &Value) -> ApiError {
    let message = event["message"].as_str().unwrap_or("it failed");
    ApiError::Failed(message.chars().take(MAX_ERROR_LENGTH).collect())
}

/// The property for a Java profile, or `None` if Java clients could not read it.
pub fn textures(value: &str, signature: &str) -> Option<Property> {
    let is_valid = |text: &str, max: usize| (1..=max).contains(&text.trim().len());
    (is_valid(value, MAX_VALUE_LENGTH) && is_valid(signature, MAX_SIGNATURE_LENGTH)).then(|| {
        Property {
            name: "textures".into(),
            value: value.into(),
            signature: Some(signature.into()),
        }
    })
}
