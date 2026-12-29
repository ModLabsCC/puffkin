//! Runs `websocket_fixture` of `puffkin-plugin-api` on the real host against a WebSocket server on
//! this machine.
//!
//! The fixture is compiled for `wasm32-wasip3`, so the first run needs
//! `rustup target add wasm32-wasip3`

// The Android emulator job has no cargo to build the fixture with
#![cfg(not(target_os = "android"))]

use std::{error::Error, path::PathBuf, process::Command, sync::Arc};

use futures::{SinkExt, StreamExt};
use puffkin_config::AdvancedConfiguration;
use puffkin_core::{content::Content, plugin::PluginId, server::Server};
use puffkin_test_support::{HANG_TIMEOUT, server_with};
use puffkin_wasm_host::{LinkFn, WasmPluginLoader};
use tempfile::TempDir;
use tokio::{
    net::{TcpListener, TcpStream},
    time::timeout,
};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        Message,
        handshake::server::{ErrorResponse, Request, Response},
    },
};

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

const LINKS: &[LinkFn] = &[
    puffkin_wasm_link_events::link,
    puffkin_wasm_link_player::link,
    puffkin_wasm_link_world::link,
];
const PERMISSION: &str = "http.outbound";
const MAX_MESSAGE_BYTES: usize = 4 * 1024 * 1024;

fn build_fixture() -> TestResult<PathBuf> {
    let target_dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("component-fixture");
    let status = Command::new(env!("CARGO"))
        .args([
            "build",
            "--package",
            "puffkin-plugin-api",
            "--locked",
            "--example",
            "websocket_fixture",
            "--target",
            "wasm32-wasip3",
            "--target-dir",
        ])
        .arg(&target_dir)
        .status()?;
    if !status.success() {
        return Err("building the fixture failed".into());
    }
    Ok(target_dir.join("wasm32-wasip3/debug/examples/websocket_fixture.wasm"))
}

/// A server with the plugin, and something for it to connect to.
struct Setup {
    server: Arc<Server>,
    plugin: PluginId,
    listener: TcpListener,
    _folder: TempDir,
}

impl Setup {
    async fn new(configure: impl FnOnce(&mut AdvancedConfiguration)) -> TestResult<Self> {
        let folder = tempfile::tempdir()?;
        // The host caches compiled plugins next to them, and other tests run at the same time.
        let path = folder.path().join("fixture.wasm");
        std::fs::copy(build_fixture()?, &path)?;
        let server = server_with(&folder, Content::EMPTY, configure).await?;
        let manager = &server.plugin_manager;
        let loader = Arc::new(WasmPluginLoader::new(LINKS));
        manager.add_loader(&server, loader).await;
        let plugin = manager.try_load_plugin(&server, &path).await?;
        Ok(Self {
            server,
            plugin,
            listener: TcpListener::bind("127.0.0.1:0").await?,
            _folder: folder,
        })
    }

    async fn with_permission() -> TestResult<Self> {
        Self::new(|config| {
            let allowed = &mut config.plugins.allowed_permissions;
            allowed.push(PERMISSION.to_owned());
        })
        .await
    }

    /// Lets the plugin do something. Returns its answer.
    async fn tell(&self, order: &str, message: impl AsRef<[u8]>) -> Result<Vec<u8>, String> {
        let manager = &self.server.plugin_manager;
        let answer = manager.send_message(order, &self.plugin.name, message.as_ref());
        let answer = timeout(HANG_TIMEOUT, answer).await;
        answer
            .map_err(|_| format!("{order} takes too long"))?
            .map_err(|()| "the plugin is gone".to_owned())?
    }

    async fn receive(&self) -> Result<String, String> {
        let answer = self.tell("receive", "").await?;
        Ok(String::from_utf8_lossy(&answer).into_owned())
    }

    /// Connects the plugin. Returns the other end.
    async fn connect(&self) -> TestResult<WebSocketStream<TcpStream>> {
        let url = format!("ws://{}/live?key=1", self.listener.local_addr()?);
        let accept = async {
            let (stream, _) = self.listener.accept().await?;
            let check = |request: &Request, response: Response| {
                let is_right =
                    request.uri() == "/live?key=1" && request.headers()["X-Fixture"] == "yes";
                is_right
                    .then_some(response)
                    .ok_or_else(|| ErrorResponse::new(None))
            };
            TestResult::Ok(tokio_tungstenite::accept_hdr_async(stream, check).await?)
        };
        let (connected, peer) = tokio::join!(self.tell("connect", url), accept);
        connected?;
        peer
    }
}

async fn next(peer: &mut WebSocketStream<TcpStream>) -> TestResult<Option<Message>> {
    Ok(timeout(HANG_TIMEOUT, peer.next()).await?.transpose()?)
}

/// What the other end gets until the connection has ended properly.
async fn rest(peer: &mut WebSocketStream<TcpStream>) -> TestResult<Vec<Message>> {
    let mut messages = Vec::new();
    while let Some(message) = next(peer).await? {
        messages.push(message);
    }
    Ok(messages)
}

