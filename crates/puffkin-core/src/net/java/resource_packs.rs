//! The resource packs of Java players: those from the settings and those in `resource_packs/`,
//! which clients download over HTTP from the Java port.

use std::{
    convert::Infallible,
    fs,
    io::{self, BufRead, Read, Seek},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use axum::{
    body::Body,
    http::{
        Request, StatusCode,
        header::{CONTENT_LENGTH, CONTENT_TYPE},
    },
    response::{IntoResponse, Response},
};
use hyper::{body::Incoming, server::conn::http1, service::service_fn};
use hyper_util::rt::{TokioIo, TokioTimer};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use puffkin_protocol::java::client::play::{CAddResourcePack, CRemoveResourcePack};
use puffkin_util::{text::TextComponent, version::JavaMinecraftVersion};
use sha1::{Digest, Sha1};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_util::io::ReaderStream;
use tracing::{debug, error, info, warn};
use uuid::Uuid;

use super::JavaClient;
use crate::{
    net::remote_packs::{JavaPack, RemotePack},
    server::Server,
};

const RESOURCE_PACK_DIR: &str = "resource_packs";

/// `DownloadedPackSource.MAX_PACK_SIZE_BYTES`. Clients refuse larger packs.
pub(crate) const MAX_PACK_SIZE_BYTES: u64 = 262_144_000;

const MAX_PACK_METADATA_BYTES: u64 = 1024 * 1024;

const READ_BUFFER_BYTES: usize = 64 * 1024;

/// Everything but the characters that mean the same with and without encoding.
const URL_ESCAPED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// Ends downloads that nobody reads. The largest pack still gets through at 1.2 Mbit/s.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_mins(30);

/// A resource pack as clients are told about it.
pub struct OfferedPack {
    pub id: Uuid,
    pub url: String,
    pub sha1: String,
    pub required: bool,
}

impl OfferedPack {
    /// Another version of a pack has another id.
    fn new(url: String, sha1: String, required: bool) -> Self {
        Self {
            id: Uuid::new_v3(&Uuid::NAMESPACE_DNS, format!("{url}#{sha1}").as_bytes()),
            url,
            sha1,
            required,
        }
    }

    fn remote(pack: &RemotePack, force: bool) -> Option<Self> {
        let JavaPack { url, sha1 } = pack.java.clone()?;
        Some(Self::new(url, sha1, force || pack.required))
    }
}

/// The packs for a client. Each one goes on top of those before it.
pub struct OfferedPacks {
    pub packs: Vec<OfferedPack>,
    pub prompt: Option<TextComponent>,
}

/// Tells whether a file changed, without reading it.
#[derive(Clone, PartialEq, Eq)]
struct PackFile {
    path: PathBuf,
    size: u64,
    modified: Option<SystemTime>,
}

#[derive(Clone)]
struct FolderPack {
    path: PathBuf,
    name: String,
    sha1: String,
}

#[derive(thiserror::Error, Debug)]
enum PackError {
    #[error("clients refuse packs over {} MiB", MAX_PACK_SIZE_BYTES / 1024 / 1024)]
    TooLarge,
    #[error("{0}")]
    Io(#[from] io::Error),
    #[error("not a readable zip file: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("no pack.mcmeta at the top level of the zip file")]
    NoMetadata,
    #[error("invalid pack.mcmeta: {0}")]
    InvalidMetadata(#[from] serde_json::Error),
    #[error("no \"pack\" section in pack.mcmeta")]
    NoPackSection,
}

/// The packs in a folder. Changes to the files count from the next player who joins.
pub struct ResourcePackFolder {
    path: PathBuf,
    /// Every file seen last, with its pack if clients can use it.
    known: tokio::sync::Mutex<Vec<(PackFile, Option<FolderPack>)>>,
}

impl ResourcePackFolder {
    #[must_use]
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            known: tokio::sync::Mutex::default(),
        }
    }

    /// Opens the folder next to the settings, which is created if it is missing.
    pub(crate) fn open() -> Self {
        let path = PathBuf::from(RESOURCE_PACK_DIR);
        if let Err(err) = fs::create_dir_all(&path) {
            warn!("Failed to create {RESOURCE_PACK_DIR}/: {err}");
        }
        Self::new(path)
    }

    /// The packs clients can use, sorted by file name. Only reads files that changed.
    async fn packs(&self) -> Vec<FolderPack> {
        let mut known = self.known.lock().await;
        let path = self.path.clone();
        let before = known.clone();
        match tokio::task::spawn_blocking(move || read_changed(&path, &before)).await {
            Ok(files) => *known = files,
            Err(err) => error!("Failed to read {RESOURCE_PACK_DIR}/: {err}"),
        }
        known.iter().filter_map(|(_, pack)| pack.clone()).collect()
    }

    /// Answers the HTTP requests on a connection until the client is done.
    pub(crate) async fn serve(&self, connection: impl AsyncRead + AsyncWrite + Unpin) {
        let service =
            service_fn(|request| async move { Ok::<_, Infallible>(self.respond(&request).await) });
        let connection = http1::Builder::new()
            .timer(TokioTimer::new())
            .serve_connection(TokioIo::new(connection), service);
        if let Ok(Err(err)) = tokio::time::timeout(DOWNLOAD_TIMEOUT, connection).await {
            debug!("Resource pack download ended early: {err}");
        }
    }

    async fn respond(&self, request: &Request<Incoming>) -> Response {
        let name = request.uri().path().trim_start_matches('/');
        let name = percent_decode_str(name).decode_utf8_lossy();
        let packs = self.packs().await;
        let Some(pack) = packs.iter().find(|pack| pack.name == name) else {
            return StatusCode::NOT_FOUND.into_response();
        };
        match open(&pack.path).await {
            Ok((size, file)) => {
                debug!("Sending resource pack {}", pack.path.display());
                let headers = [
                    (CONTENT_TYPE, "application/zip".to_string()),
                    (CONTENT_LENGTH, size.to_string()),
                ];
                let body = ReaderStream::with_capacity(file, READ_BUFFER_BYTES);
                (headers, Body::from_stream(body)).into_response()
            }
            Err(err) => {
                warn!("Failed to read {}: {err}", pack.path.display());
                StatusCode::INTERNAL_SERVER_ERROR.into_response()
            }
        }
    }
}

async fn open(path: &Path) -> io::Result<(u64, tokio::fs::File)> {
    let file = tokio::fs::File::open(path).await?;
    Ok((file.metadata().await?.len(), file))
}

/// The zip files in the folder, sorted by name.
fn pack_files(folder: &Path) -> Vec<PackFile> {
    let mut files: Vec<_> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            if !path.extension()?.eq_ignore_ascii_case("zip") {
                return None;
            }
            // Follows links, unlike the metadata of the entry
            let metadata = fs::metadata(&path).ok()?;
            metadata.is_file().then(|| PackFile {
                path,
                size: metadata.len(),
                modified: metadata.modified().ok(),
            })
        })
        .collect();
    files.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    files
}

