use std::sync::Arc;

use puffkin_data::BlockState;
use puffkin_data::enchantment::EffectBlockPredicate;
use puffkin_data::game_event::GameEvent;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_world::world::BlockFlags;

use super::EnchantmentEntityEffectExt;
use super::replace_disk::EffectBlockPredicateExt;
use crate::entity::Entity;
use crate::entity::player::Player;
use crate::world::World;
use crate::world::game_event::GameEventContext;

/// Vanilla `ReplaceBlock`: puts a block at an offset position.
#[derive(Clone, Debug, PartialEq)]
pub struct ReplaceBlock {
    pub offset: Vector3<i32>,
    pub predicate: Option<EffectBlockPredicate>,
    pub block_state: &'static BlockState,
    pub trigger_game_event: Option<GameEvent>,
}

impl EnchantmentEntityEffectExt for ReplaceBlock {
    fn apply(
        &self,
        world: &Arc<World>,
        _enchantment_level: i32,
        _owner: Option<&Arc<Player>>,
        entity: Option<&Entity>,
        position: Vector3<f64>,
    ) {
        let pos = BlockPos::containing_vec(position).offset(self.offset);
        if self.predicate.as_ref().is_none_or(|p| p.test(world, &pos)) {
            set_block(
                world,
                &pos,
                self.block_state,
                self.trigger_game_event,
                entity,
            );
        }
    }
}

/// Sets the block and, if that changed it, sends out `event` on behalf of `entity`.
pub(super) fn set_block(
    world: &Arc<World>,
    pos: &BlockPos,
    state: &'static BlockState,
    event: Option<GameEvent>,
    entity: Option<&Entity>,
) {
    if world.set_block_state(pos, state.id, BlockFlags::NOTIFY_ALL) == state.id {
        return;
    }
    world.flush_block_updates();
    if let Some(event) = event {
        let source = entity.and_then(|entity| world.get_entity_by_id(entity.entity_id));
        world.emit_game_event_with_context(
            event.name(),
            pos.to_centered_f64(),
            &GameEventContext::new(source.as_deref(), None),
        );
    }
}
