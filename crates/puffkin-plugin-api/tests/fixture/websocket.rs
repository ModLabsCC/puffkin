//! A plugin that does with a WebSocket what it is told by messages, for the tests of the host

// The component exports only link on wasm, so on native targets this example is empty
#![cfg(target_family = "wasm")]

use std::sync::{Arc, Mutex, PoisonError};

use puffkin_plugin_api::{
    Context, IpcMessage, Plugin, PluginId, PluginMetadata, Result, WebSocket, WebsocketMessage,
    permissions, register_plugin, scheduler,
};

struct Fixture {
    socket: Mutex<Option<Arc<WebSocket>>>,
}

impl Fixture {
    fn replace(&self, socket: Option<WebSocket>) {
        *self.socket.lock().unwrap_or_else(PoisonError::into_inner) = socket.map(Arc::new);
    }

    fn socket(&self) -> Result<Arc<WebSocket>> {
        let socket = self.socket.lock().unwrap_or_else(PoisonError::into_inner);
        socket.clone().ok_or_else(|| "not connected".into())
    }
}

impl Plugin for Fixture {
    fn new() -> Self {
        Self {
            socket: Mutex::new(None),
        }
    }

    fn metadata(&self) -> PluginMetadata {
        PluginMetadata {
            name: "websocket-fixture".into(),
            version: "0.0.0".into(),
            authors: Vec::new(),
            description: "Uses WebSockets for tests".into(),
            dependencies: Vec::new(),
            permissions: vec![permissions::HTTP_OUTBOUND.into()],
        }
    }

    async fn handle_ipc_message(&self, order: PluginId, message: IpcMessage) -> Result<IpcMessage> {
        let text = String::from_utf8_lossy(&message).into_owned();
        match &*order {
            "connect" => {
                let headers = vec![("X-Fixture".into(), "yes".into())];
                self.replace(Some(WebSocket::connect(text, headers).await?));
            }
            "send-text" => {
                let message = WebsocketMessage::Text(text);
                self.socket()?.send(message).await?;
            }
            "send-binary" => {
                let message = WebsocketMessage::Binary(message);
                self.socket()?.send(message).await?;
            }
            "receive" => {
                return Ok(match self.socket()?.receive().await? {
                    Some(WebsocketMessage::Text(text)) => format!("text {text}").into(),
                    Some(WebsocketMessage::Binary(bytes)) => [b"binary ", &*bytes].concat(),
                    None => b"closed".to_vec(),
                });
            }
            "receive-in-a-task" => {
                let socket = self.socket()?;
                scheduler::spawn(async move {
                    while let Ok(Some(_)) = socket.receive().await {}
                    let _ = socket
                        .send(WebsocketMessage::Text("task ends".into()))
                        .await;
                });
            }
            "close" => self.socket()?.close().await,
            "drop" => self.replace(None),
            _ => return Err(format!("cannot {order}")),
        }
        Ok(Vec::new())
    }

    async fn on_unload(&self, _context: Context) -> Result<()> {
        if let Ok(socket) = self.socket() {
            let _ = socket.send(WebsocketMessage::Text("unload".into())).await;
        }
        Ok(())
    }
}

register_plugin!(Fixture);
