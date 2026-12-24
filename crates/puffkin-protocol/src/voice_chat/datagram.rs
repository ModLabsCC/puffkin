//! Encrypted UDP packets that carry audio and keep the voice connection alive.

use std::fmt;

use aws_lc_rs::{
    aead::{AES_128_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey},
    constant_time::verify_slices_are_equal,
    rand,
};
use puffkin_util::math::vector3::Vector3;
use uuid::{Uuid, uuid};

use super::MAX_AUDIO_SIZE;
use crate::{
    ReadingError, VarInt,
    ser::{NetworkReadExt, NetworkReadSliceExt, NetworkWriteExt, WritingError},
};

/// First byte of every voice datagram.
const MAGIC: u8 = 0xFF;
const SECRET_SIZE: usize = 16;
const MAX_ENCRYPTED_SIZE: usize = 2048;

const MIC: u8 = 1;
const PLAYER_SOUND: u8 = 2;
const GROUP_SOUND: u8 = 3;
const LOCATION_SOUND: u8 = 4;
const AUTHENTICATE: u8 = 5;
const AUTHENTICATE_ACK: u8 = 6;
const PING: u8 = 7;
const KEEP_ALIVE: u8 = 8;
const CONNECTION_CHECK: u8 = 9;
const CONNECTION_CHECK_ACK: u8 = 10;

const WHISPER_FLAG: u8 = 1;

/// Takes the place of the player in a ping from outside the game.
const EXTERNAL_PING: Uuid = uuid!("58bc9ae9-c7a8-45e4-a11c-efbb67199425");
/// An id and a timestamp.
const EXTERNAL_PING_SIZE: usize = 24;

/// Splits a client's datagram into the player it claims to be from and the encrypted payload.
#[must_use]
pub fn split_datagram(mut datagram: &[u8]) -> Option<(Uuid, &[u8])> {
    if datagram.get_u8().ok()? != MAGIC {
        return None;
    }
    let player = datagram.get_uuid().ok()?;
    let payload = read_bytes(&mut datagram, MAX_ENCRYPTED_SIZE).ok()?;
    Some((player, payload))
}

/// The reply to a ping from outside the game, such as a monitoring service. It is not encrypted.
#[must_use]
pub fn external_ping_reply(player: Uuid, payload: &[u8]) -> Option<&[u8]> {
    (player == EXTERNAL_PING && payload.len() == EXTERNAL_PING_SIZE).then_some(payload)
}

fn read_bytes<'a>(data: &mut &'a [u8], bound: usize) -> Result<&'a [u8], ReadingError> {
    let length = usize::try_from(data.get_var_int()?.0)
        .ok()
        .filter(|length| *length <= bound)
        .ok_or_else(|| ReadingError::TooLarge(format!("more than {bound} bytes")))?;
    data.read_slice_borrowed(length)
}

fn write_bytes(buffer: &mut Vec<u8>, bytes: &[u8]) -> Result<(), WritingError> {
    buffer.write_var_int(&VarInt(bytes.len() as i32))?;
    buffer.write_slice(bytes)
}

/// The key shared with one client, sent to it over the game connection.
pub struct Secret {
    bytes: [u8; SECRET_SIZE],
    key: LessSafeKey,
}

impl Secret {
    /// Creates a random key, or `None` if the system has no randomness to offer.
    #[must_use]
    pub fn generate() -> Option<Self> {
        let mut bytes = [0; SECRET_SIZE];
        rand::fill(&mut bytes).ok()?;
        Self::from_bytes(bytes)
    }

