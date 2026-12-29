//! WebSocket connections to other servers
//!
//! They need the permission [`HTTP_OUTBOUND`](crate::permissions::HTTP_OUTBOUND)
//!
//! ```rust,ignore
//! scheduler::spawn(async {
//!     let headers = vec![("User-Agent".into(), "my-plugin".into())];
//!     let socket = match WebSocket::connect("wss://example.com/live".into(), headers).await {
//!         Ok(socket) => socket,
//!         Err(error) => return tracing::warn!("Cannot connect: {error}"),
//!     };
//!     let _ = socket.send(WebsocketMessage::Text("hello".into())).await;
//!     while let Ok(Some(message)) = socket.receive().await {
//!         if let WebsocketMessage::Text(text) = message {
//!             tracing::info!("Received {text}");
//!         }
//!     }
//! });
//! ```
//!
//! Connect and receive in a task of its own, as [`scheduler::spawn`](crate::scheduler::spawn)
//! starts it. The server stands still for a while when a callback waits
//!
//! To send from somewhere else while the task receives, share the connection with an [`Rc`] or
//! [`Arc`]. It closes with [`close`](WebSocket::close) or once nothing holds it any more
//!
//! # Without a message for a long time
//!
//! The server answers pings by itself and does not send any. `receive` fails after about a minute
//! if the other side cannot be reached any more, but keeps waiting if only the program there hangs.
//! Let both sides say something every now and then if that matters
//!
//! [`Rc`]: std::rc::Rc
//! [`Arc`]: std::sync::Arc

pub use crate::host::websocket::{Websocket as WebSocket, WebsocketMessage};
