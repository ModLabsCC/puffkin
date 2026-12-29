use std::io::{Error, Write};

use uuid::Uuid;

use crate::serial::PacketWrite;

/// Bedrock sends the two halves of a UUID as little-endian numbers.
impl PacketWrite for Uuid {
    fn write<W: Write>(&self, writer: &mut W) -> Result<(), Error> {
        let (most, least) = self.as_u64_pair();
        most.write(writer)?;
        least.write(writer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::serial::{PacketRead, PacketReadSlice};

    /// A real client got these bytes as the ID of a pack and asked for the pack with this ID.
    #[test]
    fn uuids_have_the_byte_order_of_the_client() {
        let bytes = 0x322c_67b6_f71c_35dc_ae44_fa42_0c12_2014u128.to_be_bytes();
        let id = Uuid::from_u128(0xdc35_1cf7_b667_2c32_1420_120c_42fa_44ae);

        let mut written = Vec::new();
        id.write(&mut written).unwrap();
        assert_eq!(written, bytes);
        assert_eq!(Uuid::read(&mut &bytes[..]).unwrap(), id);
        assert_eq!(Uuid::read_slice(&mut &bytes[..]).unwrap(), id);
    }
}
