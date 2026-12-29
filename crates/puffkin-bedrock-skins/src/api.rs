//! The API that converts skins and has them signed by Mojang, because Java clients don't load
//! others. It speaks the protocol of `GeyserMC`'s Global API.

use std::time::Duration;

use futures::{SinkExt, StreamExt};
use puffkin_auth::{WebSocketError, open_websocket};
use puffkin_core::net::bedrock::skin::SkinLogin;
use puffkin_protocol::Property;
use reqwest::{Url, header::HeaderMap};
use serde_json::{Value, json};
use thiserror::Error;
use tokio_tungstenite::tungstenite::{self, Message};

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
    Connect(#[from] WebSocketError),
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
}

impl SkinApi {
    pub fn new(url: &str) -> Result<Self, ApiError> {
        let url = Url::parse(url).map_err(|_| ApiError::InvalidUrl)?;
        match url.scheme() {
            "wss" => Ok(Self { url }),
            "ws" if is_this_machine(&url) => Ok(Self { url }),
            _ => Err(ApiError::InvalidUrl),
        }
    }

    /// Converts the skin from a login to `textures` for the Java profile.
    pub async fn convert(&self, login: &SkinLogin) -> Result<Property, ApiError> {
        tokio::time::timeout(RESULT_TIMEOUT, self.exchange(login))
            .await
            .map_err(|_| ApiError::TimedOut)?
    }

    async fn exchange(&self, login: &SkinLogin) -> Result<Property, ApiError> {
        let mut socket =
            open_websocket(self.url.clone(), HeaderMap::new(), MAX_MESSAGE_BYTES).await?;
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
