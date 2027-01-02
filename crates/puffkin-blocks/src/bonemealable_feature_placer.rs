use std::sync::Arc;

use puffkin_data::configured_feature::ConfiguredFeature as FeatureKey;
use puffkin_data::placed_feature::PlacedFeature;
use puffkin_data::{Block, BlockId};
use puffkin_util::math::position::BlockPos;
use puffkin_util::random::RandomGenerator;
use puffkin_world::generation::feature::configured_features::CONFIGURED_FEATURES;
use puffkin_world::generation::height_limit::HeightLimitView;

use puffkin_core::block::{BlockBehaviour, BlockMetadata, BonemealArgs};
use puffkin_core::world::World;
use puffkin_core::world::generation_cache::WorldGenerationCache;

/// Places a configured feature with the world's random source, like vanilla's `Feature.place`.
/// Only biome filters read `placed`, and bone meal features have none.
pub(super) fn place_feature(
    world: &Arc<World>,
    key: FeatureKey,
    placed: PlacedFeature,
    origin: BlockPos,
) {
    let Some(feature) = CONFIGURED_FEATURES.get(&key) else {
        return;
    };
    let portal = world.level.world_portal.load_full();
    let Some(portal) = portal.as_ref() else {
        return;
    };
    let mut cache = WorldGenerationCache::new(world.clone(), &origin);
    let mut random = RandomGenerator::Shared(world.random().clone());
    let (min_y, height) = (cache.bottom_y(), cache.height());
    feature.generate(
        &mut cache,
        &**portal,
        min_y,
        height,
        placed,
        &mut random,
        origin,
    );
    cache.apply();
}

/// Moss and pale moss: bone meal places their vegetation patch feature on the block above.
pub struct BonemealableFeaturePlacerBlock;

impl BlockMetadata for BonemealableFeaturePlacerBlock {
    fn ids() -> Box<[BlockId]> {
        [BlockId::MOSS_BLOCK, BlockId::PALE_MOSS_BLOCK].into()
    }
}

impl BlockBehaviour for BonemealableFeaturePlacerBlock {
    fn is_valid_bonemeal_target(&self, args: BonemealArgs<'_>) -> bool {
        args.world.get_block_state(&args.position.up()).is_air()
    }

    fn perform_bonemeal(&self, args: BonemealArgs<'_>) {
        let (key, placed) = if args.block.works_like(&Block::PALE_MOSS_BLOCK) {
            (
                FeatureKey::PaleMossPatchBonemeal,
                PlacedFeature::PaleMossPatch,
            )
        } else {
            (
                FeatureKey::MossPatchBonemeal,
                PlacedFeature::LushCavesVegetation,
            )
        };
        place_feature(args.world, key, placed, args.position.up());
    }
}
