//! Framing and the few packets the bots read or write, for Minecraft 26.3 and 26.4.1.

use std::io;

use flate2::{Decompress, FlushDecompress};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};

/// Enough of a packet to read its id, a chunk position, a game time or an entity type.
const PREFIX: usize = 32;
const MAX_PACKET: usize = 1 << 23;

/// Packets from the server in the play state whose id differs between the two versions.
#[derive(Clone, Copy)]
pub struct Ids {
    pub protocol: i32,
    pub add_entity: i32,
    pub remove_entities: i32,
    pub chunk_batch_finished: i32,
    pub disconnect: i32,
    pub explode: i32,
    pub forget_chunk: i32,
    pub keep_alive: i32,
    pub chunk: i32,
    pub ping: i32,
    pub position: i32,
    pub health: i32,
    pub time: i32,
}

impl Ids {
    /// From `GameProtocols` of 26.3.
    const V777: Self = Self {
        protocol: 777,
        add_entity: 1,
        remove_entities: 78,
        chunk_batch_finished: 11,
        disconnect: 32,
        explode: 36,
        forget_chunk: 38,
        keep_alive: 45,
        chunk: 46,
        ping: 62,
        position: 73,
        health: 106,
        time: 115,
    };

    /// From `assets/packets.json`.
    const V779: Self = Self {
        protocol: 779,
        add_entity: 1,
        remove_entities: 79,
        chunk_batch_finished: 12,
        disconnect: 33,
        explode: 37,
        forget_chunk: 39,
        keep_alive: 46,
        chunk: 47,
        ping: 63,
        position: 74,
        health: 107,
        time: 116,
    };

    pub fn of(protocol: i32) -> Option<Self> {
        [Self::V777, Self::V779]
            .into_iter()
            .find(|ids| ids.protocol == protocol)
    }

    /// The others are only read as far as [`PREFIX`].
    pub fn whole(&self, id: i32) -> bool {
        [
            self.remove_entities,
            self.disconnect,
            self.keep_alive,
            self.ping,
            self.position,
        ]
        .contains(&id)
    }
}

pub struct Packet<'a> {
    pub id: i32,
    /// May end early if the packet is not [`Ids::whole`].
    pub body: &'a [u8],
}

pub struct Reader {
    stream: OwnedReadHalf,
    buffer: Vec<u8>,
    start: usize,
    end: usize,
    pub compressed: bool,
    inflater: Decompress,
    unpacked: Vec<u8>,
}

impl Reader {
    /// The next packet. `whole` says which ones have to be complete.
    pub async fn next(&mut self, whole: impl Fn(i32) -> bool) -> io::Result<Packet<'_>> {
        let (from, to) = loop {
            if let Some((length, at)) = varint(&self.buffer[self.start..self.end]) {
                let length = usize::try_from(length).map_err(|_| broken("negative length"))?;
                if length > MAX_PACKET {
                    return Err(broken("too long"));
                }
                let from = self.start + at;
                if from + length <= self.end {
                    break (from, from + length);
                }
                self.reserve(at + length);
            }
            self.fill().await?;
        };
        self.start = to;
        if !self.compressed {
            return packet(&self.buffer[from..to]);
        }
        let (size, at) = varint(&self.buffer[from..to]).ok_or_else(|| broken("no size"))?;
        let from = from + at;
        if size == 0 {
            return packet(&self.buffer[from..to]);
        }
        let size = usize::try_from(size).map_err(|_| broken("negative size"))?;
        if size > MAX_PACKET {
            return Err(broken("too large"));
        }
        self.inflate(from, to, size.min(PREFIX))?;
        let id = packet(&self.unpacked)?.id;
        if size > PREFIX && whole(id) {
            self.inflate(from, to, size)?;
        }
        packet(&self.unpacked)
    }

    fn inflate(&mut self, from: usize, to: usize, size: usize) -> io::Result<()> {
        self.inflater.reset(true);
        self.unpacked.clear();
        self.unpacked.resize(size, 0);
        self.inflater
            .decompress(
                &self.buffer[from..to],
                &mut self.unpacked,
                FlushDecompress::None,
            )
            .map_err(io::Error::other)?;
        if (self.inflater.total_out() as usize) < size {
            return Err(broken("too short"));
        }
        Ok(())
    }

    fn reserve(&mut self, size: usize) {
        if self.start + size > self.buffer.len() {
            self.buffer.copy_within(self.start..self.end, 0);
            self.end -= self.start;
            self.start = 0;
            if size > self.buffer.len() {
                self.buffer.resize(size, 0);
            }
        }
    }

    async fn fill(&mut self) -> io::Result<()> {
        if self.start == self.end {
            (self.start, self.end) = (0, 0);
        } else if self.end == self.buffer.len() {
            self.reserve(self.buffer.len() - self.start + 1);
        }
        let read = self.stream.read(&mut self.buffer[self.end..]).await?;
        if read == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.end += read;
        Ok(())
    }
}

