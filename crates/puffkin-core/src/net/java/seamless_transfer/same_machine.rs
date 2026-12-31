//! Gives the socket of a player to another server on the same machine, so that nothing has to be
//! in front of the two.
//!
//! The old server opens a Unix socket and names it in its offer. That the new one gets there
//! shows that both are on one machine. Once the player has left the old server, their TCP socket
//! goes along this way.
//!
//! Only one of the two may go on with the player. The new server does once it has written a byte
//! as a receipt, which fails after the old one stopped waiting for it.

use std::{
    io::{self, IoSlice, IoSliceMut},
    mem::MaybeUninit,
    os::fd::BorrowedFd,
    path::{Path, PathBuf},
    time::Duration,
};

use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, Shutdown, recvmsg, sendmsg, shutdown,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, Interest},
    net::{TcpStream, UnixListener, UnixStream},
    time::timeout,
};
use uuid::Uuid;

use super::{ANSWER_LIMIT, Token};
use crate::{
    net::java::{JavaClient, movable_socket::MovableSocket},
    server::Server,
};

/// How long somebody who connects may take to say who they are.
const TOKEN_LIMIT: Duration = Duration::from_millis(500);
const RECEIPT: u8 = 1;

/// Whether this server may give the connection of a player away. A proxy that logs players in has
/// to know where they are.
pub(super) const fn can_give(server: &Server, client: &JavaClient) -> bool {
    let proxy = &server.advanced_config.networking.proxy;
    client.socket.is_some() && !proxy.logs_players_in()
}

/// In `folder`, or a name that is no file if that is empty.
fn path(folder: &Path, id: Uuid) -> PathBuf {
    let name = format!("puffkin-transfer-{}", id.simple());
    if folder.as_os_str().is_empty() {
        format!("\0{name}").into()
    } else {
        folder.join(name)
    }
}

/// Where the old server waits for the new one.
pub(super) struct Meeting {
    listener: UnixListener,
    file: Option<PathBuf>,
}

impl Meeting {
    pub fn open(folder: &Path) -> io::Result<(Uuid, Self)> {
        let id = Uuid::new_v4();
        let path = path(folder, id);
        let listener = UnixListener::bind(&path)?;
        let file = (!folder.as_os_str().is_empty()).then_some(path);
        Ok((id, Self { listener, file }))
    }

    /// Waits for the server that chose this token. Others on this machine can find the socket too.
    pub async fn accept(self, token: &Token) -> io::Result<Passage> {
        loop {
            let (mut stream, _) = self.listener.accept().await?;
            let mut said = Token::default();
            let read = timeout(TOKEN_LIMIT, stream.read_exact(&mut said)).await;
            if matches!(read, Ok(Ok(_))) && said == *token {
                return Ok(Passage(stream));
            }
        }
    }
}

impl Drop for Meeting {
    fn drop(&mut self) {
        if let Some(file) = &self.file {
            let _ = std::fs::remove_file(file);
        }
    }
}

/// The way of a socket from one server to the other.
pub(super) struct Passage(UnixStream);

impl Passage {
    /// Fails if the old server is on another machine.
    pub async fn connect(folder: &Path, id: Uuid, token: &Token) -> io::Result<Self> {
        let mut stream = UnixStream::connect(path(folder, id)).await?;
        stream.write_all(token).await?;
        Ok(Self(stream))
    }

    /// Whether the new server has the connection with this socket. Otherwise it still belongs to
    /// this one. The halves of the connection must still exist.
    pub async fn give(mut self, socket: &MovableSocket) -> bool {
        // SAFETY: the caller keeps the connection, so the descriptor stays open.
        let descriptor = unsafe { BorrowedFd::borrow_raw(socket.descriptor) };
        let exchange = async {
            self.send(descriptor).await?;
            self.0.read_u8().await
        };
        let mut given = matches!(timeout(ANSWER_LIMIT, exchange).await, Ok(Ok(RECEIPT)));
        if !given {
            // From here on the new server cannot write a receipt, but it may just have done so
            let _ = shutdown(&self.0, Shutdown::Read);
            let mut receipt = [0];
            given = matches!(rustix::io::read(&self.0, &mut receipt), Ok(1));
        }
        if given {
            socket.set_moved();
        }
        given
    }