#[tokio::test(flavor = "multi_thread")]
async fn messages_go_both_ways_at_the_same_time() -> TestResult {
    let setup = Setup::with_permission().await?;
    let mut peer = setup.connect().await?;

    // The answer only comes when the plugin sends something while it waits for it.
    let (received, talked) = tokio::join!(setup.receive(), async {
        setup.tell("send-text", "quëstion").await?;
        assert_eq!(next(&mut peer).await?, Some(Message::text("quëstion")));
        peer.send(Message::text("änswer")).await?;
        TestResult::Ok(())
    });
    talked?;
    assert_eq!(received?, "text änswer");

    let bytes = [0, 159, 146, 150];
    setup.tell("send-binary", bytes).await?;
    let message = Message::binary(bytes.to_vec());
    assert_eq!(next(&mut peer).await?.as_ref(), Some(&message));
    peer.send(message).await?;
    let received = setup.tell("receive", "").await?;
    assert_eq!(received, [b"binary ", &bytes[..]].concat());

    // Nobody receives meanwhile.
    peer.send(Message::Ping("there?".into())).await?;
    assert_eq!(next(&mut peer).await?, Some(Message::Pong("there?".into())));

    peer.send(Message::text("bye")).await?;
    peer.close(None).await?;
    rest(&mut peer).await?;
    assert_eq!(setup.receive().await?, "text bye");
    assert_eq!(setup.receive().await?, "closed");
    assert_eq!(
        setup.tell("send-text", "late").await,
        Err("the connection is closed".to_owned())
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn plugins_end_a_connection_by_closing_or_dropping_it() -> TestResult {
    let setup = Setup::with_permission().await?;
    let mut peer = setup.connect().await?;
    let (received, closed) = tokio::join!(setup.receive(), setup.tell("close", ""));
    closed?;
    assert_eq!(received?, "closed");
    assert_eq!(rest(&mut peer).await?, [Message::Close(None)]);

    let mut peer = setup.connect().await?;
    setup.tell("drop", "").await?;
    assert_eq!(rest(&mut peer).await?, [Message::Close(None)]);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn messages_have_a_maximum_size() -> TestResult {
    let setup = Setup::with_permission().await?;
    let mut peer = setup.connect().await?;
    let largest = vec![1; MAX_MESSAGE_BYTES];
    let too_large = vec![1; MAX_MESSAGE_BYTES + 1];

    let error = setup.tell("send-binary", &too_large).await;
    assert!(error.is_err_and(|error| error.contains("more than 4194304 bytes")));
    let (sent, arrived) = tokio::join!(setup.tell("send-binary", &largest), next(&mut peer));
    sent?;
    assert_eq!(arrived?.map(|message| message.len()), Some(largest.len()));

    let (sent, received) = tokio::join!(
        peer.send(Message::binary(largest.clone())),
        setup.tell("receive", "")
    );
    sent?;
    assert_eq!(received?.len(), "binary ".len() + largest.len());

    // Fails if the plugin has already closed the connection.
    let (_, received) = tokio::join!(peer.send(Message::binary(too_large)), setup.receive());
    assert!(received.is_err_and(|error| error.contains("too long")));
    assert_eq!(setup.receive().await?, "closed");
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn connecting_takes_the_permission() -> TestResult {
    let setup = Setup::new(|config| {
        let blocked = &mut config.plugins.blocked_permissions;
        blocked.push(PERMISSION.to_owned());
    })
    .await?;
    let url = format!("ws://{}", setup.listener.local_addr()?);
    let error = setup.tell("connect", url).await;
    assert!(error.is_err_and(|error| error.contains(PERMISSION)));
    Ok(())
}

/// The host drops what still waits after 5 seconds, and then neither a call nor a task goes on.
#[tokio::test(flavor = "multi_thread")]
async fn receiving_does_not_hold_up_unloading() -> TestResult {
    let setup = Setup::with_permission().await?;
    let mut peer = setup.connect().await?;
    setup.tell("receive-in-a-task", "").await?;
    let (received, unloaded) = tokio::join!(setup.receive(), async {
        // The plugin starts calls in order, so the one before this one waits now.
        setup.tell("send-text", "now").await?;
        assert_eq!(next(&mut peer).await?, Some(Message::text("now")));
        let manager = &setup.server.plugin_manager;
        timeout(HANG_TIMEOUT, manager.unload_loaded(&setup.plugin)).await??;
        TestResult::Ok(())
    });
    unloaded?;
    assert_eq!(received?, "closed");
    let messages = rest(&mut peer).await?;
    for expected in ["task ends", "unload"] {
        assert!(messages.contains(&Message::text(expected)), "{messages:?}");
    }
    assert_eq!(messages.last(), Some(&Message::Close(None)));
    Ok(())
}