    #[must_use]
    pub fn from_bytes(bytes: [u8; SECRET_SIZE]) -> Option<Self> {
        let key = LessSafeKey::new(UnboundKey::new(&AES_128_GCM, &bytes).ok()?);
        Some(Self { bytes, key })
    }

    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; SECRET_SIZE] {
        &self.bytes
    }

    /// Compares in constant time.
    #[must_use]
    pub fn matches(&self, bytes: &[u8; SECRET_SIZE]) -> bool {
        verify_slices_are_equal(&self.bytes, bytes).is_ok()
    }

    /// Encrypts `packet` into a complete datagram.
    #[must_use]
    pub fn seal(&self, packet: &ClientboundVoice) -> Option<Vec<u8>> {
        let mut data = packet.encode().ok()?;
        let mut iv = [0; NONCE_LEN];
        rand::fill(&mut iv).ok()?;
        let tag = self
            .key
            .seal_in_place_separate_tag(Nonce::assume_unique_for_key(iv), Aad::empty(), &mut data)
            .ok()?;

        let length = iv.len() + data.len() + tag.as_ref().len();
        let mut datagram = Vec::with_capacity(1 + VarInt::MAX_SIZE.get() + length);
        datagram.push(MAGIC);
        datagram.write_var_int(&VarInt(length as i32)).ok()?;
        datagram.extend_from_slice(&iv);
        datagram.extend_from_slice(&data);
        datagram.extend_from_slice(tag.as_ref());
        Some(datagram)
    }

    /// Decrypts and reads a payload from [`split_datagram`].
    #[must_use]
    pub fn open(&self, payload: &[u8]) -> Option<ServerboundVoice> {
        ServerboundVoice::decode(&self.decrypt(payload)?).ok()
    }

    fn decrypt(&self, payload: &[u8]) -> Option<Vec<u8>> {
        let (iv, encrypted) = payload.split_first_chunk::<NONCE_LEN>()?;
        let mut data = encrypted.to_vec();
        let length = self
            .key
            .open_in_place(Nonce::assume_unique_for_key(*iv), Aad::empty(), &mut data)
            .ok()?
            .len();
        data.truncate(length);
        Some(data)
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(..)")
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ServerboundVoice {
    Mic {
        audio: Vec<u8>,
        sequence: i64,
        whispering: bool,
    },
    Authenticate {
        player: Uuid,
        secret: [u8; SECRET_SIZE],
    },
    Ping,
    KeepAlive,
    ConnectionCheck,
}

impl ServerboundVoice {
    fn decode(mut data: &[u8]) -> Result<Self, ReadingError> {
        match data.get_u8()? {
            MIC => Ok(Self::Mic {
                audio: read_bytes(&mut data, MAX_AUDIO_SIZE)?.to_vec(),
                sequence: data.get_i64()?,
                whispering: data.get_bool()?,
            }),
            AUTHENTICATE => {
                let player = data.get_uuid()?;
                let mut secret = [0; SECRET_SIZE];
                data.read_bytes_to_buf(&mut secret)?;
                Ok(Self::Authenticate { player, secret })
            }
            PING => Ok(Self::Ping),
            KEEP_ALIVE => Ok(Self::KeepAlive),
            CONNECTION_CHECK => Ok(Self::ConnectionCheck),
            id => Err(ReadingError::Message(format!("unknown voice packet {id}"))),
        }
    }
}

pub enum ClientboundVoice<'a> {
    /// Audio played from the sender's position.
    PlayerSound {
        sender: Uuid,
        audio: &'a [u8],
        sequence: i64,
        distance: f32,
        whispering: bool,
    },
    /// Audio played without a position.
    GroupSound {
        sender: Uuid,
        audio: &'a [u8],
        sequence: i64,
    },
    /// Audio played from a fixed position, for senders whose entity the listener cannot see.
    LocationSound {
        sender: Uuid,
        position: Vector3<f64>,
        audio: &'a [u8],
        sequence: i64,
        distance: f32,
    },
    AuthenticateAck,
    KeepAlive,
    ConnectionCheckAck,
}

