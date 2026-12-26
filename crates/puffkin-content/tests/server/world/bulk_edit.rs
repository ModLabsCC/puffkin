use crate::test_support::server;
use puffkin_core::world::bulk_edit::ChunkEdit;
use puffkin_data::Block;
use puffkin_data::biome::Biome;
use puffkin_data::dimension::Dimension;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector2::Vector2;
use puffkin_world::chunk::ChunkData;

/// Without block updates, everything that belongs to a block has to follow it anyway.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bulk_edits_keep_everything_about_blocks() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let chunk_pos = Vector2::new(0, 0);
    world
        .level
        .loaded_chunks
        .insert(chunk_pos, ChunkData::empty_sync(0, 0));

    let (lectern, lamp) = (BlockPos::new(4, 64, 4), BlockPos::new(12, 70, 12));
    let blocks = [
        // Skipped blocks must not mix up the others.
        (BlockPos::new(4, 10_000, 4), &Block::STONE),
        (lectern, &Block::LECTERN),
        (BlockPos::new(16, 64, 4), &Block::STONE),
        (lamp, &Block::GLOWSTONE),
    ]
    .map(|(pos, block)| (pos, block.default_state.id));
    let changed = |blocks, light| Some(ChunkEdit { blocks, light });
    assert_eq!(world.set_chunk_blocks(chunk_pos, blocks), changed(2, true));
    assert_eq!(world.set_chunk_blocks(chunk_pos, blocks), changed(0, false));

    let has_poi = |pos| {
        let mut poi = world
            .portal_poi
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        poi.get_type(&pos).is_some()
    };
    assert_eq!(world.get_block(&lamp), &Block::GLOWSTONE);
    assert!(world.get_block_entity(&lectern).is_some());
    assert!(has_poi(lectern));

    let stone = [(lectern, Block::STONE.default_state.id)];
    world.set_chunk_blocks(chunk_pos, stone);
    assert!(world.get_block_entity(&lectern).is_none());
    assert!(!has_poi(lectern));
    assert_eq!(world.set_chunk_blocks(Vector2::new(1, 0), stone), None);

    let cherry = [(lamp, Biome::CHERRY_GROVE.id)];
    assert_ne!(world.get_biome(&lamp), &Biome::CHERRY_GROVE);
    assert_eq!(world.set_chunk_biomes(chunk_pos, cherry), Some(true));
    assert_eq!(world.set_chunk_biomes(chunk_pos, cherry), Some(false));
    assert_eq!(world.get_biome(&lamp), &Biome::CHERRY_GROVE);
    assert_ne!(world.get_biome(&lamp.up()), &Biome::CHERRY_GROVE);
    server.shutdown().await;
    Ok(())
}
