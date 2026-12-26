//! Jigsaw structures that are generated in a running world.

use std::sync::Arc;

use puffkin_util::math::position::BlockPos;
use puffkin_util::random::RandomGenerator;
use puffkin_world::generation::structure::structures::jigsaw::PoolElementStructurePiece;
use puffkin_world::generation::structure::template::RegionPlacer;
use puffkin_world::world::BlockFlags;

use super::generation_cache::WorldGenerationCache;
use super::{World, WorldPortal};

/// Vanilla `SinglePoolElement.place` passes these flags on.
pub const JIGSAW_PIECE_FLAGS: BlockFlags =
    BlockFlags::NOTIFY_LISTENERS.union(BlockFlags::UPDATE_KNOWN_SHAPE);

/// Vanilla `JigsawPlacement.generateJigsaw`.
pub fn generate_jigsaw(
    world: &Arc<World>,
    pool: &str,
    target: &str,
    max_depth: i32,
    position: BlockPos,
    keep_jigsaws: bool,
) -> bool {
    let generator = world.level.world_gen();
    let Some(start) = generator.generate_jigsaw_pieces(pool, target, max_depth, position) else {
        return false;
    };
    let mut cache = WorldGenerationCache::new(world.clone(), &position);
    let mut level = RegionPlacer {
        chunk: &mut cache,
        block_registry: &WorldPortal(world.clone()),
    };
    let mut random = RandomGenerator::Shared(world.random().clone());
    let collector = (start.collector.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
    let pieces = collector.pieces.iter();
    for piece in pieces.filter_map(|piece| piece.as_any().downcast_ref()) {
        PoolElementStructurePiece::place_in_world(
            piece,
            &mut level,
            &mut random,
            None,
            position.0,
            keep_jigsaws,
        );
    }
    cache.apply_with(JIGSAW_PIECE_FLAGS);
    true
}
