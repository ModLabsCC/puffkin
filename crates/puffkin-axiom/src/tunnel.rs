//! Large packets, which clients compress and send in parts.

use std::borrow::Cow;

use puffkin_protocol::ser::{NetworkReadExt, NetworkReadSliceExt, ReadingError};

/// The largest part, which stays below the limit of a custom payload.
pub const PART_SIZE: usize = 31_000;

const PART_FIRST: u8 = 1;
const PART_LAST: u8 = 2;
const PACKET_ZSTD: u8 = 1;

/// Room for the channel, size and flags in front of a packet.
const HEADER_SIZE: usize = 1024;

/// The parts of a packet that isn't complete yet.
#[derive(Default)]
pub struct PartialPacket {
    data: Vec<u8>,
    /// Whether the first part arrived. The parts of a packet without one are skipped.
    started: bool,
}

impl PartialPacket {
    /// Adds one part and returns the packet once it is complete.
    pub fn push(&mut self, part: &[u8], max_size: usize) -> Result<Option<Vec<u8>>, ReadingError> {
        if part.len() > PART_SIZE {
            return Err(ReadingError::TooLarge("split buffer".to_string()));
        }
        let Some((flags, data)) = part.split_first() else {
            return Err(ReadingError::CleanEOF("split buffer".to_string()));
        };
        if flags & PART_FIRST != 0 {
            self.data.clear();
            self.started = true;
        } else if !self.started {
            return Ok(None);
        }
        if self.data.len() + data.len() > max_size + HEADER_SIZE {
            return Err(ReadingError::TooLarge("packet".to_string()));
        }
        self.data.extend_from_slice(data);
        if flags & PART_LAST == 0 {
            return Ok(None);
        }
        self.started = false;
        Ok(Some(std::mem::take(&mut self.data)))
    }
}

/// Splits a complete packet into its channel and decompressed data.
pub fn open_packet(packet: &[u8], max_size: usize) -> Result<(&str, Cow<'_, [u8]>), ReadingError> {
    let mut reader = packet;
    let channel = reader.get_str_bounded_borrowed(HEADER_SIZE)?;
    let size = reader.get_i32_be()?;
    let flags = reader.get_u8()?;
    let size = usize::try_from(size)
        .ok()
        .filter(|size| *size <= max_size)
        .ok_or_else(|| ReadingError::TooLarge(format!("packet of {size} bytes")))?;
    if flags & PACKET_ZSTD == 0 {
        return Ok((channel, Cow::Borrowed(reader)));
    }
    let data = zrip::decompress_with_limit(reader, size)
        .map_err(|error| ReadingError::Message(format!("Zstd failed to decompress: {error}")))?;
    if data.len() != size {
        return Err(ReadingError::Message(
            "uncompressed size didn't match real size".to_string(),
        ));
    }
    Ok((channel, Cow::Owned(data)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use puffkin_protocol::ser::NetworkWriteExt;

    fn packet(body: &[u8], size: i32, flags: u8) -> Vec<u8> {
        let mut packet = Vec::new();
        packet.write_string("axiom:set_buffer").unwrap();
        packet.write_i32_be(size).unwrap();
        packet.write_u8(flags).unwrap();
        packet.extend_from_slice(body);
        packet
    }

    #[test]
    fn parts_join_in_order_and_strays_are_skipped() {
        let mut partial = PartialPacket::default();
        assert_eq!(partial.push(&[0, 9, 9], 100).unwrap(), None);
        assert_eq!(partial.push(&[PART_LAST, 9], 100).unwrap(), None);
        assert_eq!(partial.push(&[PART_FIRST, 7], 100).unwrap(), None);
        // A new first part replaces what was collected.
        assert_eq!(partial.push(&[PART_FIRST, 1, 2], 100).unwrap(), None);
        assert_eq!(partial.push(&[0, 3], 100).unwrap(), None);
        assert_eq!(
            partial.push(&[PART_LAST, 4], 100).unwrap(),
            Some(vec![1, 2, 3, 4])
        );
        assert_eq!(partial.push(&[PART_LAST, 5], 100).unwrap(), None);
        assert_eq!(
            partial.push(&[PART_FIRST | PART_LAST, 6], 100).unwrap(),
            Some(vec![6])
        );
    }

    #[test]
    fn parts_cannot_pile_up() {
        let mut partial = PartialPacket::default();
        assert!(partial.push(&[], 100).is_err());
        assert!(partial.push(&vec![0; PART_SIZE + 1], 100).is_err());
        assert_eq!(
            partial
                .push(&[&[PART_FIRST][..], &[0; 1000]].concat(), 100)
                .unwrap(),
            None
        );
        assert!(partial.push(&[0; 1000], 100).is_err());
    }

    #[test]
    fn packets_open_with_and_without_compression() {
        let body = b"axiom axiom axiom axiom axiom axiom";
        let size = body.len() as i32;
        let plain = packet(body, size, 0);
        let (channel, data) = open_packet(&plain, 100).unwrap();
        assert_eq!((channel, data.as_ref()), ("axiom:set_buffer", &body[..]));

        let compressed = zrip::compress(body, 3).unwrap();
        let zstd = packet(&compressed, size, PACKET_ZSTD);
        assert_eq!(open_packet(&zstd, 100).unwrap().1.as_ref(), &body[..]);

        // A client can't make the server unpack more than it announced or than allowed.
        for announced in [size - 1, size + 1, 101, -1] {
            let wrong = packet(&compressed, announced, PACKET_ZSTD);
            assert!(open_packet(&wrong, 100).is_err(), "{announced}");
        }
    }
}
