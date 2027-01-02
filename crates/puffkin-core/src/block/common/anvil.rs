//! Anvil rules that falling blocks and players share with the block.

use std::sync::Arc;

use puffkin_data::block_properties::WallTorchLikeProperties;
use puffkin_data::{Block, BlockStateId};
use puffkin_util::math::position::BlockPos;

use crate::entity::player::Player;
use crate::plugin::api::events::block::anvil_damage::{AnvilDamageCause, AnvilDamageEvent};
use crate::world::World;

/// Returns what an anvil is once it got damaged, which is air if it breaks. Plugins can choose
/// something else, or let it stay as it is.
#[must_use]
pub fn damage(
    world: &Arc<World>,
    pos: BlockPos,
    state_id: BlockStateId,
    player: Option<Arc<Player>>,
    cause: AnvilDamageCause,
) -> BlockStateId {
    let damaged = next_stage(state_id).unwrap_or(BlockStateId::AIR);
    let event = world.plugin_event(|| {
        AnvilDamageEvent::new(world.clone(), pos, state_id, damaged, player, cause)
    });
    match event {
        None => damaged,
        Some(event) if event.cancelled => state_id,
        Some(event) => event.new_state_id,
    }
}

/// Vanilla `AnvilBlock.damage`.
fn next_stage(state_id: BlockStateId) -> Option<BlockStateId> {
    let block = Block::from_state_id(state_id);
    let next_block = if block.works_like(&Block::ANVIL) {
        &Block::CHIPPED_ANVIL
    } else if block.works_like(&Block::CHIPPED_ANVIL) {
        &Block::DAMAGED_ANVIL
    } else {
        return None;
    };
    let props = WallTorchLikeProperties::from_state_id(state_id);
    Some(props.to_state_id(next_block))
}
