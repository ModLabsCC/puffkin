use puffkin_data::{
    Block, BlockStateId,
    item::JavaToBedrockItemMapping,
    tag::{Block as BlockTag, Taggable},
};
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::math::position::BlockPos;
use puffkin_world::chunk::ChunkData;
use puffkin_world::chunk::palette::BlockPalette;

use super::bedrock::BedrockBlockActorBuilder;

/// Bedrock reads a bed's color from its block actor. Java beds have no block entity, so the actor
/// is built from the state.
#[must_use]
pub fn build_bed_actor(position: BlockPos, state_id: BlockStateId) -> Option<NbtCompound> {
    let block = Block::from_state_id(state_id);
    if !block.has_tag(&BlockTag::MINECRAFT_BEDS) {
        return None;
    }
    let color = JavaToBedrockItemMapping::from_java_item_id(block.item_id)?
        .bedrock_data
        .try_into()
        .ok()?;
    Some(
        BedrockBlockActorBuilder::new("Bed", position)
            .put_byte("color", color)
            .finish(),
    )
}

/// The actors of all beds in a chunk.
#[must_use]
pub fn chunk_bed_actors(chunk: &ChunkData) -> Vec<NbtCompound> {
    let is_bed =
        |state: BlockStateId| Block::from_state_id(state).has_tag(&BlockTag::MINECRAFT_BEDS);
    let sections = chunk
        .section
        .block_sections
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let size = BlockPalette::SIZE as i32;
    let mut actors = Vec::new();
    for (index, section) in sections.iter().enumerate() {
        if !section.contains_matching(is_bed) {
            continue;
        }
        let origin = BlockPos::new(
            chunk.x * size,
            chunk.section.min_y + index as i32 * size,
            chunk.z * size,
        );
        for (index, state) in section.iter().enumerate() {
            let index = index as i32;
            let position = origin.add(index % size, index / (size * size), index / size % size);
            actors.extend(build_bed_actor(position, state));
        }
    }
    actors
}

#[cfg(test)]
mod tests {
    use puffkin_data::Block;
    use puffkin_util::math::position::BlockPos;
    use puffkin_world::chunk::ChunkData;

    use super::{build_bed_actor, chunk_bed_actors};

    #[test]
    fn bedrock_block_actor_uses_the_java_bed_color() {
        let actor =
            |block: &Block| build_bed_actor(BlockPos::new(5, 64, 7), block.default_state.id);
        let blue = actor(&Block::BLUE_BED).unwrap();
        let red = actor(&Block::RED_BED).unwrap();

        assert_eq!(blue.get_string("id"), Some("Bed"));
        assert_eq!(blue.get_byte("color"), Some(11));
        assert_eq!(red.get_byte("color"), Some(14));
        assert_eq!(blue.get_int("x"), Some(5));
        assert_eq!(blue.get_bool("isMovable"), Some(true));
        assert!(actor(&Block::STONE).is_none());
    }

    #[test]
    fn chunks_have_an_actor_for_each_bed() {
        let chunk = ChunkData::empty_sync(-2, 3);
        chunk
            .section
            .set_block_absolute_y(5, 70, 9, Block::BLUE_BED.default_state.id);

        let actors = chunk_bed_actors(&chunk);
        assert_eq!(actors.len(), 1);
        for (key, value) in [("x", -27), ("y", 70), ("z", 57)] {
            assert_eq!(actors[0].get_int(key), Some(value), "{key}");
        }
    }
}
