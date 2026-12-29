use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf};

use tempfile::TempDir;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
use tokio_util::sync::CancellationToken;

use crate::release::{Error, Source, install};

// A shell script that calls itself version 0.10.0, signed with a key that no longer exists.
const ARCHIVE: &[u8] = include_bytes!("../assets/test/release.tgz");
const SIGNATURE: &str = include_str!("../assets/test/release.minisig");
/// Signed as version 0.11.0.
const OTHER_VERSION: &str = include_str!("../assets/test/other-version.minisig");
const KEY: &str = include_str!("../assets/test/test.pub");

/// Answers like GitHub.
async fn serve(archive: &[u8], signature: &str) -> Source {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let releases = format!("http://{}/releases", listener.local_addr().unwrap());
    let (archive, signature) = (archive.to_vec(), signature.to_owned());
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut request = [0; 1024];
            let length = stream.read(&mut request).await.unwrap();
            let request = String::from_utf8_lossy(&request[..length]);
            let body = match request.split(' ').nth(1).unwrap() {
                "/releases/latest/download/puffkin-X64-Linux.tar.gz.minisig" => {
                    signature.as_bytes()
                }
                "/releases/download/v0.10.0/puffkin-X64-Linux.tar.gz"
                | "/releases/download/v0.11.0/puffkin-X64-Linux.tar.gz" => &archive,
                _ => &[],
            };
            let head = format!(
                "HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length: {}\r\n\r\n",
                body.len()
            );
            stream.write_all(head.as_bytes()).await.unwrap();
            stream.write_all(body).await.unwrap();
        }
    });
    Source {
        releases,
        key: KEY.to_owned(),
    }
}

/// A folder with a program that has a link to it.
fn installed() -> (TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let program = folder.path().join("puffkin");
    fs::write(&program, "old").unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o750)).unwrap();
    let link = folder.path().join("link");
    std::os::unix::fs::symlink(&program, &link).unwrap();
    (folder, link)
}

async fn update(source: Source, program: &std::path::Path) -> Result<(), Error> {
    let release = source.newer_than("0.9.1+1.2-3").await?.unwrap();
    install(source, release, program, CancellationToken::new()).await
}

fn files(folder: &TempDir) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[tokio::test(flavor = "multi_thread")]
async fn a_release_replaces_the_program_and_keeps_the_old_one() {
    let (folder, link) = installed();
    // What the update before this one has left.
    fs::write(folder.path().join("puffkin.old"), "older").unwrap();
    update(serve(ARCHIVE, SIGNATURE).await, &link)
        .await
        .unwrap();
    assert_eq!(files(&folder), ["link", "puffkin", "puffkin.old"]);
    let program = folder.path().join("puffkin");
    assert!(fs::read_to_string(&program).unwrap().starts_with("#!"));
    let mode = fs::metadata(&program).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o750);
    let old = fs::read_to_string(folder.path().join("puffkin.old")).unwrap();
    assert_eq!(old, "old");
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_changes_without_the_right_signature() {
    let mut changed = ARCHIVE.to_vec();
    changed[40] ^= 1;
    // Somebody offers an old release as a new one.
    let renamed = SIGNATURE.replace("0.10.0", "0.11.0");
    for (archive, signature) in [(&*changed, SIGNATURE), (ARCHIVE, &renamed)] {
        let (folder, link) = installed();
        let result = update(serve(archive, signature).await, &link).await;
        assert!(matches!(result, Err(Error::Signature(_))), "{result:?}");
        assert_eq!(files(&folder), ["link", "puffkin"]);
        assert_eq!(fs::read_to_string(link).unwrap(), "old");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_that_does_not_answer_right_is_not_installed() {
    let (folder, link) = installed();
    let result = update(serve(ARCHIVE, OTHER_VERSION).await, &link).await;
    assert!(matches!(result, Err(Error::Program(_))), "{result:?}");
    assert_eq!(files(&folder), ["link", "puffkin"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_newer_releases_count() {
    let source = serve(ARCHIVE, SIGNATURE).await;
    for (version, is_older) in [
        ("0.9.1+1.2-3", true),
        ("0.10.0+1.3-3", false),
        ("0.10.1+1.2-3", false),
        ("1.0.0+1.2-3", false),
    ] {
        let newer = source.newer_than(version).await.unwrap();
        assert_eq!(newer.is_some(), is_older, "{version}");
    }
}
