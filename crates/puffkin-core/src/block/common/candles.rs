//! Candle rules that potions share with the block.

use crate::world::World;
use puffkin_data::{
    BlockStateId,
    game_event::GameEvent,
    sound::{Sound, SoundCategory},
};
use puffkin_util::math::position::BlockPos;
use puffkin_world::world::BlockFlags;
use std::sync::Arc;

/// Vanilla `AbstractCandleBlock.extinguish`, given the same candle unlit.
pub fn extinguish(world: &Arc<World>, position: &BlockPos, unlit: BlockStateId) {
    world.set_block_state(position, unlit, BlockFlags::NOTIFY_ALL);
    let center = position.to_centered_f64();
    world.play_sound(Sound::BlockCandleExtinguish, SoundCategory::Blocks, &center);
    world.emit_game_event(GameEvent::BlockChange.name(), center);
}
