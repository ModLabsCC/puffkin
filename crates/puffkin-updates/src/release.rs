use std::{
    ffi::OsString,
    fs,
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use flate2::read::GzDecoder;
use minisign_verify::{PublicKey, Signature};
use reqwest::{Client, Response};
use tempfile::{NamedTempFile, TempPath};
use tokio::{process::Command, runtime::Handle, time::timeout};
use tokio_util::sync::CancellationToken;

const RELEASES: &str = "https://github.com/ModLabsCC/puffkin/releases";
const ARCHIVE: &str = "puffkin-X64-Linux.tar.gz";
/// The program in the archive.
const PROGRAM: &str = "puffkin";
/// Only what was signed with the other half of this key gets installed.
const PUBLIC_KEY: &str = include_str!("../../puffkin/release.pub");

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// How long the download can pause.
const READ_TIMEOUT: Duration = Duration::from_secs(30);
const PROGRAM_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_SIGNATURE_BYTES: usize = 4096;
const MAX_ARCHIVE_BYTES: usize = 512 << 20;
const MAX_PROGRAM_BYTES: u64 = 2 << 30;

#[derive(thiserror::Error, Debug)]
pub enum Error {
    #[error("this build is not a release, so you have to replace the program yourself")]
    OwnBuild,
    #[error("this server does not own its process")]
    Embedded,
    #[error("another update is still running")]
    Busy,
    #[error("the server is stopping")]
    Stopping,
    #[error("the download failed: {0}")]
    Download(#[from] reqwest::Error),
    #[error("the download is too large")]
    TooLarge,
    #[error("the signature of the download is wrong: {0}")]
    Signature(#[from] minisign_verify::Error),
    #[error("the release has an unknown format")]
    Format,
    #[error("the new program does not run on this system: {0}")]
    Program(String),
    #[error("the program could not be replaced: {0}")]
    Io(#[from] io::Error),
}

/// Where releases come from, and the key they are signed with.
pub struct Source {
    pub releases: String,
    pub key: String,
}

impl Default for Source {
    fn default() -> Self {
        Self {
            releases: RELEASES.to_owned(),
            key: PUBLIC_KEY.to_owned(),
        }
    }
}

/// Only what the download page claims, until [`install`] has checked the signature.
pub struct Release {
    /// Such as `0.4.1+26.4.1-26.70`, with the versions of the game after the plus.
    pub version: String,
    signature: Signature,
}

impl Source {
    /// The newest release, if `version` is an older one.
    pub async fn newer_than(&self, version: &str) -> Result<Option<Release>, Error> {
        let address = format!("{}/latest/download/{ARCHIVE}.minisig", self.releases);
        let mut response = get(&client()?, &address).await?;
        let mut text = Vec::new();
        while let Some(part) = response.chunk().await? {
            text.extend_from_slice(&part);
            if text.len() > MAX_SIGNATURE_BYTES {
                return Err(Error::TooLarge);
            }
        }
        let signature = Signature::decode(&String::from_utf8_lossy(&text))?;
        let newest = signed_version(signature.trusted_comment())
            .ok_or(Error::Format)?
            .to_owned();
        let is_newer =
            number(&newest).ok_or(Error::Format)? > number(version).ok_or(Error::Format)?;
        Ok(is_newer.then_some(Release {
            version: newest,
            signature,
        }))
    }
}

/// `puffkin <version> (release, commit <hash>) <file>`, which `ci/release.py` signs with the file.
fn signed_version(comment: &str) -> Option<&str> {
    let (version, _) = comment
        .strip_prefix("puffkin ")?
        .strip_suffix(ARCHIVE)?
        .split_once(" (release, ")?;
    Some(version)
}

/// Without the versions of the game.
fn number(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.split('+').next()?.split('.');
    let number = [(); 3].map(|()| parts.next()?.parse().ok());
    match number {
        [Some(major), Some(minor), Some(patch)] if parts.next().is_none() => {
            Some([major, minor, patch])
        }
        _ => None,
    }
}

fn client() -> reqwest::Result<Client> {
    puffkin_auth::build_client(|builder| {
        builder
            .user_agent("Puffkin")
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(READ_TIMEOUT)
    })
}

async fn get(client: &Client, address: &str) -> reqwest::Result<Response> {
    client.get(address).send().await?.error_for_status()
}

/// Puts the program of a release in place of `program`. The old one stays next to it.
pub async fn install(
    source: Source,
    release: Release,
    program: &Path,
    stop: CancellationToken,
) -> Result<(), Error> {
    let program = program.to_owned();
    let runtime = Handle::current();
    tokio::task::spawn_blocking(move || {
        // The path can be a link, and the file behind it is the one to replace.
        let program = program.canonicalize()?;
        let folder = program.parent().ok_or(Error::Embedded)?;
        let archive = download(&source, &release, folder, &runtime, &stop)?;
        let new = unpack(archive, folder, &program)?;
        runtime.block_on(try_out(&new, &release.version))?;
        replace(new, &program)
    })
    .await
    .map_err(io::Error::from)?
}

/// The archive, once its signature is right.
fn download(
    source: &Source,
    release: &Release,
    folder: &Path,
    runtime: &Handle,
    stop: &CancellationToken,
) -> Result<NamedTempFile, Error> {
    let key = PublicKey::decode(&source.key)?;
    let mut check = key.verify_stream(&release.signature)?;
    let number = release.version.split('+').next().unwrap_or_default();
    let address = format!("{}/download/v{number}/{ARCHIVE}", source.releases);
    let mut response = runtime.block_on(get(&client()?, &address))?;
    let mut archive = temporary(folder)?;
    let mut size = 0;
    loop {
        let part = runtime.block_on(async {
            tokio::select! {
                part = response.chunk() => Ok(part?),
                () = stop.cancelled() => Err(Error::Stopping),
            }
        })?;
        let Some(part) = part else { break };
        size += part.len();
        if size > MAX_ARCHIVE_BYTES {
            return Err(Error::TooLarge);
        }
        check.update(&part);
        archive.write_all(&part)?;
    }
    check.finalize()?;
    archive.rewind()?;
    Ok(archive)
}

fn unpack(archive: NamedTempFile, folder: &Path, old: &Path) -> Result<TempPath, Error> {
    let mut archive = tar::Archive::new(GzDecoder::new(archive));
    for entry in archive.entries()? {
        let entry = entry?;
        if *entry.path()? == *Path::new(PROGRAM) {
            let mut new = temporary(folder)?;
            io::copy(&mut entry.take(MAX_PROGRAM_BYTES), &mut new)?;
            fs::set_permissions(new.path(), fs::metadata(old)?.permissions())?;
            new.as_file().sync_all()?;
            // Linux does not start a program that is still open for writing.
            return Ok(new.into_temp_path());
        }
    }
    Err(Error::Format)
}

/// Next to the program, because a file can only take the place of another one on the same disk.
fn temporary(folder: &Path) -> io::Result<NamedTempFile> {
    tempfile::Builder::new()
        .prefix(".puffkin-update-")
        .tempfile_in(folder)
}

/// Fails if the program needs a newer system, for example.
async fn try_out(program: &Path, version: &str) -> Result<(), Error> {
    let answer = Command::new(program)
        .arg("--version")
        .kill_on_drop(true)
        .output();
    let answer = timeout(PROGRAM_TIMEOUT, answer)
        .await
        .map_err(|error| Error::Program(error.to_string()))?
        .map_err(|error| Error::Program(error.to_string()))?;
    let expected = format!("puffkin {version} (release, ");
    if !String::from_utf8_lossy(&answer.stdout).starts_with(&expected) {
        let error = String::from_utf8_lossy(&answer.stderr);
        return Err(Error::Program(error.trim().to_owned()));
    }
    Ok(())
}

fn replace(new: TempPath, program: &Path) -> Result<(), Error> {
    let mut old = OsString::from(program);
    old.push(".old");
    let old = PathBuf::from(old);
    if old.exists() {
        fs::remove_file(&old)?;
    }
    // The program never misses, not even for a moment. Not every disk has links.
    if fs::hard_link(program, &old).is_err() {
        fs::copy(program, &old)?;
    }
    new.persist(program).map_err(|error| error.error)?;
    Ok(())
}
