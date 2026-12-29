//! Resource packs that players download from `PackForge` or from a link. The server finds out what
//! clients have to know about them and notices new versions.

use std::{
    borrow::Cow,
    io::{Cursor, Read},
    sync::{Arc, LazyLock},
    time::Duration,
};

use puffkin_config::resource_pack::{BedrockPack, LinkedPack, ResourcePackConfig};
use reqwest::{
    Response, StatusCode,
    header::{ETAG, HeaderValue, IF_MODIFIED_SINCE, IF_NONE_MATCH, LAST_MODIFIED},
};
use serde::Deserialize;
use sha1::{Digest, Sha1};
use tokio::sync::{Mutex, watch};
use tracing::{info, warn};
use uuid::Uuid;

use super::java::resource_packs::MAX_PACK_SIZE_BYTES;
use crate::server::Server;

/// `PackForge` only keeps the newest build, and clients refuse it with the hash of an older one.
const CHECK_INTERVAL: Duration = Duration::from_secs(30);
/// How long players who join wait for the first answers after a start.
const FIRST_LOOKUP_LIMIT: Duration = Duration::from_secs(10);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const READ_TIMEOUT: Duration = Duration::from_secs(15);

const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;

static CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
    puffkin_auth::client_builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .read_timeout(READ_TIMEOUT)
        .build()
        .unwrap_or_default()
});

/// The packs that clients are offered. The first one goes on top.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct PackList {
    /// Shown to Java players instead of the text in the settings, in `MiniMessage` format.
    pub prompt: String,
    pub packs: Vec<RemotePack>,
}

