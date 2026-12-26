//! Block entity data the way Axiom compresses it.

use std::{io::Cursor, sync::LazyLock};

use puffkin_data::{BlockStateId, block_properties::BLOCK_ENTITY_TYPES};
use puffkin_datafix::DataFixType;
use puffkin_nbt::{Nbt, compound::NbtCompound, deserializer::NbtReadHelperJava};
use puffkin_protocol::{
    VarInt,
    ser::{NetworkReadExt, NetworkReadSliceExt, NetworkWriteExt, ReadingError, WritingError},
};
use zrip::Dictionary;

use crate::{protocol::ClientVersion, wire::read_length};

/// `NbtAccounter`'s limit in the plugin.
const MAX_SIZE: usize = 0x2_0000;
/// The same with `allow_large_payloads`.
const MAX_LARGE_SIZE: usize = 0x20_0000;

/// The only dictionary there is.
const DICTIONARY_ID: u8 = 0;
/// Zstd's default.
const COMPRESSION_LEVEL: i32 = 3;

static DICTIONARY: LazyLock<Option<Dictionary>> = LazyLock::new(|| {
    Dictionary::from_bytes(include_bytes!("../assets/block_entities_v1.dict")).ok()
});

/// NBT that was compressed with the dictionary client and server share.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompressedBlockEntity {
    size: i32,
    data: Box<[u8]>,
}

impl CompressedBlockEntity {
    pub fn read(reader: &mut &[u8]) -> Result<Self, ReadingError> {
        let size = reader.get_var_int()?.0;
        let dictionary = reader.get_u8()?;
        if dictionary != DICTIONARY_ID {
            return Err(ReadingError::Message(format!(
                "unknown compression dictionary {dictionary}"
            )));
        }
        let length = read_length(reader, reader.len())?;
        Ok(Self {
            size,
            data: reader.read_slice_borrowed(length)?.into(),
        })
    }

    pub fn write(&self, data: &mut Vec<u8>) -> Result<(), WritingError> {
        data.write_var_int(&VarInt(self.size))?;
        data.write_u8(DICTIONARY_ID)?;
        data.write_var_int(&VarInt(self.data.len() as i32))?;
        data.write_slice(&self.data)
    }

    pub fn compress(nbt: NbtCompound) -> Option<Self> {
        let nbt = Nbt::new(String::new(), nbt).try_write().ok()?;
        let data = zrip::compress_with_dict(&nbt, COMPRESSION_LEVEL, DICTIONARY.as_ref()?).ok()?;
        Some(Self {
            size: nbt.len() as i32,
            data: data.into_boxed_slice(),
        })
    }

    /// How large the data is once it is decompressed.
    pub fn size(&self) -> usize {
        self.size.try_into().unwrap_or(0)
    }

    /// `None` for broken or too large data.
    pub fn decompress(&self, allow_large: bool) -> Option<NbtCompound> {
        let max_size = if allow_large {
            MAX_LARGE_SIZE
        } else {
            MAX_SIZE
        };
        let size = usize::try_from(self.size)
            .ok()
            .filter(|size| *size <= max_size)?;
        let nbt =
            zrip::decompress_with_dict_and_limit(&self.data, DICTIONARY.as_ref()?, size).ok()?;
        Nbt::read(&mut NbtReadHelperJava::new(Cursor::new(nbt.as_slice())))
            .ok()
            .map(|nbt| nbt.root_tag)
    }
}

/// The id in the data of the block entity that a block has.
pub fn block_entity_id(state: BlockStateId) -> Option<String> {
    let name = BLOCK_ENTITY_TYPES.get(usize::from(state.to_block().block_entity_type))?;
    Some(format!("minecraft:{name}"))
}

/// Compresses data with an id for a client.
pub fn compress_for(client: ClientVersion, mut nbt: NbtCompound) -> Option<CompressedBlockEntity> {
    client.downgrade(DataFixType::BlockEntity, &mut nbt);
    CompressedBlockEntity::compress(without_metadata(nbt))
}

/// Vanilla `BlockEntity.saveWithoutMetadata`.
pub fn without_metadata(mut nbt: NbtCompound) -> NbtCompound {
    for key in ["id", "x", "y", "z"] {
        nbt.child_tags.remove(key);
    }
    nbt
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sign() -> NbtCompound {
        let mut nbt = NbtCompound::new();
        nbt.put_string("id", "minecraft:sign".to_string());
        nbt.put_bool("is_waxed", true);
        nbt
    }

    #[test]
    fn block_entities_survive_the_trip() {
        let compressed = CompressedBlockEntity::compress(sign()).unwrap();
        let mut data = Vec::new();
        compressed.write(&mut data).unwrap();
        let mut reader = data.as_slice();
        let read = CompressedBlockEntity::read(&mut reader).unwrap();
        assert!(reader.is_empty());
        assert_eq!(read, compressed);
        assert_eq!(read.decompress(false).unwrap(), sign());
    }

    #[test]
    fn wrong_sizes_and_dictionaries_are_refused() {
        let compressed = CompressedBlockEntity::compress(sign()).unwrap();
        for size in [-1, 1, i32::MAX] {
            let wrong = CompressedBlockEntity {
                size,
                ..compressed.clone()
            };
            assert!(wrong.decompress(true).is_none(), "{size}");
        }
        assert!(CompressedBlockEntity::read(&mut [5, 1, 0].as_slice()).is_err());
        assert!(CompressedBlockEntity::read(&mut [5, 0, 9, 1].as_slice()).is_err());
    }
}