fn read_changed(
    folder: &Path,
    known: &[(PackFile, Option<FolderPack>)],
) -> Vec<(PackFile, Option<FolderPack>)> {
    pack_files(folder)
        .into_iter()
        .map(|file| {
            if let Some(unchanged) = known.iter().find(|(known, _)| *known == file) {
                return unchanged.clone();
            }
            let pack = read_pack(&file).unwrap_or_else(|err| {
                warn!("Ignoring resource pack {}: {err}", file.path.display());
                None
            });
            if pack.is_some() {
                info!("Loaded resource pack {}", file.path.display());
            }
            (file, pack)
        })
        .collect()
}

/// Checks what makes a client refuse the pack, because it then drops all others as well. `None`
/// for a Bedrock pack.
fn read_pack(file: &PackFile) -> Result<Option<FolderPack>, PackError> {
    if file.size > MAX_PACK_SIZE_BYTES {
        return Err(PackError::TooLarge);
    }
    let mut reader = io::BufReader::with_capacity(READ_BUFFER_BYTES, fs::File::open(&file.path)?);
    let mut archive = zip::ZipArchive::new(&mut reader)?;
    let Some(metadata) = archive.index_for_name("pack.mcmeta") else {
        return if archive.index_for_name("manifest.json").is_some() {
            Ok(None)
        } else {
            Err(PackError::NoMetadata)
        };
    };
    let metadata = archive.by_index(metadata)?.take(MAX_PACK_METADATA_BYTES);
    let metadata = io::read_to_string(metadata)?;
    // Gson skips a byte order mark too
    let metadata: serde_json::Value =
        serde_json::from_str(metadata.trim_start_matches('\u{feff}'))?;
    if !metadata["pack"].is_object() {
        return Err(PackError::NoPackSection);
    }
    let name = file.path.file_name().unwrap_or_default();
    Ok(Some(FolderPack {
        path: file.path.clone(),
        name: name.to_string_lossy().into_owned(),
        sha1: sha1_of(&mut reader)?,
    }))
}

