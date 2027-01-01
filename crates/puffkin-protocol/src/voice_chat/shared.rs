//! Packets between servers that share the voice channels of plugins.
//!
//! The start of a packet is readable for a relay between the servers, and the rest is encrypted.
//! `docs/shared-voice-channels.md` describes the format.

use std::{
    fmt,
    sync::atomic::{AtomicU64, Ordering},
};

use aws_lc_rs::{
    aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey},
    hmac, rand,
};
use uuid::Uuid;

use super::MAX_AUDIO_SIZE;
use crate::{
    ReadingError,
    ser::{NetworkReadExt, NetworkReadSliceExt, NetworkWriteExt, WritingError},
};

/// The last byte is the version of the format.
const MAGIC: [u8; 4] = *b"PVC\x01";

const HELLO: u8 = 0;
const MEMBERS: u8 = 1;
const VOICE: u8 = 2;

const DISABLED: u8 = 1;
const DISCONNECTED: u8 = 1 << 1;
const SPEAKING: u8 = 1 << 2;
const LEFT: u8 = 1 << 3;

const SPEAKS: u8 = 1;
const LISTENS: u8 = 1 << 1;

/// How many channels one packet can name, and so in how many one player can be.
pub const MAX_CHANNELS: usize = 100;
/// How many servers one hello can name.
pub const MAX_HEARD: usize = 40;
/// In bytes.
const MAX_NAME_LENGTH: usize = 64;
const TAG_SIZE: usize = 16;
/// Magic, kind, server, counter and number of channels.
const OPEN_SIZE: usize = MAGIC.len() + 1 + 8 + 8 + 1;
/// Enough to get through every usual tunnel in one piece. Only loud voices take more.
const MAX_MEMBERS_SIZE: usize = 1200 - OPEN_SIZE - TAG_SIZE;
/// The largest packet, which is a voice in all channels that are possible.
pub const MAX_PACKET_SIZE: usize =
    OPEN_SIZE + MAX_CHANNELS * 8 + 16 + 8 + MAX_AUDIO_SIZE + TAG_SIZE;

/// What all servers of a network have in common.
pub struct NetworkSecret(hmac::Key);

impl NetworkSecret {
    #[must_use]
    pub fn new(secret: &str) -> Self {
        Self(hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes()))
    }

    /// The number of a channel in packets. Without the secret, it does not give away the names.
    #[must_use]
    pub fn channel_number(&self, plugin: &str, channel: &str) -> u64 {
        let mut context = hmac::Context::with_key(&self.0);
        context.update(b"channel");
        context.update(&(plugin.len() as u64).to_be_bytes());
        context.update(plugin.as_bytes());
        context.update(channel.as_bytes());
        let tag = context.sign();
        tag.as_ref()
            .first_chunk()
            .map_or(0, |bytes| u64::from_be_bytes(*bytes))
    }

    /// Every run of a server has its own key, so that a counter is enough for the nonce.
    fn key_of(&self, server: u64) -> Option<LessSafeKey> {
        let mut context = hmac::Context::with_key(&self.0);
        context.update(b"packets");
        context.update(&server.to_be_bytes());
        let key = UnboundKey::new(&AES_256_GCM, context.sign().as_ref()).ok()?;
        Some(LessSafeKey::new(key))
    }
}

impl fmt::Debug for NetworkSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("NetworkSecret(..)")
    }
}

fn nonce(counter: u64) -> Nonce {
    let mut nonce = [0; NONCE_LEN];
    nonce[NONCE_LEN - 8..].copy_from_slice(&counter.to_be_bytes());
    Nonce::assume_unique_for_key(nonce)
}

/// A player in shared channels, as their server sees them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedMember {
    pub id: Uuid,
    pub name: String,
    /// Whether the player turned voice chat off.
    pub disabled: bool,
    /// Whether the player has no voice connection.
    pub disconnected: bool,
    pub is_speaking: bool,
    /// Whether the player is not on the server anymore.
    pub has_left: bool,
    /// Every shared channel the player is in.
    pub channels: Vec<MemberChannel>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemberChannel {
    pub number: u64,
    pub speaks: bool,
    pub listens: bool,
}