    async fn send(&self, descriptor: BorrowedFd<'_>) -> io::Result<()> {
        let send = || {
            let descriptors = [descriptor];
            let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
            let mut attached = SendAncillaryBuffer::new(&mut space);
            attached.push(SendAncillaryMessage::ScmRights(&descriptors));
            // Linux only attaches something to at least one byte
            let bytes = [IoSlice::new(&[0])];
            sendmsg(&self.0, &bytes, &mut attached, SendFlags::NOSIGNAL)?;
            Ok(())
        };
        self.0.async_io(Interest::WRITABLE, send).await
    }

    /// The connection of the player, and whether the old server knows that this one has it.
    pub async fn take(mut self) -> io::Result<(TcpStream, bool)> {
        let receive = || {
            let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
            let mut attached = RecvAncillaryBuffer::new(&mut space);
            let mut byte = [0];
            recvmsg(
                &self.0,
                &mut [IoSliceMut::new(&mut byte)],
                &mut attached,
                RecvFlags::CMSG_CLOEXEC,
            )?;
            let descriptor = attached.drain().find_map(|message| match message {
                RecvAncillaryMessage::ScmRights(mut descriptors) => descriptors.next(),
                _ => None,
            });
            descriptor.ok_or_else(|| io::ErrorKind::UnexpectedEof.into())
        };
        let descriptor = self.0.async_io(Interest::READABLE, receive).await?;
        let stream = std::net::TcpStream::from(descriptor);
        stream.set_nonblocking(true)?;
        let stream = TcpStream::from_std(stream)?;
        let is_known = self.0.write_u8(RECEIPT).await.is_ok();
        Ok((stream, is_known))
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use tokio::net::TcpListener;

    use super::*;
    use crate::net::java::movable_socket::split;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// The connection of a player on its server, and their side of it.
    async fn connection() -> io::Result<(TcpStream, TcpStream)> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let player = TcpStream::connect(listener.local_addr()?).await?;
        Ok((listener.accept().await?.0, player))
    }

    async fn meet(folder: &Path) -> io::Result<(Passage, Passage)> {
        let token = Token::default();
        let (id, meeting) = Meeting::open(folder)?;
        // Somebody else who found the socket
        let _stranger = Passage::connect(folder, id, &[1; 32]).await?;
        let new = Passage::connect(folder, id, &token).await?;
        Ok((meeting.accept(&token).await?, new))
    }

    #[tokio::test]
    async fn a_connection_goes_on_after_the_old_server_dropped_it() -> TestResult {
        let folder = tempfile::tempdir()?;
        for folder in [Path::new(""), folder.path()] {
            let (connection, mut player) = connection().await?;
            let (socket, mut read, mut write) = split(connection);
            player.write_all(b"1").await?;
            assert_eq!(read.read_u8().await?, b'1');
            write.write_all(b"2").await?;

            let (old, new) = meet(folder).await?;
            let (is_given, taken) = tokio::join!(old.give(&socket), new.take());
            let (mut connection, is_known) = taken?;
            assert!(is_given && is_known);
            drop((read, write));
            player.write_all(b"3").await?;
            assert_eq!(connection.read_u8().await?, b'3');
            connection.write_all(b"4").await?;
            drop(connection);
            let mut received = String::new();
            player.read_to_string(&mut received).await?;
            assert_eq!(received, "24");
        }
        assert!(folder.path().read_dir()?.next().is_none());
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn only_one_server_goes_on_with_a_connection() -> TestResult {
        let (connection, mut player) = connection().await?;
        let (socket, read, mut write) = split(connection);
        let (old, new) = meet(Path::new("")).await?;
        // The new server hangs until the old one has given up
        assert!(!old.give(&socket).await);
        let (late, is_known) = new.take().await?;
        assert!(!is_known);
        drop(late);
        write.write_all(b"1").await?;
        assert_eq!(player.read_u8().await?, b'1');
        drop((read, write));
        assert_eq!(player.read(&mut [0]).await?, 0);

        // The new server is gone
        let (old, new) = meet(Path::new("")).await?;
        drop(new);
        assert!(!old.give(&socket).await);
        Ok(())
    }
}
