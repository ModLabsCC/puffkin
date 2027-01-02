//! Runs `service_fixture` and `websocket_fixture` of `puffkin-plugin-api` on the real host next to
//! a service on this machine.
//!
//! The fixtures are compiled for `wasm32-wasip3`, so the first run needs
//! `rustup target add wasm32-wasip3`

// The Android emulator job has no cargo to build the fixture with
#![cfg(not(target_os = "android"))]

mod fixture;

use std::{
    error::Error,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use futures::SinkExt;
use puffkin_config::{AdvancedConfiguration, PluginOverride, ServiceConfig};
use puffkin_core::{content::Content, plugin::PluginId, server::Server};
use puffkin_test_support::{HANG_TIMEOUT, server_with, wait_until};
use puffkin_wasm_host::WasmPluginLoader;
use tempfile::TempDir;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::timeout,
};
use tokio_tungstenite::tungstenite::{
    Message,
    handshake::server::{ErrorResponse, Request, Response},
};

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

const SECRET: &str = "aVeryLongRandomText==";

/// Answers with the path and the plugin that asks, or with what was sent.
struct Service {
    port: u16,
    connections: Arc<AtomicUsize>,
}

impl Service {
    async fn start() -> TestResult<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        let connections = Arc::new(AtomicUsize::new(0));
        let count = connections.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                count.fetch_add(1, Ordering::Relaxed);
                tokio::spawn(async move { answer(stream).await.ok() });
            }
        });
        Ok(Self { port, connections })
    }

    fn config(&self) -> ServiceConfig {
        ServiceConfig {
            address: format!("http://127.0.0.1:{}/network/", self.port),
            permission: "cloud.network".to_owned(),
            description: "Lets the plugin see the network.".to_owned(),
            secret: SECRET.to_owned(),
            ..ServiceConfig::default()
        }
    }
}

async fn answer(mut stream: TcpStream) -> std::io::Result<()> {
    let mut head = [0; 4096];
    let length = stream.peek(&mut head).await?;
    let head = String::from_utf8_lossy(&head[..length]).into_owned();
    if head.contains("websocket") {
        let mut hello = String::new();
        let check = |request: &Request, response: Response| {
            let header = |name| request.headers()[name].to_str().unwrap_or_default();
            hello = format!("{} {}", request.uri(), header("Puffkin-Plugin"));
            (header("Puffkin-Secret") == SECRET)
                .then_some(response)
                .ok_or_else(|| ErrorResponse::new(None))
        };
        if let Ok(mut socket) = tokio_tungstenite::accept_hdr_async(stream, check).await {
            let _ = socket.send(Message::text(hello)).await;
        }
        return Ok(());
    }

    let (head, _) = head.split_once("\r\n\r\n").unwrap_or((&head, ""));
    let header = |wanted: &str| {
        let mut headers = head.lines().filter_map(|line| line.split_once(": "));
        let header = headers.find(|(name, _)| name.eq_ignore_ascii_case(wanted));
        header.map_or("", |(_, value)| value)
    };
    stream.read_exact(&mut vec![0; head.len() + 4]).await?;
    let mut body = vec![0; header("Content-Length").parse().unwrap_or(0)];
    stream.read_exact(&mut body).await?;
    if body.is_empty() {
        let path = head.split(' ').nth(1).unwrap_or_default();
        body = format!("{path} {}", header("Puffkin-Plugin")).into_bytes();
    }
    let status = if header("Puffkin-Secret") == SECRET {
        "200 OK"
    } else {
        "403 Forbidden"
    };
    let length = body.len();
    let head =
        format!("HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n");
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(&body).await
}

struct Setup {
    server: Arc<Server>,
    folder: TempDir,
}

impl Setup {
    async fn new(configure: impl FnOnce(&mut AdvancedConfiguration)) -> TestResult<Self> {
        let folder = tempfile::tempdir()?;
        let server = server_with(&folder, Content::EMPTY, |config| {
            config.plugins.allowed_permissions = [
                "cloud.network",
                "http.outbound",
                "network.dns",
                "network.tcp",
            ]
            .map(str::to_owned)
            .to_vec();
            configure(config);
        })
        .await?;
        let loader = Arc::new(WasmPluginLoader::new(fixture::LINKS));
        server.plugin_manager.add_loader(&server, loader).await;
        Ok(Self { server, folder })
    }

    async fn load(&self, fixture: &str) -> TestResult<PluginId> {
        // The host caches compiled plugins next to them, and other tests run at the same time.
        let path = self.folder.path().join(fixture).with_extension("wasm");
        fixture::build(fixture, &path)?;
        let manager = &self.server.plugin_manager;
        Ok(manager.try_load_plugin(&self.server, &path).await?)
    }