fn broken(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

fn packet(bytes: &[u8]) -> io::Result<Packet<'_>> {
    let (id, at) = varint(bytes).ok_or_else(|| broken("no id"))?;
    Ok(Packet {
        id,
        body: &bytes[at..],
    })
}

pub struct Writer {
    stream: OwnedWriteHalf,
    queue: Vec<u8>,
    pub compressed: bool,
}

impl Writer {
    /// Every packet the bots send is below the threshold of all servers, so none is compressed.
    pub fn queue(&mut self, id: i32, body: &[u8]) {
        let mut packet = Vec::with_capacity(body.len() + 2);
        if self.compressed {
            packet.push(0);
        }
        put_varint(&mut packet, id);
        packet.extend_from_slice(body);
        put_varint(&mut self.queue, packet.len() as i32);
        self.queue.extend_from_slice(&packet);
    }

    pub async fn flush(&mut self) -> io::Result<()> {
        self.stream.write_all(&self.queue).await?;
        self.queue.clear();
        Ok(())
    }
}

pub async fn connect(port: u16) -> io::Result<(Reader, Writer)> {
    let stream = TcpStream::connect(("127.0.0.1", port)).await?;
    stream.set_nodelay(true)?;
    let (read, write) = stream.into_split();
    Ok((
        Reader {
            stream: read,
            buffer: vec![0; 1 << 16],
            start: 0,
            end: 0,
            compressed: false,
            inflater: Decompress::new(true),
            unpacked: Vec::new(),
        },
        Writer {
            stream: write,
            queue: Vec::new(),
            compressed: false,
        },
    ))
}

/// The number at the start of `bytes` and its length, or nothing if it is not complete.
pub fn varint(bytes: &[u8]) -> Option<(i32, usize)> {
    let mut value = 0;
    for (index, byte) in bytes.iter().take(5).enumerate() {
        value |= i32::from(byte & 0x7f) << (7 * index);
        if byte & 0x80 == 0 {
            return Some((value, index + 1));
        }
    }
    None
}

pub fn put_varint(out: &mut Vec<u8>, value: i32) {
    let mut rest = value as u32;
    while rest > 0x7f {
        out.push(rest as u8 | 0x80);
        rest >>= 7;
    }
    out.push(rest as u8);
}

pub fn put_string(out: &mut Vec<u8>, text: &str) {
    put_varint(out, text.len() as i32);
    out.extend_from_slice(text.as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_survive_the_way_there_and_back() {
        for value in [0, 1, 127, 128, 300, 2_097_151, i32::MAX, -1] {
            let mut bytes = Vec::new();
            put_varint(&mut bytes, value);
            assert_eq!(varint(&bytes), Some((value, bytes.len())));
            assert_eq!(varint(&bytes[..bytes.len() - 1]), None);
        }
    }

    #[test]
    fn only_known_versions_have_ids() {
        assert_eq!(Ids::of(777).map(|ids| ids.chunk), Some(46));
        assert_eq!(Ids::of(779).map(|ids| ids.chunk), Some(47));
        assert!(Ids::of(778).is_none());
    }
}