/// What clients have to know about a pack.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct RemotePack {
    pub name: String,
    pub required: bool,
    pub java: Option<JavaPack>,
    pub bedrock: Option<RemoteBedrockPack>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct JavaPack {
    pub url: String,
    pub sha1: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct RemoteBedrockPack {
    #[serde(flatten)]
    pub pack: BedrockPack,
    /// Where the server gets the file, for clients that cannot download it themselves. Empty if
    /// it is the same address.
    #[serde(default)]
    pub mirror_url: String,
}

impl From<BedrockPack> for RemoteBedrockPack {
    fn from(pack: BedrockPack) -> Self {
        Self {
            pack,
            mirror_url: String::new(),
        }
    }
}

/// The packs that a Bedrock client was offered when it joined. The first one goes on top.
#[derive(Default)]
pub struct BedrockPacks {
    pub required: bool,
    pub packs: Vec<RemoteBedrockPack>,
}

#[derive(thiserror::Error, Debug)]
pub enum PackError {
    #[error("there is no such pack, or it was not built yet")]
    Missing,
    #[error(transparent)]
    Http(#[from] reqwest::Error),
    #[error("clients refuse packs over {} MiB", MAX_PACK_SIZE_BYTES / 1024 / 1024)]
    TooLarge,
    #[error("the link does not lead to a zip file")]
    NotAZip,
    #[error("not a readable zip file: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("no manifest.json in the pack")]
    NoManifest,
    #[error("invalid manifest.json: {0}")]
    InvalidManifest(#[from] serde_json::Error),
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("PackForge did not answer with a hash")]
    NoHash,
}

/// What is at a link, and what its web server calls this version of it.
struct Found<T> {
    etag: Option<HeaderValue>,
    modified: Option<HeaderValue>,
    value: T,
}

#[derive(Default)]
struct Lookup {
    java: Option<Found<JavaPack>>,
    bedrock: Option<Found<RemoteBedrockPack>>,
    problem: Option<String>,
}

#[derive(Default)]
struct Lookups {
    /// One for each pack in the settings.
    packs: Vec<Lookup>,
    list: Option<Found<PackList>>,
    list_problem: Option<String>,
}

pub struct RemotePacks {
    packs: Vec<LinkedPack>,
    list_url: String,
    packforge_url: String,
    lookups: Mutex<Lookups>,
    found: watch::Sender<Option<Arc<PackList>>>,
}

impl RemotePacks {
    /// `None` if the settings name no packs.
    #[must_use]
    pub fn new(config: &ResourcePackConfig) -> Option<Self> {
        if config.packs.is_empty() && config.list_url.is_empty() {
            return None;
        }
        let packs = config.packs.iter().map(|_| Lookup::default()).collect();
        Some(Self {
            packs: config.packs.clone(),
            list_url: config.list_url.clone(),
            packforge_url: config.packforge_url.trim_end_matches('/').to_owned(),
            lookups: Mutex::new(Lookups {
                packs,
                ..Default::default()
            }),
            found: watch::Sender::new(None),
        })
    }

    /// The packs found last. After a start this waits for the first answers.
    pub async fn current(&self) -> Arc<PackList> {
        let mut found = self.found.subscribe();
        let first = tokio::time::timeout(FIRST_LOOKUP_LIMIT, found.wait_for(Option::is_some));
        match first.await {
            Ok(Ok(found)) => found.clone().unwrap_or_default(),
            _ => Arc::default(),
        }
    }

    /// The packs found last, which are none if there was no answer yet.
    pub(crate) fn known(&self) -> Arc<PackList> {
        self.found.borrow().clone().unwrap_or_default()
    }

    /// Asks for new versions and returns what went wrong. Packs that cannot be looked up now stay
    /// as they were. `anew` also downloads packs whose web server cannot tell whether they
    /// changed.
    pub async fn refresh(&self, anew: bool) -> Vec<String> {
        let mut lookups = self.lookups.lock().await;
        let Lookups {
            packs: lookups,
            list,
            list_problem,
        } = &mut *lookups;
        let mut current = PackList::default();
        let mut problems = Vec::new();
        for (pack, lookup) in self.packs.iter().zip(lookups) {
            let name = name(pack);
            let result = self.look_up(pack, lookup, anew).await;
            report(name, result, &mut lookup.problem);
            problems.extend(lookup.problem.clone());
            current.packs.push(RemotePack {
                name: name.to_owned(),
                required: pack.required,
                java: lookup.java.as_ref().map(|java| java.value.clone()),
                bedrock: lookup.bedrock.as_ref().map(|pack| pack.value.clone()),
            });
        }
        if !self.list_url.is_empty() {
            let read = async |response: Response| Ok(response.json().await?);
            let result = fetch(&self.list_url, list, true, read).await;
            report(&self.list_url, result, list_problem);
            problems.extend(list_problem.clone());
            if let Some(list) = list {
                current.prompt.clone_from(&list.value.prompt);
                current.packs.extend_from_slice(&list.value.packs);
            }
        }
        self.found.send_if_modified(|found| {
            let changed = found.as_deref() != Some(&current);
            if changed {
                *found = Some(Arc::new(current));
            }
            changed
        });
        problems
    }

    async fn look_up(
        &self,
        pack: &LinkedPack,
        lookup: &mut Lookup,
        anew: bool,
    ) -> Result<(), PackError> {
        if pack.packforge.is_empty() {
            if !pack.sha1.is_empty() {
                lookup.java = Some(Found::unchecked(JavaPack {
                    url: pack.url.clone(),
                    sha1: pack.sha1.clone(),
                }));
            } else if !pack.url.is_empty() {
                fetch(&pack.url, &mut lookup.java, anew, async |response| {
                    let sha1 = hash(response).await?;
                    let url = pack.url.clone();
                    Ok(JavaPack { url, sha1 })
                })
                .await?;
            }
            if !pack.bedrock_url.is_empty() {
                let read = async |response| read_bedrock(response, &pack.bedrock_url).await;
                fetch(&pack.bedrock_url, &mut lookup.bedrock, anew, read).await?;
            }
            return Ok(());
        }

        let (base, name) = (&self.packforge_url, &pack.packforge);
        let response = CLIENT.get(format!("{base}/sha/{name}")).send().await?;
        if response.status() == StatusCode::NOT_FOUND {
            // Players could not download it either
            (lookup.java, lookup.bedrock) = (None, None);
            return Err(PackError::Missing);
        }
        let sha1 = response.error_for_status()?.text().await?;
        let sha1 = sha1.trim().to_ascii_lowercase();
        if sha1.len() != 40 || !sha1.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(PackError::NoHash);
        }
        // The hash keeps caches on the way from answering with an older build
        let java = format!("{base}/serve/{name}.zip?{sha1}");
        lookup.java = Some(Found::unchecked(JavaPack { url: java, sha1 }));

        let url = format!("{base}/serve/{name}.mcpack");
        let read = async |response| read_bedrock(response, &url).await;
        match fetch(&url, &mut lookup.bedrock, anew, read).await {
            // Most packs are only for Java
            Err(PackError::Missing) => {
                lookup.bedrock = None;
                Ok(())
            }
            result => result,
        }
    }

    /// Looks for new versions until the server stops, and tells the players about them.
    pub(crate) async fn keep_up_to_date(server: Arc<Server>) {
        let Some(remote) = server.remote_packs.get() else {
            return;
        };
        let look = async {
            loop {
                remote.refresh(false).await;
                tokio::time::sleep(CHECK_INTERVAL).await;
            }
        };
        let tell = async {
            let mut found = remote.found.subscribe();
            while found.changed().await.is_ok() {
                server.update_resource_packs().await;
            }
        };
        tokio::select! {
            () = look => {}
            () = tell => {}
            () = server.stop_token.cancelled() => {}
        }
    }
}

impl<T> Found<T> {
    const fn unchecked(value: T) -> Self {
        Self {
            etag: None,
            modified: None,
            value,
        }
    }
}

const fn name(pack: &LinkedPack) -> &str {
    if !pack.packforge.is_empty() {
        pack.packforge.as_str()
    } else if !pack.url.is_empty() {
        pack.url.as_str()
    } else {
        pack.bedrock_url.as_str()
    }
}

/// Says once what is wrong, and once that it is fine again.
fn report(name: &str, result: Result<(), PackError>, problem: &mut Option<String>) {
    match result {
        Ok(()) => {
            if problem.take().is_some() {
                info!("Found the resource pack {name}");
            }
        }
        Err(err) => {
            let message = format!("Cannot look up the resource pack {name}: {err}");
            if problem.as_ref() != Some(&message) {
                warn!("{message}");
                *problem = Some(message);
            }
        }
    }
}

/// Reads what is at a link, unless its web server says that it did not change. Without `anew`, a
/// web server that cannot tell is not asked twice.
async fn fetch<T>(
    url: &str,
    known: &mut Option<Found<T>>,
    anew: bool,
    read: impl AsyncFnOnce(Response) -> Result<T, PackError>,
) -> Result<(), PackError> {
    let mut request = CLIENT.get(url);
    if let Some(known) = known {
        request = match (&known.etag, &known.modified) {
            (Some(etag), _) => request.header(IF_NONE_MATCH, etag),
            (None, Some(modified)) => request.header(IF_MODIFIED_SINCE, modified),
            (None, None) if anew => request,
            (None, None) => return Ok(()),
        };
    }
    let response = request.send().await?;
    match response.status() {
        StatusCode::NOT_MODIFIED => return Ok(()),
        StatusCode::NOT_FOUND => return Err(PackError::Missing),
        _ => {}
    }
    let response = response.error_for_status()?;
    let etag = response.headers().get(ETAG).cloned();
    let modified = response.headers().get(LAST_MODIFIED).cloned();
    let value = read(response).await?;
    *known = Some(Found {
        etag,
        modified,
        value,
    });
    Ok(())
}

/// Hands on a pack piece by piece.
async fn download(mut response: Response, mut to: impl FnMut(&[u8])) -> Result<u64, PackError> {
    let mut size = 0;
    while let Some(chunk) = response.chunk().await? {
        if size == 0 && !chunk.starts_with(b"P") {
            return Err(PackError::NotAZip);
        }
        size += chunk.len() as u64;
        if size > MAX_PACK_SIZE_BYTES {
            return Err(PackError::TooLarge);
        }
        to(&chunk);
    }
    Ok(size)
}

async fn hash(response: Response) -> Result<String, PackError> {
    let mut hash = Sha1::new();
    download(response, |chunk| hash.update(chunk)).await?;
    Ok(hex::encode(hash.finalize()))
}

/// The whole file, for clients that cannot download it themselves.
pub async fn download_pack(url: &str) -> Result<Vec<u8>, PackError> {
    let response = CLIENT.get(url).send().await?.error_for_status()?;
    read_all(response).await
}

async fn read_all(response: Response) -> Result<Vec<u8>, PackError> {
    let mut data = Vec::new();
    download(response, |chunk| data.extend_from_slice(chunk)).await?;
    Ok(data)
}

#[derive(Deserialize)]
struct Manifest {
    header: ManifestHeader,
}

#[derive(Deserialize)]
struct ManifestHeader {
    uuid: Uuid,
    version: ManifestVersion,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ManifestVersion {
    Numbers([u32; 3]),
    Text(String),
}

async fn read_bedrock(response: Response, url: &str) -> Result<RemoteBedrockPack, PackError> {
    let data = read_all(response).await?;
    let mut archive = zip::ZipArchive::new(Cursor::new(&data))?;
    // Clients accept a pack in a folder of its own
    let manifest = archive
        .file_names()
        .filter_map(Result::ok)
        .filter(|name| name.rsplit('/').next() == Some("manifest.json"))
        .min_by_key(|name| name.matches('/').count())
        .map(Cow::into_owned)
        .ok_or(PackError::NoManifest)?;
    let manifest = archive.by_name(&manifest)?.take(MAX_MANIFEST_BYTES);
    let manifest = std::io::read_to_string(manifest)?;
    let manifest: Manifest = serde_json::from_str(manifest.trim_start_matches('\u{feff}'))?;
    let version = match manifest.header.version {
        ManifestVersion::Numbers([major, minor, patch]) => format!("{major}.{minor}.{patch}"),
        ManifestVersion::Text(version) => version,
    };
    let pack = BedrockPack {
        uuid: manifest.header.uuid,
        version,
        size: data.len() as u64,
        download_url: url.to_owned(),
        path: None,
        content_key: String::new(),
        sub_pack_name: String::new(),
        content_id: String::new(),
        has_scripts: false,
        addon_pack: false,
        rtx_enabled: false,
    };
    Ok(pack.into())
}

impl Server {
    /// The packs for a Bedrock player who joins now. Those of this server go on top.
    pub(crate) async fn bedrock_resource_packs(&self) -> BedrockPacks {
        let config = &self.advanced_config.resource_pack.bedrock;
        let mut offered = BedrockPacks {
            required: config.force,
            packs: Vec::new(),
        };
        if config.enabled {
            let packs = config.packs.iter().cloned();
            offered.packs.extend(packs.map(RemoteBedrockPack::from));
        }
        if let Some(remote) = self.remote_packs.get() {
            for remote in &remote.current().await.packs {
                let Some(new) = &remote.bedrock else { continue };
                let id = new.pack.uuid;
                if offered.packs.iter().all(|known| known.pack.uuid != id) {
                    offered.required |= remote.required;
                    offered.packs.push(new.clone());
                }
            }
        }
        offered
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::HashMap, io::Write, net::Ipv4Addr};

    use axum::{
        Router,
        body::Bytes,
        extract::{Path, State},
        http::HeaderMap,
        response::IntoResponse,
        routing::get,
    };
    use zip::{ZipWriter, write::SimpleFileOptions};

    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// The data and the `ETag`, if it has one.
    type File = (Bytes, Option<&'static str>);

    /// A web server with files.
    #[derive(Clone, Default)]
    struct Web {
        files: Arc<std::sync::Mutex<HashMap<String, File>>>,
        downloads: Arc<std::sync::Mutex<Vec<String>>>,
    }

    impl Web {
        async fn start(&self) -> Result<String, std::io::Error> {
            let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
            let url = format!("http://{}", listener.local_addr()?);
            let router = Router::new()
                .route("/{*path}", get(Self::answer))
                .with_state(self.clone());
            tokio::spawn(async move { axum::serve(listener, router).await });
            Ok(url)
        }

        #[expect(clippy::unused_async, reason = "axum only takes async handlers")]
        async fn answer(
            State(web): State<Self>,
            Path(path): Path<String>,
            headers: HeaderMap,
        ) -> axum::response::Response {
            let file = web.files.lock().unwrap().get(&path).cloned();
            let Some((data, etag)) = file else {
                return StatusCode::NOT_FOUND.into_response();
            };
            if data.is_empty() {
                return StatusCode::BAD_GATEWAY.into_response();
            }
            let Some(etag) = etag else {
                web.downloads.lock().unwrap().push(path);
                return data.into_response();
            };
            if headers
                .get(IF_NONE_MATCH)
                .is_some_and(|known| known == etag)
            {
                return StatusCode::NOT_MODIFIED.into_response();
            }
            web.downloads.lock().unwrap().push(path);
            ([(ETAG, etag)], data).into_response()
        }

        fn put(&self, path: &str, data: impl Into<Bytes>, etag: Option<&'static str>) {
            let mut files = self.files.lock().unwrap();
            files.insert(path.to_owned(), (data.into(), etag));
        }

        fn downloads(&self) -> Vec<String> {
            std::mem::take(&mut self.downloads.lock().unwrap())
        }
    }

    fn mcpack(version: &str) -> Result<Vec<u8>, zip::result::ZipError> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("pack/manifest.json", SimpleFileOptions::default())?;
        let id = Uuid::from_u128(5);
        write!(
            zip,
            r#"{{"format_version":2,"header":{{"uuid":"{id}","version":{version}}}}}"#
        )?;
        Ok(zip.finish()?.into_inner())
    }

    fn remote(packs: Vec<LinkedPack>, url: &str) -> RemotePacks {
        RemotePacks::new(&ResourcePackConfig {
            packs,
            packforge_url: format!("{url}/"),
            ..Default::default()
        })
        .unwrap()
    }

    #[tokio::test]
    async fn new_builds_of_packforge_are_noticed() -> TestResult {
        let web = Web::default();
        let url = web.start().await?;
        let remote = remote(
            vec![LinkedPack {
                packforge: "sky".into(),
                ..Default::default()
            }],
            &url,
        );
        assert_eq!(remote.refresh(false).await.len(), 1);
        assert_eq!(remote.current().await.packs[0].java, None);

        let first = "a".repeat(40);
        web.put("sha/sky", first.clone(), None);
        assert!(remote.refresh(false).await.is_empty());
        let found = remote.current().await.packs[0].clone();
        assert_eq!(found.bedrock, None);
        assert_eq!(
            found.java,
            Some(JavaPack {
                url: format!("{url}/serve/sky.zip?{first}"),
                sha1: first
            })
        );

        let file = mcpack("[1, 0, 2]")?;
        web.put("serve/sky.mcpack", file.clone(), Some("\"1\""));
        web.downloads();
        for _ in 0..2 {
            assert!(remote.refresh(false).await.is_empty());
        }
        assert_eq!(
            web.downloads(),
            ["sha/sky", "serve/sky.mcpack", "sha/sky"],
            "the pack is only downloaded once"
        );
        let found = remote.current().await.packs[0].clone();
        let bedrock = found.bedrock.ok_or("no Bedrock pack")?;
        assert_eq!(bedrock.pack.uuid, Uuid::from_u128(5));
        assert_eq!(bedrock.pack.version, "1.0.2");
        assert_eq!(bedrock.pack.size, file.len() as u64);
        assert_eq!(bedrock.pack.download_url, format!("{url}/serve/sky.mcpack"));

        web.put("sha/sky", "b".repeat(40), None);
        web.put("serve/sky.mcpack", mcpack("\"1.0.3\"")?, Some("\"2\""));
        assert!(remote.refresh(false).await.is_empty());
        let newest = remote.current().await;
        let bedrock = newest.packs[0].bedrock.as_ref();
        assert_eq!(bedrock.map(|pack| &*pack.pack.version), Some("1.0.3"));

        // PackForge is down for a moment
        web.put("sha/sky", "", None);
        assert_eq!(remote.refresh(false).await.len(), 1);
        assert_eq!(remote.current().await, newest);
        Ok(())
    }

    #[tokio::test]
    async fn links_are_hashed_and_a_list_goes_below_them() -> TestResult {
        let web = Web::default();
        let url = web.start().await?;
        web.put("pack.zip", "PK pack", None);
        web.put("page", "<html>", None);
        let list = format!(
            r#"{{"prompt":"<red>Hi","packs":[{{"name":"sky","required":true,
            "java":{{"url":"https://example.com/a.zip","sha1":"{0}"}},
            "bedrock":{{"uuid":"{1}","version":"1.2.3","size":7,
            "download_url":"https://example.com/a.mcpack","mirror_url":"http://mirror/a"}}}}]}}"#,
            "c".repeat(40),
            Uuid::from_u128(9)
        );
        web.put("list", list, None);
        let link = |path: &str| LinkedPack {
            url: format!("{url}/{path}"),
            ..Default::default()
        };
        let remote = RemotePacks::new(&ResourcePackConfig {
            packs: vec![link("pack.zip"), link("page")],
            list_url: format!("{url}/list"),
            ..Default::default()
        })
        .ok_or("no packs")?;

        for _ in 0..2 {
            assert_eq!(remote.refresh(false).await.len(), 1);
        }
        let list = remote.current().await;
        assert_eq!(list.prompt, "<red>Hi");
        let [pack, page, listed] = &list.packs[..] else {
            return Err("expected three packs".into());
        };
        let sha1 = hex::encode(Sha1::digest("PK pack"));
        assert_eq!(pack.java.as_ref().map(|java| &java.sha1), Some(&sha1));
        assert_eq!(page.java, None);
        assert!(listed.required);
        let bedrock = listed.bedrock.as_ref().ok_or("no Bedrock pack")?;
        assert_eq!(bedrock.pack.version, "1.2.3");
        assert_eq!(bedrock.mirror_url, "http://mirror/a");

        let count = |downloads: Vec<String>, path| {
            downloads
                .iter()
                .filter(|download| *download == path)
                .count()
        };
        assert_eq!(count(web.downloads(), "pack.zip"), 1);
        remote.refresh(true).await;
        assert_eq!(count(web.downloads(), "pack.zip"), 1);
        Ok(())
    }
}