    async fn tell(
        &self,
        plugin: &PluginId,
        order: &str,
        message: impl AsRef<[u8]>,
    ) -> Result<String, String> {
        let manager = &self.server.plugin_manager;
        let answer = manager.send_message(order, &plugin.name, message.as_ref());
        let answer = timeout(HANG_TIMEOUT, answer).await;
        let answer = answer
            .map_err(|_| format!("{order} takes too long"))?
            .map_err(|()| "the plugin is gone".to_owned())??;
        Ok(String::from_utf8_lossy(&answer).into_owned())
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn only_plugins_with_the_permission_reach_the_service() -> TestResult {
    let service = Service::start().await?;
    let page = Service::start().await?;
    let setup = Setup::new(|config| {
        let services = &mut config.plugins.services;
        services.insert("cloud".to_owned(), service.config());
    })
    .await?;
    let plugin = &setup.load("service_fixture").await?;
    let outsider = &setup.load("websocket_fixture").await?;

    assert_eq!(setup.tell(plugin, "is-available", "").await?, "true");
    assert_eq!(
        setup.tell(plugin, "get", "/servers?online=true").await?,
        "200 /network/servers?online=true service-fixture"
    );
    assert_eq!(
        setup.tell(plugin, "get", "").await?,
        "200 /network service-fixture"
    );
    let long = "x".repeat(100_000);
    assert_eq!(setup.tell(plugin, "post", &long).await?, long);
    assert_eq!(
        setup.tell(plugin, "connect", "/live").await?,
        "/network/live service-fixture"
    );

    let connections = service.connections.load(Ordering::Relaxed);
    for (order, message) in [
        ("get", "/../admin"),
        ("get", "/servers/%2E%2e/../admin"),
        ("get", "/..%2Fadmin"),
        ("get", "/..;/admin"),
        ("get", "/.\t./admin"),
        ("get", "@127.0.0.1/"),
        ("connect", "/../admin"),
        ("header", "Puffkin-Plugin"),
        ("header", "puffkin_plugin"),
        ("header", "Connection"),
        ("header", "Transfer-Encoding"),
        ("method", "TRACE"),
    ] {
        let answer = setup.tell(plugin, order, message).await;
        assert!(answer.is_err(), "{order} {message}: {answer:?}");
    }
    // Neither the permission nor all others lead around Puffkin.
    for host in [
        "127.0.0.1",
        "localhost",
        "LOCALHOST.",
        "127.1",
        "0.0.0.0",
        "[::ffff:127.0.0.1]",
        "[::ffff:7f00:1]",
    ] {
        let address = format!("{host}:{}", service.port);
        for (plugin, order, message) in [
            (plugin, "load-elsewhere", address.clone()),
            (plugin, "tcp", address.clone()),
            (plugin, "connect-elsewhere", format!("ws://{address}")),
            (outsider, "connect", format!("ws://{address}")),
        ] {
            let answer = setup.tell(plugin, order, message).await;
            assert!(answer.is_err(), "{order} {address}: {answer:?}");
        }
    }

    let address = format!("127.0.0.1:{}", page.port);
    assert_eq!(setup.tell(plugin, "load-elsewhere", &address).await?, "403");
    setup.tell(plugin, "tcp", &address).await?;
    // A connection is open before the other side counts it.
    wait_until(HANG_TIMEOUT, || {
        page.connections.load(Ordering::Relaxed) == 2
    })
    .await?;
    assert_eq!(service.connections.load(Ordering::Relaxed), connections);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn plugins_run_without_the_service_or_its_permission() -> TestResult {
    let service = Service::start().await?;
    let setup = Setup::new(|config| {
        let services = &mut config.plugins.services;
        services.insert("cloud".to_owned(), service.config());
        let blocked = PluginOverride {
            blocked_permissions: vec!["cloud.network".to_owned()],
            ..PluginOverride::default()
        };
        let overrides = &mut config.plugins.overrides;
        overrides.insert("service-fixture".to_owned(), blocked);
    })
    .await?;
    let plugin = &setup.load("service_fixture").await?;
    assert_eq!(setup.tell(plugin, "is-available", "").await?, "false");
    let answer = setup.tell(plugin, "get", "/servers").await;
    assert!(answer.is_err_and(|error| error.contains("permission")));

    let setup = Setup::new(|_| ()).await?;
    let plugin = &setup.load("service_fixture").await?;
    assert_eq!(setup.tell(plugin, "is-available", "").await?, "false");
    let answer = setup.tell(plugin, "get", "/servers").await;
    assert!(answer.is_err_and(|error| error.contains("does not offer")));
    assert_eq!(service.connections.load(Ordering::Relaxed), 0);
    Ok(())
}
