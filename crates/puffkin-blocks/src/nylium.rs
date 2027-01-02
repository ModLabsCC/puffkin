use puffkin_data::configured_feature::ConfiguredFeature;
use puffkin_data::placed_feature::PlacedFeature;
use puffkin_data::{Block, BlockDirection, BlockState};
use puffkin_macros::puffkin_block_from_tag;
use puffkin_util::math::position::BlockPos;
use puffkin_world::lighting::LightEngine;
use puffkin_world::world::BlockFlags;

use super::bonemealable_feature_placer::place_feature;
use puffkin_core::block::{BlockBehaviour, BonemealArgs, RandomTickArgs};
use puffkin_core::world::World;

#[puffkin_block_from_tag("minecraft:nylium")]
pub struct NyliumBlock;

impl NyliumBlock {
    #[must_use]
    pub(crate) fn can_be_nylium_with_above(state: &BlockState, above_state: &BlockState) -> bool {
        let dampening = LightEngine::get_light_dampening_into(
            state,
            above_state,
            BlockDirection::Up,
            above_state.opacity,
        );
        dampening < 15
    }

    fn can_be_nylium(state: &BlockState, world: &World, pos: &BlockPos) -> bool {
        let above_pos = pos.up();
        if !world.is_loaded(&above_pos) {
            return true;
        }
        let above_state = world.get_block_state(&above_pos);
        Self::can_be_nylium_with_above(state, above_state)
    }
}

impl BlockBehaviour for NyliumBlock {
    fn random_tick(&self, args: RandomTickArgs<'_>) {
        let state = args.world.get_block_state(args.position);
        if !Self::can_be_nylium(state, args.world, args.position) {
            args.world.set_block_state(
                args.position,
                Block::NETHERRACK.default_state.id,
                BlockFlags::NOTIFY_ALL,
            );
        }
    }

    fn is_valid_bonemeal_target(&self, args: BonemealArgs<'_>) -> bool {
        let above = args.position.up();
        args.world.is_in_height_limit(above.0.y)
            && args.world.is_loaded(&above)
            && args.world.get_block_state(&above).is_air()
    }

    fn is_bonemeal_success(&self, _args: BonemealArgs<'_>) -> bool {
        true
    }

    fn perform_bonemeal(&self, args: BonemealArgs<'_>) {
        let placed = if args.block.works_like(&Block::CRIMSON_NYLIUM) {
            PlacedFeature::CrimsonForestVegetation
        } else {
            PlacedFeature::WarpedForestVegetation
        };
        place_feature(
            args.world,
            ConfiguredFeature::NyliumBonemeal,
            placed,
            args.position.up(),
        );
    }
}