impl ClientboundVoice<'_> {
    fn encode(&self) -> Result<Vec<u8>, WritingError> {
        let mut data = Vec::new();
        let buffer = &mut data;
        match self {
            Self::PlayerSound {
                sender,
                audio,
                sequence,
                distance,
                whispering,
            } => {
                buffer.write_u8(PLAYER_SOUND)?;
                write_source(buffer, sender)?;
                write_audio(buffer, audio, *sequence)?;
                buffer.write_f32(*distance)?;
                buffer.write_u8(if *whispering { WHISPER_FLAG } else { 0 })?;
            }
            Self::GroupSound {
                sender,
                audio,
                sequence,
            } => {
                buffer.write_u8(GROUP_SOUND)?;
                write_source(buffer, sender)?;
                write_audio(buffer, audio, *sequence)?;
                buffer.write_u8(0)?;
            }
            Self::LocationSound {
                sender,
                position,
                audio,
                sequence,
                distance,
            } => {
                buffer.write_u8(LOCATION_SOUND)?;
                write_source(buffer, sender)?;
                for coordinate in [position.x, position.y, position.z] {
                    buffer.write_f64(coordinate)?;
                }
                write_audio(buffer, audio, *sequence)?;
                buffer.write_f32(*distance)?;
                buffer.write_u8(0)?;
            }
            Self::AuthenticateAck => buffer.write_u8(AUTHENTICATE_ACK)?,
            Self::KeepAlive => buffer.write_u8(KEEP_ALIVE)?,
            Self::ConnectionCheckAck => buffer.write_u8(CONNECTION_CHECK_ACK)?,
        }
        Ok(data)
    }
}

fn write_source(buffer: &mut Vec<u8>, sender: &Uuid) -> Result<(), WritingError> {
    // The client keeps one audio stream per channel id, and a player is one stream.
    buffer.write_uuid(sender)?;
    buffer.write_uuid(sender)
}