fn sha1_of(reader: &mut (impl BufRead + Seek)) -> io::Result<String> {
    reader.rewind()?;
    let mut hash = Sha1::new();
    loop {
        let read = reader.fill_buf()?;
        if read.is_empty() {
            return Ok(hex::encode(hash.finalize()));
        }
        hash.update(read);
        let len = read.len();
        reader.consume(len);
    }
}

/// Where a client reaches the Java port over HTTP, from the address in its handshake.
fn java_port_url(server_address: &str, server_port: u16) -> String {
    // Clients append properties after a `?`, and mod loaders and proxies more after a NUL
    let host = server_address.split(['?', '\0']).next().unwrap_or_default();
    if host.contains(':') {
        format!("http://[{host}]:{server_port}")
    } else {
        format!("http://{host}:{server_port}")
    }
}

impl Server {
    /// Reads the folder, so that the first player does not wait for it.
    pub(crate) async fn prepare_resource_packs(&self) {
        let Some(folder) = self.resource_packs.get() else {
            return;
        };
        let proxy = &self.advanced_config.networking.proxy;
        if !folder.packs().await.is_empty()
            && proxy.enabled
            && (proxy.velocity.enabled || proxy.bungeecord.enabled)
            && self
                .advanced_config
                .resource_pack
                .java
                .folder_url
                .is_empty()
        {
            warn!(
                "Players who join through the proxy cannot download the packs in {RESOURCE_PACK_DIR}/. Set folder_url under [resource_pack.java]"
            );
        }
    }

    /// The resource packs for a client that joined with this address.
    pub(crate) async fn java_resource_packs(
        &self,
        version: JavaMinecraftVersion,
        server_address: &str,
        server_port: u16,
    ) -> OfferedPacks {
        let config = &self.advanced_config.resource_pack.java;
        let mut packs = Vec::new();
        if config.enabled {
            let (url, sha1) = (config.url.clone(), config.sha1.clone());
            packs.push(OfferedPack::new(url, sha1, config.force));
        }
        let mut prompt = config.prompt();
        if let Some(remote) = self.remote_packs.get() {
            let remote = remote.current().await;
            let remote_packs = remote.packs.iter().rev();
            packs.extend(remote_packs.filter_map(|pack| OfferedPack::remote(pack, config.force)));
            if !remote.prompt.is_empty() {
                prompt = Some(TextComponent::from_mini_message(&remote.prompt));
            }
        }
        if let Some(folder) = self.resource_packs.get() {
            let base = if config.folder_url.is_empty() {
                java_port_url(server_address, server_port)
            } else {
                config.folder_url.trim_end_matches('/').to_string()
            };
            packs.extend(folder.packs().await.into_iter().map(|pack| {
                // The hash keeps caches on the way from answering with an older file
                let name = utf8_percent_encode(&pack.name, URL_ESCAPED);
                let url = format!("{base}/{name}?{}", pack.sha1);
                OfferedPack::new(url, pack.sha1, config.force)
            }));
        }
        // Older clients replace their pack with each new one
        if version < JavaMinecraftVersion::V_1_20_3 {
            packs.drain(..packs.len().saturating_sub(1));
        }
        OfferedPacks { packs, prompt }
    }

    /// Whether a player has to leave who does not load this pack. Clients before 1.20.3 do not say
    /// which one they mean.
    pub(crate) fn requires_resource_pack(&self, id: Uuid) -> bool {
        let force = self.advanced_config.resource_pack.java.force;
        force
            || self.remote_packs.get().is_some_and(|remote| {
                let packs = remote.known();
                let mut packs = packs.packs.iter();
                packs.any(|pack| {
                    OfferedPack::remote(pack, force)
                        .is_some_and(|pack| pack.required && (id.is_nil() || id == pack.id))
                })
            })
    }

    /// Tells the players in the game which packs changed. Bedrock clients only load packs when
    /// they join.
    pub async fn update_resource_packs(&self) {
        for player in self.get_all_players() {
            if let Some(client) = player.client.java() {
                client.update_resource_packs(self).await;
            }
        }
    }
}

