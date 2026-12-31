use std::io;

use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use snow::{Builder, HandshakeState, TransportState};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Both sides prove that they know the secret, and what they say stays unknown even to somebody
/// who learns it later.
const PATTERN: &str = "Noise_NNpsk0_25519_AESGCM_SHA256";
/// The limit of Noise for one message.
const MAX_FRAME_BYTES: usize = 65535;
const TAG_BYTES: usize = 16;
/// The first two messages only have a public key and a tag.
const HANDSHAKE_BYTES: usize = 32 + TAG_BYTES;
/// What fits in a frame next to the tag and whether another one follows.
const MAX_PART_BYTES: usize = MAX_FRAME_BYTES - TAG_BYTES - 1;
const MAX_MESSAGE_BYTES: usize = 4 * 1024 * 1024;

#[derive(thiserror::Error, Debug)]
pub(super) enum ChannelError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("the other server has another secret or no seamless transfers")]
    Handshake(snow::Error),
    #[error(transparent)]
    Encryption(#[from] snow::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("a message is too long")]
    TooLong,
}

/// An encrypted conversation between two servers that know the same secret.
pub(super) struct Channel<R, W> {
    reader: R,
    writer: W,
    noise: TransportState,
}

impl<R: AsyncRead + Unpin, W: AsyncWrite + Unpin> Channel<R, W> {
    pub async fn connect(mut reader: R, mut writer: W, secret: &str) -> Result<Self, ChannelError> {
        let key = Sha256::digest(secret).into();
        let mut noise = builder(&key)?.build_initiator()?;
        write_handshake(&mut writer, &mut noise).await?;
        read_handshake(&mut reader, &mut noise).await?;
        Ok(Self {
            reader,
            writer,
            noise: noise.into_transport_mode()?,
        })
    }

    pub async fn accept(mut reader: R, mut writer: W, secret: &str) -> Result<Self, ChannelError> {
        let key = Sha256::digest(secret).into();
        let mut noise = builder(&key)?.build_responder()?;
        read_handshake(&mut reader, &mut noise).await?;
        write_handshake(&mut writer, &mut noise).await?;
        Ok(Self {
            reader,
            writer,
            noise: noise.into_transport_mode()?,
        })
    }

    pub async fn send<T: Serialize>(&mut self, message: &T) -> Result<(), ChannelError> {
        let message = serde_json::to_vec(message)?;
        let mut parts = message.chunks(MAX_PART_BYTES).peekable();
        let mut frame = vec![0; MAX_FRAME_BYTES];
        while let Some(part) = parts.next() {
            let part = [&[u8::from(parts.peek().is_some())], part].concat();
            let len = self.noise.write_message(&part, &mut frame)?;
            self.writer.write_u16(len as u16).await?;
            self.writer.write_all(&frame[..len]).await?;
        }
        self.writer.flush().await?;
        Ok(())
    }

    pub async fn receive<T: DeserializeOwned>(&mut self) -> Result<T, ChannelError> {
        let mut message = Vec::new();
        let mut frame = Vec::new();
        let mut part = vec![0; MAX_FRAME_BYTES];
        loop {
            frame.resize(self.reader.read_u16().await?.into(), 0);
            self.reader.read_exact(&mut frame).await?;
            let len = self.noise.read_message(&frame, &mut part)?;
            let Some((more, content)) = part[..len].split_first() else {
                return Err(io::Error::from(io::ErrorKind::InvalidData).into());
            };
            if message.len() + content.len() > MAX_MESSAGE_BYTES {
                return Err(ChannelError::TooLong);
            }
            message.extend_from_slice(content);
            if *more == 0 {
                return Ok(serde_json::from_slice(&message)?);
            }
        }
    }
}

fn builder(key: &[u8; 32]) -> Result<Builder<'_>, snow::Error> {
    Builder::new(PATTERN.parse()?).psk(0, key)
}

async fn write_handshake<W: AsyncWrite + Unpin>(
    writer: &mut W,
    noise: &mut HandshakeState,
) -> Result<(), ChannelError> {
    let mut message = [0; HANDSHAKE_BYTES];
    let len = noise.write_message(&[], &mut message)?;
    writer.write_all(&message[..len]).await?;
    writer.flush().await?;
    Ok(())
}

async fn read_handshake<R: AsyncRead + Unpin>(
    reader: &mut R,
    noise: &mut HandshakeState,
) -> Result<(), ChannelError> {
    let mut message = [0; HANDSHAKE_BYTES];
    reader.read_exact(&mut message).await?;
    noise
        .read_message(&message, &mut [])
        .map_err(ChannelError::Handshake)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const SECRET: &str = "the same on every server of a network";

    #[tokio::test]
    async fn long_messages_arrive_in_both_directions() -> TestResult {
        let (left, right) = tokio::io::duplex(1 << 12);
        let (left_read, left_write) = tokio::io::split(left);
        let (right_read, right_write) = tokio::io::split(right);
        let (left, right) = tokio::join!(
            Channel::connect(left_read, left_write, SECRET),
            Channel::accept(right_read, right_write, SECRET),
        );
        let (mut left, mut right) = (left?, right?);

        let long = "a".repeat(3 * MAX_FRAME_BYTES);
        let (sent, received) = tokio::join!(left.send(&long), right.receive::<String>());
        sent?;
        assert_eq!(received?, long);
        let (sent, received) = tokio::join!(right.send(&7), left.receive::<i32>());
        sent?;
        assert_eq!(received?, 7);
        Ok(())
    }

    #[tokio::test]
    async fn another_secret_is_refused() {
        let (left, right) = tokio::io::duplex(1 << 12);
        let (left_read, left_write) = tokio::io::split(left);
        let (right_read, right_write) = tokio::io::split(right);
        let accept = async {
            let accepted = Channel::accept(right_read, right_write, "another one").await;
            assert!(matches!(accepted, Err(ChannelError::Handshake(_))));
        };
        let (connected, ()) = tokio::join!(Channel::connect(left_read, left_write, SECRET), accept);
        assert!(matches!(connected, Err(ChannelError::Io(_))));
    }
}
