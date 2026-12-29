//! Many players get the same chunk, so only one of their connections translates and compresses it.

use std::sync::{Arc, Mutex, PoisonError};

use bytes::Bytes;
use puffkin_java_multiversion::ChunkTranslator;
use puffkin_protocol::{
    CompressionLevel, CompressionThreshold, PacketEncodeError,
    java::packet_encoder::TCPNetworkEncoder,
};
use tokio::sync::SetOnce;

/// Everything that decides which bytes a connection writes for a chunk.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct FrameFormat {
    pub compression: Option<(CompressionThreshold, CompressionLevel)>,
    pub translator: Option<ChunkTranslator>,
}

impl FrameFormat {
    /// Whether framing `packet` is more than a copy.
    pub fn is_work(&self, packet: &[u8]) -> bool {
        self.translator.is_some()
            || self
                .compression
                .is_some_and(|(threshold, _)| packet.len() >= threshold)
    }

    fn frame(&self, packet: &[u8]) -> Result<Bytes, PacketEncodeError> {
        let mut encoder = TCPNetworkEncoder::new(Vec::new());
        if let Some(compression) = self.compression {
            encoder.set_compression(compression);
        }
        let mut out = Vec::new();
        match &self.translator {
            Some(translator) => {
                translator.translate(packet, |packet| encoder.frame_packet(packet, &mut out))?;
            }
            None => encoder.frame_packet(packet, &mut out)?,
        }
        out.shrink_to_fit();
        Ok(out.into())
    }
}

/// The frames of one format, or `None` if they could not be made.
type Slot = Arc<SetOnce<Option<Bytes>>>;

/// What connections write for one chunk packet, before encryption.
#[derive(Default)]
pub struct SharedFrames(Mutex<Vec<(FrameFormat, Slot)>>);

impl SharedFrames {
    /// The frames for `format`. The first one to ask adds them to `unframed` and has to run it.
    pub(super) fn get(
        &self,
        format: &FrameFormat,
        packet: &Bytes,
        unframed: &mut Unframed,
    ) -> Slot {
        let mut formats = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, slot)) = formats.iter().find(|(known, _)| known == format) {
            return slot.clone();
        }
        let slot = Slot::default();
        formats.push((format.clone(), slot.clone()));
        unframed.0.push((packet.clone(), slot.clone()));
        slot
    }
}

/// Packets this connection frames for all others. Dropping it lets them do it on their own.
#[derive(Default)]
pub(super) struct Unframed(Vec<(Bytes, Slot)>);

impl Unframed {
    pub const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn frame(self, format: &FrameFormat) {
        for (packet, slot) in &self.0 {
            let _ = slot.set(format.frame(packet).ok());
        }
    }
}

impl Drop for Unframed {
    fn drop(&mut self) {
        for (_, slot) in &self.0 {
            let _ = slot.set(None);
        }
    }
}