impl SharedMember {
    const fn size(&self) -> usize {
        // The UUID, the name with its length, the flags, and the channels with their number.
        16 + 1 + self.name.len() + 1 + 1 + self.channels.len() * 9
    }

    fn write(&self, buffer: &mut Vec<u8>) -> Result<(), WritingError> {
        buffer.write_uuid(&self.id)?;
        let name = &self.name[..self.name.floor_char_boundary(MAX_NAME_LENGTH)];
        buffer.write_u8(name.len() as u8)?;
        buffer.write_slice(name.as_bytes())?;
        let flag = |is_set: bool, flag: u8| if is_set { flag } else { 0 };
        buffer.write_u8(
            flag(self.disabled, DISABLED)
                | flag(self.disconnected, DISCONNECTED)
                | flag(self.is_speaking, SPEAKING)
                | flag(self.has_left, LEFT),
        )?;
        buffer.write_u8(channel_count(self.channels.len())?)?;
        for channel in &self.channels {
            buffer.write_u64(channel.number)?;
            buffer.write_u8(flag(channel.speaks, SPEAKS) | flag(channel.listens, LISTENS))?;
        }
        Ok(())
    }

    fn read(data: &mut &[u8]) -> Result<Self, ReadingError> {
        let id = data.get_uuid()?;
        let name_length = read_count(data, MAX_NAME_LENGTH)?;
        let name = String::from_utf8_lossy(data.read_slice_borrowed(name_length)?).into_owned();
        let flags = data.get_u8()?;
        let mut channels = Vec::new();
        for _ in 0..read_count(data, MAX_CHANNELS)? {
            let number = data.get_u64()?;
            let role = data.get_u8()?;
            channels.push(MemberChannel {
                number,
                speaks: role & SPEAKS != 0,
                listens: role & LISTENS != 0,
            });
        }
        Ok(Self {
            id,
            name,
            disabled: flags & DISABLED != 0,
            disconnected: flags & DISCONNECTED != 0,
            is_speaking: flags & SPEAKING != 0,
            has_left: flags & LEFT != 0,
            channels,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SharedPacket {
    /// Says what a server wants to hear, and which servers it hears.
    Hello {
        /// The channels in which somebody listens there.
        wanted: Vec<u64>,
        heard: Vec<u64>,
    },
    Members(Vec<SharedMember>),
    Voice {
        /// The channels in which the speaker can be heard.
        channels: Vec<u64>,
        speaker: Uuid,
        sequence: i64,
        /// Empty once the speaker stops.
        audio: Vec<u8>,
    },
}

impl SharedPacket {
    /// Divides what does not fit into one hello.
    #[must_use]
    pub fn hellos(wanted: &[u64], heard: &[u64]) -> Vec<Self> {
        let count = (wanted.len().div_ceil(MAX_CHANNELS))
            .max(heard.len().div_ceil(MAX_HEARD))
            .max(1);
        let (mut wanted, mut heard) = (wanted.chunks(MAX_CHANNELS), heard.chunks(MAX_HEARD));
        let mut next = || Self::Hello {
            wanted: wanted.next().unwrap_or_default().to_vec(),
            heard: heard.next().unwrap_or_default().to_vec(),
        };
        (0..count).map(|_| next()).collect()
    }

    /// Divides what does not fit into one packet.
    #[must_use]
    pub fn members(members: Vec<SharedMember>) -> Vec<Self> {
        let mut packets = Vec::new();
        let (mut part, mut size) = (Vec::new(), 0);
        for member in members {
            if size + member.size() > MAX_MEMBERS_SIZE {
                packets.push(Self::Members(std::mem::take(&mut part)));
                size = 0;
            }
            size += member.size();
            part.push(member);
        }
        if !part.is_empty() {
            packets.push(Self::Members(part));
        }
        packets
    }

    const fn kind(&self) -> u8 {
        match self {
            Self::Hello { .. } => HELLO,
            Self::Members(_) => MEMBERS,
            Self::Voice { .. } => VOICE,
        }
    }

    /// The channels that a relay has to know.
    fn open_channels(&self) -> &[u64] {
        match self {
            Self::Hello { wanted, .. } => wanted,
            Self::Members(_) => &[],
            Self::Voice { channels, .. } => channels,
        }
    }

    fn write_secret_part(&self, buffer: &mut Vec<u8>) -> Result<(), WritingError> {
        match self {
            Self::Hello { heard, .. } => heard
                .iter()
                .try_for_each(|server| buffer.write_u64(*server)),
            Self::Members(members) => members.iter().try_for_each(|member| member.write(buffer)),
            Self::Voice {
                speaker,
                sequence,
                audio,
                ..
            } => {
                buffer.write_uuid(speaker)?;
                buffer.write_i64(*sequence)?;
                buffer.write_slice(audio)
            }
        }
    }

    fn read(open: OpenPart, mut data: &[u8]) -> Result<Self, ReadingError> {
        let data = &mut data;
        match open.kind {
            HELLO => {
                let mut heard = Vec::new();
                while !data.is_empty() && heard.len() < MAX_HEARD {
                    heard.push(data.get_u64()?);
                }
                Ok(Self::Hello {
                    wanted: open.channels,
                    heard,
                })
            }
            MEMBERS => {
                let mut members = Vec::new();
                while !data.is_empty() {
                    members.push(SharedMember::read(data)?);
                }
                Ok(Self::Members(members))
            }
            VOICE => {
                let (speaker, sequence) = (data.get_uuid()?, data.get_i64()?);
                if data.len() > MAX_AUDIO_SIZE {
                    return Err(ReadingError::TooLarge("a voice packet".to_owned()));
                }
                Ok(Self::Voice {
                    channels: open.channels,
                    speaker,
                    sequence,
                    audio: data.to_vec(),
                })
            }
            kind => Err(ReadingError::Message(format!("unknown kind {kind}"))),
        }
    }
}

fn channel_count(count: usize) -> Result<u8, WritingError> {
    u8::try_from(count)
        .ok()
        .filter(|_| count <= MAX_CHANNELS)
        .ok_or_else(|| WritingError::Message(format!("more than {MAX_CHANNELS} channels")))
}

fn read_count(data: &mut &[u8], bound: usize) -> Result<usize, ReadingError> {
    let count = usize::from(data.get_u8()?);
    if count > bound {
        return Err(ReadingError::TooLarge(format!("more than {bound}")));
    }
    Ok(count)
}

/// What everybody can read of a packet, also without the secret.
#[derive(Debug, PartialEq, Eq)]
struct OpenPart {
    kind: u8,
    server: u64,
    counter: u64,
    channels: Vec<u64>,
}

impl OpenPart {
    fn write(&self, buffer: &mut Vec<u8>) -> Result<(), WritingError> {
        buffer.write_slice(&MAGIC)?;
        buffer.write_u8(self.kind)?;
        buffer.write_u64(self.server)?;
        buffer.write_u64(self.counter)?;
        buffer.write_u8(channel_count(self.channels.len())?)?;
        for channel in &self.channels {
            buffer.write_u64(*channel)?;
        }
        Ok(())
    }

    fn read(data: &mut &[u8]) -> Result<Self, ReadingError> {
        if data.read_slice_borrowed(MAGIC.len())? != MAGIC {
            return Err(ReadingError::Message("another format".to_owned()));
        }
        let (kind, server, counter) = (data.get_u8()?, data.get_u64()?, data.get_u64()?);
        let mut channels = Vec::new();
        for _ in 0..read_count(data, MAX_CHANNELS)? {
            channels.push(data.get_u64()?);
        }
        Ok(Self {
            kind,
            server,
            counter,
            channels,
        })
    }
}

/// Encrypts the packets of this run of the server.
pub struct Sealer {
    server: u64,
    key: LessSafeKey,
    counter: AtomicU64,
}

impl Sealer {
    /// Returns `None` if the system has no randomness to offer.
    #[must_use]
    pub fn new(secret: &NetworkSecret) -> Option<Self> {
        let mut server = [0; 8];
        rand::fill(&mut server).ok()?;
        Self::with_server(secret, u64::from_be_bytes(server))
    }

    fn with_server(secret: &NetworkSecret, server: u64) -> Option<Self> {
        Some(Self {
            server,
            key: secret.key_of(server)?,
            counter: AtomicU64::new(0),
        })
    }

    /// The number of this run of the server.
    #[must_use]
    pub const fn server(&self) -> u64 {
        self.server
    }

    /// Encrypts a packet. Returns `None` if it has more in it than is allowed.
    #[must_use]
    pub fn seal(&self, packet: &SharedPacket) -> Option<Vec<u8>> {
        let counter = self.counter.fetch_add(1, Ordering::Relaxed) + 1;
        let mut datagram = Vec::new();
        let open = OpenPart {
            kind: packet.kind(),
            server: self.server,
            counter,
            channels: packet.open_channels().to_vec(),
        };
        open.write(&mut datagram).ok()?;
        let mut secret_part = Vec::new();
        packet.write_secret_part(&mut secret_part).ok()?;
        let tag = self
            .key
            .seal_in_place_separate_tag(nonce(counter), Aad::from(&datagram), &mut secret_part)
            .ok()?;
        datagram.extend_from_slice(&secret_part);
        datagram.extend_from_slice(tag.as_ref());
        Some(datagram)
    }
}

/// The server that a packet says it is from.
#[must_use]
pub fn claimed_server(mut datagram: &[u8]) -> Option<u64> {
    OpenPart::read(&mut datagram).ok().map(|open| open.server)
}

/// Decrypts the packets of one run of another server.
pub struct Opener {
    key: LessSafeKey,
    received: Received,
}

impl Opener {
    #[must_use]
    pub fn new(secret: &NetworkSecret, server: u64) -> Option<Self> {
        Some(Self {
            key: secret.key_of(server)?,
            received: Received::default(),
        })
    }

    /// Returns `None` for a packet that has another secret, was changed or arrived before.
    #[must_use]
    pub fn open(&mut self, datagram: &[u8]) -> Option<SharedPacket> {
        let mut sealed = datagram;
        let open = OpenPart::read(&mut sealed).ok()?;
        let counter = open.counter;
        if !self.received.is_new(counter) {
            return None;
        }
        let head = &datagram[..datagram.len() - sealed.len()];
        let mut data = sealed.to_vec();
        let data = self
            .key
            .open_in_place(nonce(counter), Aad::from(head), &mut data)
            .ok()?;
        self.received.add(counter);
        SharedPacket::read(open, data).ok()
    }
}

/// Which packets have arrived, as they can come in another order and more than once.
#[derive(Default)]
struct Received {
    highest: u64,
    /// The lowest bit is for `highest`, and the next ones are for those before it.
    last: u128,
}

impl Received {
    fn is_new(&self, counter: u64) -> bool {
        (self.highest.checked_sub(counter))
            .is_none_or(|age| age < u64::from(u128::BITS) && self.last & (1 << age) == 0)
    }

    fn add(&mut self, counter: u64) {
        if let Some(age) = self.highest.checked_sub(counter) {
            self.last |= 1 << age;
        } else {
            let distance = u32::try_from(counter - self.highest).unwrap_or(u32::MAX);
            self.last = self.last.checked_shl(distance).unwrap_or(0) | 1;
            self.highest = counter;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAYER: Uuid = Uuid::from_bytes([0x11; 16]);

    // The next three are from the crypto module of Node.js.
    const CHANNEL: u64 = 0x7845_affd_960d_36da;
    const VOICE_PACKET: &str = concat!(
        "5056430102a1a2a3a4a5a6a7a800000000000000010201020304050607080000000000000009",
        "ba5a6081f5ed1cf5d4c40706e25e1e0026c4f7c9dd3e694a9ae76b",
        "d207505f3b369e33518741e4bf4e8fbf",
    );
    const MEMBERS_PACKET: &str = concat!(
        "5056430101a1a2a3a4a5a6a7a8000000000000000200",
        "0ca77a7354d363e595a2baebd61800c7927d965cadc3a2e79a9305a286df8650c7945dc670cb",
        "354af79e26091e7dbb887272480afaeae3",
    );

    fn voice(sequence: i64) -> SharedPacket {
        SharedPacket::Voice {
            channels: vec![0x0102_0304_0506_0708, 9],
            speaker: PLAYER,
            sequence,
            audio: vec![1, 2, 3],
        }
    }

    fn member(channels: usize) -> SharedMember {
        let channel = |number| MemberChannel {
            number: number as u64,
            speaks: number % 2 == 0,
            listens: true,
        };
        SharedMember {
            id: PLAYER,
            name: "Bo".to_owned(),
            disabled: true,
            disconnected: false,
            is_speaking: true,
            has_left: false,
            channels: (0..channels).map(channel).collect(),
        }
    }

    #[test]
    fn packets_match_known_bytes() {
        let secret = NetworkSecret::new("a long random text, the same on all servers");
        let sealer = Sealer::with_server(&secret, 0xA1A2_A3A4_A5A6_A7A8).unwrap();
        assert_eq!(secret.channel_number("arena", "team:red"), CHANNEL);
        assert_eq!(hex(&sealer.seal(&voice(7)).unwrap()), VOICE_PACKET);
        let members = SharedPacket::Members(vec![member(2)]);
        assert_eq!(hex(&sealer.seal(&members).unwrap()), MEMBERS_PACKET);
    }

    #[test]
    fn every_packet_arrives_once_and_only_unchanged() {
        let secret = NetworkSecret::new("secret");
        let sealer = Sealer::new(&secret).unwrap();
        let opener = || Opener::new(&secret, sealer.server()).unwrap();
        let packets = [
            SharedPacket::Hello {
                wanted: vec![1, 2],
                heard: vec![3],
            },
            SharedPacket::Members(vec![member(0), member(MAX_CHANNELS)]),
            voice(-5),
        ];
        let mut receiver = opener();
        for packet in packets {
            let datagram = sealer.seal(&packet).unwrap();
            assert_eq!(claimed_server(&datagram), Some(sealer.server()));
            assert_eq!(receiver.open(&datagram), Some(packet));
            assert_eq!(receiver.open(&datagram), None);
            for byte in 0..datagram.len() {
                let mut changed = datagram.clone();
                changed[byte] ^= 1;
                assert_eq!(opener().open(&changed), None, "byte {byte}");
                assert_eq!(opener().open(&datagram[..byte]), None, "{byte} bytes");
            }
        }
        let stranger = NetworkSecret::new("another");
        let datagram = sealer.seal(&voice(0)).unwrap();
        let mut receiver = Opener::new(&stranger, sealer.server()).unwrap();
        assert_eq!(receiver.open(&datagram), None);
    }

    #[test]
    fn late_packets_count_once_until_they_are_too_old() {
        let mut received = Received::default();
        let mut arrives = |counter| {
            let is_new = received.is_new(counter);
            if is_new {
                received.add(counter);
            }
            is_new
        };
        assert!(arrives(1));
        assert!(arrives(3));
        assert!(arrives(2));
        assert!(!arrives(1) && !arrives(2) && !arrives(3));
        assert!(arrives(130));
        assert!(!arrives(2) && !arrives(3));
        assert!(arrives(4));
        assert!(arrives(1_000_000));
        assert!(!arrives(130) && !arrives(999_872));
        assert!(arrives(999_873) && arrives(u64::MAX));
    }

    #[test]
    fn long_lists_are_divided() {
        let wanted: Vec<u64> = (0..250).collect();
        let heard: Vec<u64> = (0..41).collect();
        let hellos = SharedPacket::hellos(&wanted, &heard);
        let sizes = hellos.iter().map(|hello| match hello {
            SharedPacket::Hello { wanted, heard } => (wanted.len(), heard.len()),
            _ => (0, 0),
        });
        assert_eq!(sizes.collect::<Vec<_>>(), [(100, 40), (100, 1), (50, 0)]);
        assert_eq!(SharedPacket::hellos(&[], &[]).len(), 1);

        assert_eq!(SharedPacket::members(Vec::new()), []);
        let members = vec![member(MAX_CHANNELS); 3];
        let packets = SharedPacket::members(members.clone());
        let sealer = Sealer::new(&NetworkSecret::new("secret")).unwrap();
        let mut found = Vec::new();
        for packet in packets {
            assert!(sealer.seal(&packet).unwrap().len() <= 1200);
            if let SharedPacket::Members(members) = packet {
                found.extend(members);
            }
        }
        assert_eq!(found, members);
    }

    fn hex(bytes: &[u8]) -> String {
        format!("{bytes:02x?}").replace([',', ' ', '[', ']'], "")
    }
}