impl JavaClient {
    /// Sends the packs that the client does not have yet, and takes away those that are gone.
    pub async fn update_resource_packs(&self, server: &Server) {
        let version = self.version.load();
        let mut known = self.resource_packs.lock().await;
        let OfferedPacks { packs, prompt } = server
            .java_resource_packs(version, &self.server_address, self.server_port)
            .await;
        let pairs = known.iter().zip(&packs);
        let unchanged = pairs.take_while(|(id, pack)| **id == pack.id).count();
        // A client puts every pack it is sent on top
        for pack in &packs[unchanged..] {
            let OfferedPack { id, url, sha1, .. } = pack;
            let packet = CAddResourcePack::new(id, url, sha1, pack.required, prompt.clone());
            self.send_packet(&packet).await;
        }
        // After the new ones, so that the client only loads its resources once
        if version >= JavaMinecraftVersion::V_1_20_3 {
            for id in &known[unchanged..] {
                if packs.iter().all(|pack| pack.id != *id) {
                    self.send_packet(&CRemoveResourcePack::new(Some(id))).await;
                }
            }
        }
        *known = packs.into_iter().map(|pack| pack.id).collect();
    }

    /// Sends all packs again, for example if a download failed.
    pub async fn resend_resource_packs(&self, server: &Server) {
        self.resource_packs.lock().await.clear();
        self.update_resource_packs(server).await;
    }
}

#[cfg(test)]
mod tests {
    use std::{io::Write, net::Ipv4Addr, sync::Arc};

    use puffkin_config::resource_pack::{LinkedPack, ResourcePackConfig};
    use puffkin_data::packet::CURRENT_MC_VERSION;
    use puffkin_protocol::{
        ConnectionState, java::packet_decoder::TCPNetworkDecoder, packet::MultiVersionJavaPacket,
    };
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

    use super::*;
    use crate::net::{
        GameProfile, PacketRateLimiter, PlayerConfig, java::pending::PendingConnection,
        remote_packs::RemotePacks,
    };

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const METADATA: &str = r#"{"pack":{"description":"","min_format":1,"max_format":999}}"#;

    fn write_zip(path: &Path, files: &[(&str, &str)]) -> TestResult {
        let mut zip = ZipWriter::new(fs::File::create(path)?);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        for (name, content) in files {
            zip.start_file(*name, options)?;
            zip.write_all(content.as_bytes())?;
        }
        zip.finish()?;
        Ok(())
    }

    async fn names(folder: &ResourcePackFolder) -> Vec<String> {
        let packs = folder.packs().await;
        packs.into_iter().map(|pack| pack.name).collect()
    }

