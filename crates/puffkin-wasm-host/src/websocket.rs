use std::{sync::Arc, time::Duration};

use futures::{SinkExt, StreamExt};
use puffkin_auth::{WebSocketError, open_websocket};
use puffkin_core::plugin::permissions::HTTP_OUTBOUND;
use puffkin_plugin_runtime::failure_message;
use reqwest::{
    Upgraded, Url,
    header::{Entry, HOST, HeaderMap, HeaderName, HeaderValue},
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::{Mutex, Notify, mpsc, oneshot},
    time::timeout,
};
use tokio_tungstenite::{WebSocketStream, tungstenite::Message};
use wasmtime::component::{Accessor, HasSelf, Resource};

use crate::{
    AccessorExt,
    puffkin::plugin::websocket::{
        Host, HostWebsocket, HostWebsocketWithStore, Websocket, WebsocketMessage,
    },
    services::ServiceAddresses,
    state::PluginHostState,
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// How long the other side has to confirm that the connection closes.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_MESSAGE_BYTES: usize = 4 * 1024 * 1024;
/// While this many received messages wait for the plugin, nothing more is read.
const MAX_WAITING_MESSAGES: usize = 16;
const MAX_HEADERS: usize = 100;

const CLOSED: &str = "the connection is closed";

type Received = Result<WebsocketMessage, String>;

struct Outgoing {
    message: Message,
    sent: oneshot::Sender<Result<(), String>>,
}

/// The plugin's end of a connection. A task reads and writes, so that pings are answered while the
/// plugin does something else.
pub struct Connection {
    outgoing: mpsc::Sender<Outgoing>,
    received: Mutex<mpsc::Receiver<Received>>,
    closing: Arc<Notify>,
}

impl Connection {
    fn start<S>(socket: WebSocketStream<S>) -> Self
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let (outgoing, to_send) = mpsc::channel(1);
        let (receive, received) = mpsc::channel(MAX_WAITING_MESSAGES);
        let closing = Arc::new(Notify::new());
        drop(tokio::spawn(run(
            socket,
            to_send,
            receive,
            Arc::clone(&closing),
        )));
        Self {
            outgoing,
            received: Mutex::new(received),
            closing,
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.closing.notify_one();
    }
}

async fn run<S: AsyncRead + AsyncWrite + Unpin>(
    socket: WebSocketStream<S>,
    mut to_send: mpsc::Receiver<Outgoing>,
    receive: mpsc::Sender<Received>,
    closing: Arc<Notify>,
) {
    let (mut sink, mut stream) = socket.split();
    // At the same time, because the other side may only read on once we have read something.
    let read = async {
        while let Some(message) = stream.next().await {
            let message = match message {
                Ok(Message::Text(text)) => Ok(WebsocketMessage::Text(text.as_str().to_owned())),
                Ok(Message::Binary(bytes)) => Ok(WebsocketMessage::Binary(bytes.into())),
                Ok(Message::Close(_)) => break,
                // Reading on sends the answer to a ping.
                Ok(_) => continue,
                Err(error) => Err(error.to_string()),
            };
            if receive.send(message).await.is_err() {
                break;
            }
        }
    };
    let write = async {
        while let Some(Outgoing { message, sent }) = to_send.recv().await {
            let result = sink.send(message).await;
            let _ = sent.send(result.map_err(|error| error.to_string()));
        }
    };
    tokio::select! {
        () = read => {}
        () = write => {}
        () = closing.notified() => {}
    }
    // The plugin learns about it now and not when the other side has confirmed it.
    drop((receive, to_send));
    let _ = timeout(CLOSE_TIMEOUT, async {
        if sink.close().await.is_ok() {
            while let Some(Ok(_)) = stream.next().await {}
        }
    })
    .await;
}

pub fn header_map(headers: Vec<(String, String)>) -> Result<HeaderMap, String> {
    if headers.len() > MAX_HEADERS {
        return Err(format!("there are more than {MAX_HEADERS} headers"));
    }
    let mut map = HeaderMap::new();
    for (name, value) in headers {
        let (Ok(header), Ok(value)) = (
            HeaderName::try_from(&name),
            HeaderValue::try_from(value.as_str()),
        ) else {
            return Err(format!("the header {name:?} is invalid"));
        };
        map.append(header, value);
    }
    Ok(map)
}

pub async fn open(url: Url, headers: HeaderMap) -> Result<WebSocketStream<Upgraded>, String> {
    open_websocket(url, headers, MAX_MESSAGE_BYTES)
        .await
        .map_err(|error| match error {
            // The URL can be a secret, and plugins log what went wrong.
            WebSocketError::Http(error) => failure_message(&error.without_url().into()),
            error => error.to_string(),
        })
}

/// Opens a connection for a plugin that is not one to a service.
async fn open_elsewhere(
    url: &str,
    headers: Vec<(String, String)>,
    services: ServiceAddresses,
) -> Result<WebSocketStream<Upgraded>, String> {
    let mut url = Url::parse(url).map_err(|error| format!("the URL is invalid: {error}"))?;
    let mut headers = header_map(headers)?;
    if let (Some(host), Some(port)) = (url.host_str(), url.port_or_known_default()) {
        let address = services.check(host, port, url.scheme() == "wss").await;
        if let Some(address) = address.map_err(|error| error.to_string())? {
            if let Entry::Vacant(name) = headers.entry(HOST) {
                let host = HeaderValue::try_from(format!("{host}:{port}"));
                name.insert(host.map_err(|error| error.to_string())?);
            }
            url.set_ip_host(address.ip())
                .map_err(|()| "the URL is invalid")?;
        }
    }
    open(url, headers).await
}

/// Hands the connection to the plugin once it is there, unless that takes too long.
pub async fn start(
    accessor: &Accessor<PluginHostState, HasSelf<PluginHostState>>,
    opened: impl Future<Output = Result<WebSocketStream<Upgraded>, String>>,
) -> wasmtime::Result<Result<Resource<Websocket>, String>> {
    let unloading = accessor.with(|mut host| host.get().unloading.clone());
    let opened = timeout(CONNECT_TIMEOUT, opened);
    let socket = match unloading.run_until_cancelled(opened).await {
        Some(Ok(Ok(socket))) => socket,
        Some(Ok(Err(error))) => return Ok(Err(error)),
        Some(Err(_)) => return Ok(Err("it took too long".to_owned())),
        None => return Ok(Err("the plugin is being unloaded".to_owned())),
    };
    let connection = Arc::new(Connection::start(socket));
    accessor.add_res(connection).map(Ok)
}

impl HostWebsocketWithStore<PluginHostState> for HasSelf<PluginHostState> {
    async fn connect(
        accessor: &Accessor<PluginHostState, Self>,
        url: String,
        headers: Vec<(String, String)>,
    ) -> wasmtime::Result<Result<Resource<Websocket>, String>> {
        let (is_allowed, services) = accessor.with(|mut host| {
            let hooks = &host.get().wasi_http_hooks;
            (hooks.allow_outbound, hooks.services.clone())
        });
        if !is_allowed {
            return Ok(Err(format!(
                "the plugin needs the permission {HTTP_OUTBOUND}"
            )));
        }
        start(accessor, open_elsewhere(&url, headers, services)).await
    }

    async fn send(
        accessor: &Accessor<PluginHostState, Self>,
        socket: Resource<Websocket>,
        message: WebsocketMessage,
    ) -> wasmtime::Result<Result<(), String>> {
        let connection = accessor.get_res(&socket)?;
        let message = match message {
            WebsocketMessage::Text(text) => Message::text(text),
            WebsocketMessage::Binary(bytes) => Message::binary(bytes),
        };
        if message.len() > MAX_MESSAGE_BYTES {
            return Ok(Err(format!(
                "the message has more than {MAX_MESSAGE_BYTES} bytes"
            )));
        }
        let (sent, result) = oneshot::channel();
        // If the connection has closed, the message is dropped, and `sent` along with it.
        let _ = connection.outgoing.send(Outgoing { message, sent }).await;
        Ok(result.await.unwrap_or_else(|_| Err(CLOSED.to_owned())))
    }

    async fn receive(
        accessor: &Accessor<PluginHostState, Self>,
        socket: Resource<Websocket>,
    ) -> wasmtime::Result<Result<Option<WebsocketMessage>, String>> {
        let connection = accessor.get_res(&socket)?;
        let unloading = accessor.with(|mut host| host.get().unloading.clone());
        let next = async { connection.received.lock().await.recv().await };
        Ok(unloading
            .run_until_cancelled(next)
            .await
            .flatten()
            .transpose())
    }

    async fn close(
        accessor: &Accessor<PluginHostState, Self>,
        socket: Resource<Websocket>,
    ) -> wasmtime::Result<()> {
        let connection = accessor.get_res(&socket)?;
        connection.closing.notify_one();
        connection.outgoing.closed().await;
        Ok(())
    }
}

impl HostWebsocket for PluginHostState {
    fn drop(&mut self, socket: Resource<Websocket>) -> wasmtime::Result<()> {
        self.drop(socket)
    }
}

impl Host for PluginHostState {}

#[cfg(test)]
mod tests {
    use tokio::io::DuplexStream;
    use tokio_tungstenite::tungstenite::protocol::Role;

    use super::*;

    async fn connection(buffer: usize) -> (Connection, WebSocketStream<DuplexStream>) {
        let (ours, theirs) = tokio::io::duplex(buffer);
        let ours = WebSocketStream::from_raw_socket(ours, Role::Client, None).await;
        let theirs = WebSocketStream::from_raw_socket(theirs, Role::Server, None).await;
        (Connection::start(ours), theirs)
    }

    #[tokio::test(start_paused = true)]
    async fn only_a_few_messages_wait_for_the_plugin() {
        let (connection, mut peer) = connection(16).await;
        let mut sent = 0;
        let send = async {
            while peer.send(Message::text(sent.to_string())).await.is_ok() {
                sent += 1;
            }
        };
        assert!(timeout(CLOSE_TIMEOUT, send).await.is_err());
        // One more is read and waits for its place, and some fit into the buffers.
        assert!((MAX_WAITING_MESSAGES..MAX_WAITING_MESSAGES + 16).contains(&sent));
        for expected in 0..sent {
            let message = connection.received.lock().await.recv().await;
            assert!(
                matches!(message, Some(Ok(WebsocketMessage::Text(text))) if text == expected.to_string())
            );
        }
    }

    /// Such as when the plugin is unloaded while it sends.
    #[tokio::test(start_paused = true)]
    async fn a_dropped_connection_ends_though_nobody_reads_it() {
        let (connection, mut peer) = connection(16).await;
        let (sent, result) = oneshot::channel();
        let message = Message::binary(vec![0; 1024]);
        let outgoing = Outgoing { message, sent };
        assert!(connection.outgoing.send(outgoing).await.is_ok());
        assert!(timeout(CLOSE_TIMEOUT, result).await.is_err());
        drop(connection);
        tokio::time::sleep(CLOSE_TIMEOUT * 2).await;
        // Only what was in the buffer is left, and then the stream is over.
        assert!(matches!(peer.next().await, Some(Err(_))));
    }
}
