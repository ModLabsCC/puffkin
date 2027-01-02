use puffkin_data::{
    Block, BlockStateId,
    item::JavaToBedrockItemMapping,
    tag::{Block as BlockTag, Taggable},
};
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::math::position::BlockPos;
use puffkin_world::chunk::ChunkData;
use puffkin_world::chunk::palette::BlockPalette;

use super::{bedrock::BedrockBlockActorBuilder, piston::PistonProps};

/// The Bedrock block actor of a block that has no block entity on Java, built from its state. Beds
/// have their color in it, and pistons whether their arm is out.
#[must_use]
pub fn build_state_actor(position: BlockPos, state_id: BlockStateId) -> Option<NbtCompound> {
    let block = Block::from_state_id(state_id);
    if block.has_tag(&BlockTag::MINECRAFT_BEDS) {
        let color = JavaToBedrockItemMapping::from_java_item_id(block.item_id)?
            .bedrock_data
            .try_into()
            .ok()?;
        return Some(
            BedrockBlockActorBuilder::new("Bed", position)
                .put_byte("color", color)
                .finish(),
        );
    }
    if !is_piston(block) {
        return None;
    }
    // Like Geyser's `PistonBlockEntity.buildStaticPistonTag`
    let is_extended = PistonProps::from_state_id(state_id).extended;
    let (state, progress) = if is_extended { (2, 1.0) } else { (0, 0.0) };
    Some(
        BedrockBlockActorBuilder::new("PistonArm", position)
            .movable(false)
            .put_byte("State", state)
            .put_byte("NewState", state)
            .put_float("Progress", progress)
            .put_float("LastProgress", progress)
            .put_bool("Sticky", block.works_like(&Block::STICKY_PISTON))
            .finish(),
    )
}

fn is_piston(block: &Block) -> bool {
    block.works_like(&Block::PISTON) || block.works_like(&Block::STICKY_PISTON)
}

/// The [`build_state_actor`]s of a chunk.
#[must_use]
pub fn chunk_state_actors(chunk: &ChunkData) -> Vec<NbtCompound> {
    let has_actor = |state| {
        let block = Block::from_state_id(state);
        block.has_tag(&BlockTag::MINECRAFT_BEDS) || is_piston(block)
    };
    let sections = chunk
        .section
        .block_sections
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let size = BlockPalette::SIZE as i32;
    let mut actors = Vec::new();
    for (index, section) in sections.iter().enumerate() {
        if !section.contains_matching(has_actor) {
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
            actors.extend(build_state_actor(position, state));
        }
    }
    actors
}

#[cfg(test)]
mod tests {
    use puffkin_data::Block;
    use puffkin_util::math::position::BlockPos;
    use puffkin_world::chunk::ChunkData;

    use super::{super::piston::PistonProps, build_state_actor, chunk_state_actors};

    #[test]
    fn bedrock_block_actor_uses_the_java_bed_color() {
        let actor =
            |block: &Block| build_state_actor(BlockPos::new(5, 64, 7), block.default_state.id);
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
    fn an_extended_piston_has_its_arm_out() {
        for (block, is_sticky) in [(&Block::PISTON, false), (&Block::STICKY_PISTON, true)] {
            for (extended, state, progress) in [(false, 0, 0.0), (true, 2, 1.0)] {
                let mut piston = PistonProps::default(block);
                piston.extended = extended;
                let state_id = piston.to_state_id(block);
                let actor = build_state_actor(BlockPos::new(5, 64, 7), state_id).unwrap();

                assert_eq!(actor.get_string("id"), Some("PistonArm"));
                assert_eq!(actor.get_bool("Sticky"), Some(is_sticky));
                for key in ["State", "NewState"] {
                    assert_eq!(actor.get_byte(key), Some(state), "{key}");
                }
                for key in ["Progress", "LastProgress"] {
                    assert_eq!(actor.get_float(key), Some(progress), "{key}");
                }
            }
        }
    }

    #[test]
    fn chunks_have_an_actor_for_each_bed_and_piston() {
        let chunk = ChunkData::empty_sync(-2, 3);
        for (x, block) in [
            (5, &Block::BLUE_BED),
            (6, &Block::STONE),
            (7, &Block::PISTON),
        ] {
            chunk
                .section
                .set_block_absolute_y(x, 70, 9, block.default_state.id);
        }

        let positions = chunk_state_actors(&chunk)
            .iter()
            .map(|actor| ["x", "y", "z"].map(|key| actor.get_int(key).unwrap()))
            .collect::<Vec<_>>();
        assert_eq!(positions, [[-27, 70, 57], [-25, 70, 57]]);
    }
}