    /// A client drops all packs when it cannot use one of them.
    #[tokio::test]
    async fn only_offers_packs_clients_can_use() -> TestResult {
        let directory = tempfile::tempdir()?;
        let path = |name: &str| directory.path().join(name);
        let folder = ResourcePackFolder::new(directory.path().to_path_buf());

        write_zip(&path("2 top.zip"), &[("pack.mcmeta", METADATA)])?;
        write_zip(
            &path("1.ZIP"),
            &[("pack.mcmeta", &format!("\u{feff}{METADATA}"))],
        )?;
        write_zip(&path("bedrock.zip"), &[("manifest.json", "{}")])?;
        write_zip(&path("nested.zip"), &[("pack/pack.mcmeta", METADATA)])?;
        write_zip(&path("section.zip"), &[("pack.mcmeta", "{}")])?;
        write_zip(&path("syntax.zip"), &[("pack.mcmeta", "{pack:{}}")])?;
        fs::write(path("uploading.zip"), &fs::read(path("1.ZIP"))?[..60])?;
        fs::write(path("notes.txt"), "")?;
        assert_eq!(names(&folder).await, ["1.ZIP", "2 top.zip"]);

        fs::copy(path("1.ZIP"), path("uploading.zip"))?;
        fs::remove_file(path("1.ZIP"))?;
        assert_eq!(names(&folder).await, ["2 top.zip", "uploading.zip"]);
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn clients_download_packs_from_the_java_port() -> TestResult {
        let world = tempfile::tempdir()?;
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("My pack.zip");
        let texture = "x".repeat(300_000);
        write_zip(&path, &[("pack.mcmeta", METADATA), ("a.png", &texture)])?;
        let server = crate::test_support::server(&world).await?;
        let folder = ResourcePackFolder::new(directory.path().to_path_buf());
        assert!(server.resource_packs.set(folder).is_ok());

        let packs = server
            .java_resource_packs(CURRENT_MC_VERSION, "localhost", 25565)
            .await;
        let [pack] = &packs.packs[..] else {
            return Err("expected one pack".into());
        };
        let target = pack
            .url
            .strip_prefix("http://localhost:25565")
            .ok_or("not on the Java port")?;
        assert!(target.starts_with("/My%20pack.zip?"));

        let (transport, mut client) = tokio::io::duplex(1 << 16);
        let (read, write) = tokio::io::split(transport);
        let mut connection = PendingConnection::from_transport(
            Box::new(read),
            Box::new(write),
            (Ipv4Addr::LOCALHOST, 0).into(),
            0,
            PacketRateLimiter::new(false, 0.0, 0.0),
            Arc::downgrade(&server),
        );
        let serving = server.clone();
        tokio::spawn(async move { connection.handle_login_sequence(&serving).await });
        client
            .write_all(
                format!("GET {target} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                    .as_bytes(),
            )
            .await?;
        let mut response = Vec::new();
        client.read_to_end(&mut response).await?;

        assert!(response.starts_with(b"HTTP/1.1 200 OK\r\n"));
        let file = fs::read(&path)?;
        assert!(response.ends_with(&file));
        assert_eq!(pack.sha1, hex::encode(Sha1::digest(&file)));

        for world in server.worlds.load().iter() {
            world.level.shutdown().await;
        }
        Ok(())
    }

    /// Every pack that is sent goes on top, so those above a changed one have to follow it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn players_in_the_game_get_what_changed() -> TestResult {
        let world = tempfile::tempdir()?;
        let server = crate::test_support::server(&world).await?;
        let packs = ["top", "changed", "base"].map(|name| LinkedPack {
            url: format!("https://example.com/{name}.zip"),
            sha1: "a".repeat(40),
            required: name == "changed",
            ..Default::default()
        });
        let remote = RemotePacks::new(&ResourcePackConfig {
            packs: packs.into(),
            ..Default::default()
        })
        .ok_or("no packs")?;
        remote.refresh(false).await;
        assert!(server.remote_packs.set(remote).is_ok());

        let offered = server
            .java_resource_packs(CURRENT_MC_VERSION, "localhost", 25565)
            .await;
        let [base, changed, top] = [0, 1, 2].map(|index| offered.packs[index].id);
        assert!(server.requires_resource_pack(changed));
        assert!(!server.requires_resource_pack(top));
        let older = Uuid::from_u128(1);

        let push = CAddResourcePack::to_id(CURRENT_MC_VERSION);
        let pop = CRemoveResourcePack::to_id(CURRENT_MC_VERSION);
        for (version, known, expected) in [
            (
                CURRENT_MC_VERSION,
                vec![base, older, top],
                vec![(push, changed), (push, top), (pop, older)],
            ),
            (CURRENT_MC_VERSION, vec![base, changed, top], vec![]),
            // Has room for one pack
            (JavaMinecraftVersion::V_1_20_2, vec![top], vec![]),
        ] {
            let (transport, peer) = tokio::io::duplex(1 << 16);
            let (read, write) = tokio::io::split(transport);
            let mut pending = PendingConnection::from_transport(
                Box::new(read),
                Box::new(write),
                (Ipv4Addr::LOCALHOST, 0).into(),
                0,
                PacketRateLimiter::new(false, 0.0, 0.0),
                Arc::downgrade(&server),
            );
            pending.version.store(version);
            pending.connection_state.store(ConnectionState::Play);
            pending.resource_packs = known;
            let profile = GameProfile {
                id: Uuid::nil(),
                name: "Steve".to_string(),
                properties: arc_swap::ArcSwap::default(),
                profile_actions: None,
            };
            let mut client = JavaClient::from_pending(pending, profile, PlayerConfig::default());
            client.start_outgoing_packet_task();
            client.update_resource_packs(&server).await;
            client.update_resource_packs(&server).await;
            client.close();
            client.await_tasks().await;
            drop(client);

            let mut peer = TCPNetworkDecoder::new(peer);
            let mut sent = Vec::new();
            while let Ok(packet) = peer.get_raw_packet().await {
                let id = &packet.payload[usize::from(packet.id == pop)..][..16];
                sent.push((packet.id, Uuid::from_slice(id)?));
            }
            assert_eq!(sent, expected);
        }

        for world in server.worlds.load().iter() {
            world.level.shutdown().await;
        }
        Ok(())
    }

    #[test]
    fn urls_use_the_host_from_the_handshake() {
        for (server_address, url) in [
            ("play.example.com", "http://play.example.com:25566"),
            ("::1", "http://[::1]:25566"),
            ("10.0.0.2?_o=example.com:25565", "http://10.0.0.2:25566"),
            ("example.com\0FML3\0", "http://example.com:25566"),
        ] {
            assert_eq!(java_port_url(server_address, 25566), url);
        }
    }
}
