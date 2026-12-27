use super::BlockEntity;
use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
use puffkin_util::math::position::BlockPos;

pub struct SculkCatalystBlockEntity {
    pub position: BlockPos,
    /// Vanilla `SculkSpreader.cursors`, only kept so that a saved world doesn't lose them.
    // TODO: Spread sculk where mobs die.
    cursors: Vec<NbtTag>,
}

impl BlockEntity for SculkCatalystBlockEntity {
    fn resource_location(&self) -> &'static str {
        Self::ID
    }

    fn get_position(&self) -> BlockPos {
        self.position
    }

    fn from_nbt(nbt: &puffkin_nbt::compound::NbtCompound, position: BlockPos) -> Self
    where
        Self: Sized,
    {
        Self {
            position,
            cursors: nbt.get_list("cursors").unwrap_or_default().to_vec(),
        }
    }

    fn write_nbt(&self, nbt: &mut NbtCompound) {
        nbt.put_list("cursors", self.cursors.clone());
    }

    fn chunk_data_nbt(&self) -> Option<NbtCompound> {
        let mut nbt = NbtCompound::new();
        self.write_nbt(&mut nbt);
        Some(nbt)
    }

    fn sends_saved_update_tag() -> bool {
        false
    }

    fn update_packet_nbt(&self) -> Option<NbtCompound> {
        None
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl SculkCatalystBlockEntity {
    pub const ID: &'static str = "minecraft:sculk_catalyst";
    #[must_use]
    pub const fn new(position: BlockPos) -> Self {
        Self {
            position,
            cursors: Vec::new(),
        }
    }
}
