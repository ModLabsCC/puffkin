use crate::test_support;
use puffkin_core::item::items::bucket::{try_pickup_fluid_at, try_place_liquid};
use puffkin_data::dimension::Dimension;
use puffkin_data::item::Item;
use puffkin_data::{Block, BlockDirection};
use puffkin_util::math::position::BlockPos;
use puffkin_world::chunk::ChunkData;
use puffkin_world::world::BlockFlags;

#[tokio::test]
async fn sign_bucket_pickup_rechecks_support() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let pos = BlockPos::new(5, 64, 5);
    world
        .level
        .loaded_chunks
        .insert(pos.chunk_position(), ChunkData::empty_sync(0, 0));
    for (sign, support) in [
        (&Block::OAK_SIGN, pos.down()),
        (&Block::BIRCH_WALL_SIGN, pos.add(0, 0, 1)),
        (&Block::POPLAR_HANGING_SIGN, pos.up()),
        (&Block::WARPED_WALL_HANGING_SIGN, pos.add(1, 0, 0)),
    ] {
        world.set_block_state(&support, Block::STONE.default_state.id, BlockFlags::empty());
        world.set_block_state(&pos, sign.default_state.id, BlockFlags::empty());
        let fill = || {
            try_place_liquid(
                &world,
                &Item::WATER_BUCKET,
                pos,
                BlockDirection::Up,
                false,
                None,
            )
        };
        assert_eq!(fill(), Some(pos));
        assert!(world.get_block_state_id(&pos).is_waterlogged());
        assert_eq!(try_pickup_fluid_at(&world, pos), Some(&Item::WATER_BUCKET));
        assert_eq!(world.get_block_state_id(&pos), sign.default_state.id);
        assert_eq!(fill(), Some(pos));
        // Suppress shape updates so pickup sees an unsupported sign.
        world.set_block_state(
            &support,
            Block::AIR.default_state.id,
            BlockFlags::UPDATE_KNOWN_SHAPE,
        );
        assert!(world.get_block_state_id(&pos).is_waterlogged());
        assert_eq!(try_pickup_fluid_at(&world, pos), Some(&Item::WATER_BUCKET));
        if sign == &Block::WARPED_WALL_HANGING_SIGN {
            assert_eq!(world.get_block_state_id(&pos), sign.default_state.id);
        } else {
            assert!(world.get_block_state(&pos).is_air(), "{}", sign.name);
        }
    }
    let edge = BlockPos::new(5, 64, 15);
    let wall = &Block::OAK_WALL_SIGN;
    let wet = wall
        .set_waterlogged(wall.default_state.id, true)
        .ok_or("missing waterlogged state")?;
    world.set_block_state(&edge, wet, BlockFlags::UPDATE_KNOWN_SHAPE);
    assert!(!world.is_loaded(&edge.add(0, 0, 1)));
    assert_eq!(try_pickup_fluid_at(&world, edge), Some(&Item::WATER_BUCKET));
    assert_eq!(world.get_block_state_id(&edge), wall.default_state.id);
    Ok(())
}
