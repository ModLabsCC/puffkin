//! A TCP socket that another process can go on with.

use std::{
    io::{self, IoSlice},
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll},
};

use tokio::{
    io::AsyncWrite,
    net::{
        TcpStream,
        tcp::{OwnedReadHalf, OwnedWriteHalf},
    },
};

#[derive(Clone)]
pub struct MovableSocket {
    /// Open as long as the connection has not been dropped.
    #[cfg(target_os = "linux")]
    pub descriptor: i32,
    moved: Arc<AtomicBool>,
}

#[cfg(target_os = "linux")]
impl MovableSocket {
    /// Dropping the connection no longer ends it, because another process has it.
    pub(super) fn set_moved(&self) {
        self.moved.store(true, Ordering::Release);
    }
}

/// [`OwnedWriteHalf`] shuts the socket down when it is dropped, for every process that has it.
pub(super) struct MovableWriteHalf {
    /// `None` only while this is dropped.
    half: Option<OwnedWriteHalf>,
    moved: Arc<AtomicBool>,
}

pub(super) fn split(stream: TcpStream) -> (MovableSocket, OwnedReadHalf, MovableWriteHalf) {
    let socket = MovableSocket {
        #[cfg(target_os = "linux")]
        descriptor: std::os::fd::AsRawFd::as_raw_fd(&stream),
        moved: Arc::default(),
    };
    let (read, write) = stream.into_split();
    let write = MovableWriteHalf {
        half: Some(write),
        moved: socket.moved.clone(),
    };
    (socket, read, write)
}

impl MovableWriteHalf {
    fn half(&mut self) -> io::Result<Pin<&mut OwnedWriteHalf>> {
        let half = self.half.as_mut().ok_or(io::ErrorKind::NotConnected)?;
        Ok(Pin::new(half))
    }
}

impl AsyncWrite for MovableWriteHalf {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.half()?.poll_write(cx, buf)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        self.half()?.poll_write_vectored(cx, bufs)
    }

    fn is_write_vectored(&self) -> bool {
        self.half
            .as_ref()
            .is_some_and(OwnedWriteHalf::is_write_vectored)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.half()?.poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.half()?.poll_shutdown(cx)
    }
}

impl Drop for MovableWriteHalf {
    fn drop(&mut self) {
        if self.moved.load(Ordering::Acquire)
            && let Some(half) = self.half.take()
        {
            half.forget();
        }
    }
}
