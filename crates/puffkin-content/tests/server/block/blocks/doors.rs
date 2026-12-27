use puffkin_core::block::BlockHitResult;
use puffkin_core::block::common::doors::DoorProperties;
use puffkin_data::block_properties::DoubleBlockHalf;
use puffkin_data::dimension::Dimension;
use puffkin_data::{Block, BlockDirection};
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_world::chunk::ChunkData;
use puffkin_world::world::BlockFlags;

use crate::test_support::{java_sound_recipient, server};

/// `/setblock` can place a door without its other half.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn doors_open_with_and_without_their_other_half() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let lower = BlockPos::new(8, 64, 8);
    let chunk = ChunkData::empty_sync(0, 0);
    let loaded = &world.level.loaded_chunks;
    loaded.insert(lower.chunk_position(), chunk);
    let (player, _stream) = java_sound_recipient(&server, &world, "DoorOpener")?;

    let block = &Block::OAK_DOOR;
    let state = |half, open| {
        let mut door = DoorProperties::default(block);
        door.half = half;
        door.open = open;
        door.to_state_id(block)
    };
    let flags = BlockFlags::NOTIFY_LISTENERS | BlockFlags::FORCE_STATE;
    let cursor = Vector3::new(0.5, 0.5, 1.0);
    let toggle = || {
        let hit = BlockHitResult {
            face: &BlockDirection::South,
            cursor_pos: &cursor,
        };
        world
            .block_registry
            .on_use(block, &player, &lower, &hit, &server, &world);
    };

    world.set_block_state(&lower, state(DoubleBlockHalf::Lower, false), flags);
    toggle();
    let opened = state(DoubleBlockHalf::Lower, true);
    assert_eq!(world.get_block_state_id(&lower), opened);
    assert!(world.get_block_state(&lower.up()).is_air());

    world.set_block_state(&lower.up(), state(DoubleBlockHalf::Upper, true), flags);
    toggle();
    for (pos, half) in [
        (lower, DoubleBlockHalf::Lower),
        (lower.up(), DoubleBlockHalf::Upper),
    ] {
        assert_eq!(world.get_block_state_id(&pos), state(half, false));
    }

    server.stop();
    server.shutdown().await;
    Ok(())
}
