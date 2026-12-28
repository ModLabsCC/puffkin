use std::sync::Arc;

use puffkin_data::BlockState;
use puffkin_data::game_event::GameEvent;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;

use super::EnchantmentEntityEffectExt;
use super::replace_block::set_block;
use crate::entity::Entity;
use crate::entity::player::Player;
use crate::world::World;

/// Vanilla `SetBlockProperties`: changes the block at an offset position, as far as it has the
/// properties.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetBlockProperties {
    pub properties: &'static [(&'static str, &'static str)],
    pub offset: Vector3<i32>,
    pub trigger_game_event: Option<GameEvent>,
}

impl EnchantmentEntityEffectExt for SetBlockProperties {
    fn apply(
        &self,
        world: &Arc<World>,
        _enchantment_level: i32,
        _owner: Option<&Arc<Player>>,
        entity: Option<&Entity>,
        position: Vector3<f64>,
    ) {
        let pos = BlockPos::containing_vec(position).offset(self.offset);
        let (block, state) = world.get_block_and_state_id(&pos);
        let properties: Vec<_> = self
            .properties
            .iter()
            .filter_map(|(name, value)| block.parse_property(name, value).ok())
            .collect();
        let state = BlockState::from_id(block.apply_properties(state, &properties));
        set_block(world, &pos, state, self.trigger_game_event, entity);
    }
}
