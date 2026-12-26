//! Potent sulfur rules that the block entity shares with the block.

use crate::world::World;
use puffkin_data::{
    Block,
    block_properties::PotentSulfurState,
    fluid::Fluid,
    sound::{Sound, SoundCategory},
};
use puffkin_util::math::position::BlockPos;
use puffkin_world::world::BlockAccessor;

#[must_use]
pub const fn get_eruption_start_sound(state: PotentSulfurState) -> Option<Sound> {
    match state {
        PotentSulfurState::Continuous => Some(Sound::BlockPotentSulfurGeyserContinuousEruption),
        PotentSulfurState::Erupting => Some(Sound::BlockPotentSulfurGeyserEruption),
        PotentSulfurState::Dry | PotentSulfurState::Wet | PotentSulfurState::Dormant => None,
    }
}

pub fn notify_eruption_started(world: &World, pos: &BlockPos, state: PotentSulfurState) {
    if matches!(
        state,
        PotentSulfurState::Erupting | PotentSulfurState::Continuous
    ) {
        world.add_synced_block_event(*pos, &Block::POTENT_SULFUR, 0, 0);
        if let Some(sound) = get_eruption_start_sound(state) {
            world.play_sound(sound, SoundCategory::Blocks, &pos.to_f64());
        }
    }
}

#[must_use]
pub fn is_water_source_block(world: &dyn BlockAccessor, pos: &BlockPos) -> bool {
    let (fluid, fluid_state) = Fluid::fluid_state_of(world.get_block_state_id(pos));
    fluid.matches_type(&Fluid::WATER) && fluid_state.is_source
}