fn write_audio(buffer: &mut Vec<u8>, audio: &[u8], sequence: i64) -> Result<(), WritingError> {
    write_bytes(buffer, audio)?;
    buffer.write_i64(sequence)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAYER: Uuid = Uuid::from_bytes([0x11; 16]);

    #[test]
    fn aes_gcm_matches_nist_vector() {
        // AES-128-GCM test case 2 from the GCM specification.
        let secret = Secret::from_bytes([0; 16]).unwrap();
        let mut payload = vec![0; 12];
        payload.extend([
            0x03, 0x88, 0xda, 0xce, 0x60, 0xb6, 0xa3, 0x92, 0xf3, 0x28, 0xc2, 0xb9, 0x71, 0xb2,
            0xfe, 0x78,
        ]);
        payload.extend([
            0xab, 0x6e, 0x47, 0xd4, 0x2c, 0xec, 0x13, 0xbd, 0xf5, 0x3a, 0x67, 0xb2, 0x12, 0x57,
            0xbd, 0xdf,
        ]);
        assert_eq!(secret.decrypt(&payload), Some(vec![0; 16]));

        for bit in 0..payload.len() * 8 {
            let mut tampered = payload.clone();
            tampered[bit / 8] ^= 1 << (bit % 8);
            assert_eq!(secret.decrypt(&tampered), None, "bit {bit}");
        }
        for length in 0..payload.len() {
            assert_eq!(secret.decrypt(&payload[..length]), None, "{length} bytes");
        }
    }

    #[test]
    fn player_sound_plaintext_matches_known_bytes() {
        let packet = ClientboundVoice::PlayerSound {
            sender: PLAYER,
            audio: &[1, 2, 3],
            sequence: 7,
            distance: 24.0,
            whispering: true,
        };
        let mut expected = vec![2];
        expected.extend([0x11; 32]);
        expected.extend([3, 1, 2, 3]);
        expected.extend([0, 0, 0, 0, 0, 0, 0, 7]);
        expected.extend([0x41, 0xC0, 0, 0, 1]);
        assert_eq!(packet.encode().unwrap(), expected);
    }

    #[test]
    fn location_sound_plaintext_matches_known_bytes() {
        let packet = ClientboundVoice::LocationSound {
            sender: PLAYER,
            position: Vector3::new(1.0, -2.0, 0.5),
            audio: &[1, 2, 3],
            sequence: 7,
            distance: 24.0,
        };
        let mut expected = vec![4];
        expected.extend([0x11; 32]);
        expected.extend([0x3F, 0xF0, 0, 0, 0, 0, 0, 0]);
        expected.extend([0xC0, 0, 0, 0, 0, 0, 0, 0]);
        expected.extend([0x3F, 0xE0, 0, 0, 0, 0, 0, 0]);
        expected.extend([3, 1, 2, 3]);
        expected.extend([0, 0, 0, 0, 0, 0, 0, 7]);
        expected.extend([0x41, 0xC0, 0, 0, 0]);
        assert_eq!(packet.encode().unwrap(), expected);
    }

    #[test]
    fn external_pings_are_answered_with_their_payload() {
        let id = Uuid::from_bytes([
            0x58, 0xbc, 0x9a, 0xe9, 0xc7, 0xa8, 0x45, 0xe4, 0xa1, 0x1c, 0xef, 0xbb, 0x67, 0x19,
            0x94, 0x25,
        ]);
        let payload = [5; 24];
        assert_eq!(external_ping_reply(id, &payload), Some(&payload[..]));
        assert_eq!(external_ping_reply(id, &payload[1..]), None);
        assert_eq!(external_ping_reply(id, &[5; 25]), None);
        assert_eq!(external_ping_reply(PLAYER, &payload), None);
    }

    #[test]
    fn sealed_datagram_is_framed_and_uses_a_fresh_iv() {
        let secret = Secret::generate().unwrap();
        let first = secret.seal(&ClientboundVoice::KeepAlive).unwrap();
        let second = secret.seal(&ClientboundVoice::KeepAlive).unwrap();

        // 12 byte IV, 1 byte packet id, 16 byte tag.
        assert_eq!(first[..2], [0xFF, 29]);
        assert_eq!(first.len(), 31);
        assert_eq!(secret.decrypt(&first[2..]), Some(vec![8]));
        assert_ne!(first[2..14], second[2..14]);
    }

    #[test]
    fn reads_client_packets() {
        let mut mic = vec![1, 3, 1, 2, 3];
        mic.extend([0, 0, 0, 0, 0, 0, 0, 7, 1]);
        assert_eq!(
            ServerboundVoice::decode(&mic).unwrap(),
            ServerboundVoice::Mic {
                audio: vec![1, 2, 3],
                sequence: 7,
                whispering: true
            }
        );
        let mut authenticate = vec![5];
        authenticate.extend([0x11; 16]);
        authenticate.extend([0x33; 16]);
        assert_eq!(
            ServerboundVoice::decode(&authenticate).unwrap(),
            ServerboundVoice::Authenticate {
                player: PLAYER,
                secret: [0x33; 16]
            }
        );
        assert!(ServerboundVoice::decode(&[]).is_err());
        assert!(ServerboundVoice::decode(&[2]).is_err());

        let mut oversized = vec![1, 0xFC, 0x09];
        oversized.extend([0; 1276 + 9]);
        assert!(ServerboundVoice::decode(&oversized).is_err());
    }

    #[test]
    fn splits_only_well_formed_datagrams() {
        let datagram = |length: &[u8], payload: &[u8]| {
            let mut bytes = vec![0xFF];
            bytes.extend([0x11; 16]);
            bytes.extend(length);
            bytes.extend(payload);
            bytes
        };
        assert_eq!(
            split_datagram(&datagram(&[3], &[7, 8, 9])),
            Some((PLAYER, [7, 8, 9].as_slice()))
        );
        // Lengths 4, 2049, i32::MAX and -1.
        assert_eq!(split_datagram(&datagram(&[4], &[7, 8, 9])), None);
        assert_eq!(split_datagram(&datagram(&[0x81, 0x10], &[0; 2049])), None);
        assert_eq!(
            split_datagram(&datagram(&[0xFF, 0xFF, 0xFF, 0xFF, 0x07], &[])),
            None
        );
        assert_eq!(
            split_datagram(&datagram(&[0xFF, 0xFF, 0xFF, 0xFF, 0x0F], &[])),
            None
        );
        assert_eq!(split_datagram(&[0xFE, 0xFD, 9]), None);
        assert_eq!(split_datagram(&[]), None);
    }
}
