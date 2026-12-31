//! Elsewhere, two processes cannot decide in one step which of them goes on with a connection.

#![expect(clippy::unused_async, reason = "the same functions as on Linux")]

use std::{io, path::Path};

use tokio::net::TcpStream;
use uuid::Uuid;

use super::Token;
use crate::{
    net::java::{JavaClient, movable_socket::MovableSocket},
    server::Server,
};

pub(super) const fn can_give(_: &Server, _: &JavaClient) -> bool {
    false
}

pub(super) enum Meeting {}

impl Meeting {
    pub fn open(_: &Path) -> io::Result<(Uuid, Self)> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub async fn accept(self, _: &Token) -> io::Result<Passage> {
        match self {}
    }
}

pub(super) enum Passage {}

impl Passage {
    pub async fn connect(_: &Path, _: Uuid, _: &Token) -> io::Result<Self> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub async fn give(self, _: &MovableSocket) -> bool {
        match self {}
    }

    pub async fn take(self) -> io::Result<(TcpStream, bool)> {
        match self {}
    }
}
