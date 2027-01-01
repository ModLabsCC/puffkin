//! A plugin that asks a service in every way that plugins can think of, for the tests of the host

// The component exports only link on wasm, so on native targets this example is empty
#![cfg(target_family = "wasm")]

use std::net::TcpStream;

use puffkin_plugin_api::{
    IpcMessage, Plugin, PluginId, PluginMetadata, Result, WebSocket, WebsocketMessage, permissions,
    register_plugin, services::ServiceRequest,
};
use wasip3::{
    http::{
        client,
        types::{Fields, Request, Scheme},
    },
    wit_future,
};

/// What the crate of a host would have
mod cloud {
    use puffkin_plugin_api::Service;

    pub const NETWORK: &str = "cloud.network";
    pub const CLOUD: Service = Service::new("cloud");
}

use cloud::CLOUD;

struct Fixture;

/// Loads a page without the service
async fn load(authority: &str) -> Result<u16> {
    let (_, trailers) = wit_future::new(|| Ok(None));
    let (request, _sent) = Request::new(Fields::new(), None, trailers, None);
    (request.set_scheme(Some(&Scheme::Http)))
        .and_then(|()| request.set_authority(Some(authority)))
        .and_then(|()| request.set_path_with_query(Some("/")))
        .map_err(|()| "this is not an address".to_owned())?;
    let response = client::send(request).await;
    let response = response.map_err(|error| error.to_string())?;
    Ok(response.get_status_code())
}

impl Plugin for Fixture {
    fn new() -> Self {
        Self
    }

    fn metadata(&self) -> PluginMetadata {
        PluginMetadata {
            name: "service-fixture".into(),
            version: "0.0.0".into(),
            authors: Vec::new(),
            description: "Uses a service for tests".into(),
            dependencies: Vec::new(),
            permissions: vec![
                cloud::NETWORK.into(),
                permissions::HTTP_OUTBOUND.into(),
                permissions::NETWORK_TCP.into(),
                permissions::NETWORK_DNS.into(),
            ],
        }
    }

    async fn handle_ipc_message(&self, order: PluginId, message: IpcMessage) -> Result<IpcMessage> {
        let text = String::from_utf8_lossy(&message).into_owned();
        let answer = match &*order {
            "is-available" => CLOUD.is_available().to_string(),
            "get" => {
                let answer = CLOUD.get(text).await?;
                let body = String::from_utf8_lossy(&answer.body);
                format!("{} {body}", answer.status)
            }
            "post" => {
                let request = ServiceRequest::new("POST", "/echo").body(message);
                String::from_utf8_lossy(&CLOUD.send(request).await?.body).into_owned()
            }
            "header" => {
                let request = ServiceRequest::new("GET", "/").header(&text, "forged");
                CLOUD.send(request).await?.status.to_string()
            }
            "method" => {
                let request = ServiceRequest::new(&text, "/");
                CLOUD.send(request).await?.status.to_string()
            }
            "connect" => {
                let socket = CLOUD.connect(text).await?;
                match socket.receive().await? {
                    Some(WebsocketMessage::Text(text)) => text,
                    other => format!("{other:?}"),
                }
            }
            "load-elsewhere" => load(&text).await?.to_string(),
            "connect-elsewhere" => {
                WebSocket::connect(text, Vec::new()).await?;
                String::new()
            }
            "tcp" => {
                TcpStream::connect(text).map_err(|error| error.to_string())?;
                String::new()
            }
            _ => return Err(format!("cannot {order}")),
        };
        Ok(answer.into())
    }
}

register_plugin!(Fixture);
