use puffkin_data::block_properties::{SlabType, WhiteWoolSlabLikeProperties};
use puffkin_data::fluid::{FlowingFluidProperties, Fluid};
use puffkin_data::tag::Taggable;
use puffkin_data::{Block, BlockDirection, BlockState, tag};
use puffkin_util::math::position::BlockPos;

use crate::world::World;

/// `LavaFluid.MIN_LEVEL_CUTOFF`
const MIN_LEVEL_CUTOFF: f32 = 0.444_444_45;

/// Blocks implementing vanilla's `LiquidBlockContainer`: every waterloggable block, plus kelp and
/// seagrass.
#[must_use]
pub fn is_liquid_block_container(block: &Block) -> bool {
    block.is_waterloggable()
        || block.works_like(&Block::KELP)
        || block == &Block::KELP_PLANT
        || block.works_like(&Block::SEAGRASS)
        || block == &Block::TALL_SEAGRASS
}

/// Vanilla `FlowingFluid.canHoldAnyFluid`.
#[must_use]
pub fn can_hold_any_fluid(block: &Block) -> bool {
    is_liquid_block_container(block) || block.has_tag(&tag::Block::MINECRAFT_WASHED_AWAY_BY_FLUIDS)
}

/// Vanilla `FlowingFluid.canHoldSpecificFluid`: a `LiquidBlockContainer` only takes source water.
#[must_use]
pub fn can_hold_specific_fluid(
    state: &BlockState,
    fluid: &Fluid,
    props: FlowingFluidProperties,
) -> bool {
    let block = state.id.to_block();
    if !is_liquid_block_container(block) {
        return true;
    }
    fluid.matches_type(&Fluid::WATER)
        && props.is_source()
        && block.is_waterloggable()
        // Only a creative player's bucket fills a barrier.
        && !block.works_like(&Block::BARRIER)
        && !(block.has_tag(&tag::Block::MINECRAFT_SLABS)
            && WhiteWoolSlabLikeProperties::from_state_id(state.id).r#type == SlabType::Double)
}

/// Vanilla `FlowingFluid.canPassThroughWall`: the touching faces of both blocks leave a gap.
#[must_use]
pub fn can_pass_through_wall(
    direction: BlockDirection,
    source_pos: &BlockPos,
    source_state: &BlockState,
    target_pos: &BlockPos,
    target_state: &BlockState,
) -> bool {
    if source_state.is_full_cube() || target_state.is_full_cube() {
        return false;
    }
    if source_state.collision_shapes.is_empty() && target_state.collision_shapes.is_empty() {
        return true;
    }
    !BlockState::merged_face_occludes(
        source_state.get_block_collision_shapes_at(source_pos),
        target_state.get_block_collision_shapes_at(target_pos),
        direction,
    )
}

/// Vanilla `Fluid.canBeReplacedWith` of the fluid in `state`, for `other` spreading in `direction`.
#[must_use]
pub fn can_be_replaced_with(
    world: &World,
    pos: &BlockPos,
    state: &BlockState,
    other: &Fluid,
    direction: BlockDirection,
) -> bool {
    let (fluid, fluid_state) = Fluid::fluid_state_of(state.id);
    let other_is_water = other.has_tag(&tag::Fluid::MINECRAFT_WATER);
    if fluid.matches_type(&Fluid::WATER) {
        direction == BlockDirection::Down && !other_is_water
    } else if fluid.matches_type(&Fluid::LAVA) {
        other_is_water
            && (fluid_state.height >= MIN_LEVEL_CUTOFF
                || Fluid::of_block_state(world.get_block_state_id(&pos.up())).matches_type(fluid))
    } else {
        true
    }
}
