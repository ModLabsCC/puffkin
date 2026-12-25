//! Infested block rules that silverfish and explosions share with the block.

use crate::{entity::r#type::from_type, world::World};
use puffkin_data::{
    BlockState, BlockStateId,
    entity::{EntityStatus, EntityType},
    item_stack::ItemStack,
    tag,
};
use puffkin_protocol::bedrock::server::actor_event::ActorEventID;
use puffkin_util::{Difficulty, math::position::BlockPos};
use std::sync::Arc;
use uuid::Uuid;

#[must_use]
pub fn infested_state_by_host(state: &BlockState) -> Option<BlockStateId> {
    let block = state.id.to_block();
    let infested = block.id.infested_by_host()?.to_block();
    Some(infested.with_properties_of(block, state.id))
}

#[must_use]
pub fn host_state_by_infested(state: &BlockState) -> Option<BlockStateId> {
    let block = state.id.to_block();
    let host = block.id.host_by_infested()?.to_block();
    Some(host.with_properties_of(block, state.id))
}

pub fn spawn_after_break(world: &Arc<World>, pos: &BlockPos, tool: &ItemStack) {
    let kind = &EntityType::SILVERFISH;
    let info = world.level_info.load();
    if !info.game_rules.block_drops
        || (!kind.allowed_in_peaceful && info.difficulty == Difficulty::Peaceful)
        || tool.has_enchantment_tag(&tag::Enchantment::MINECRAFT_PREVENTS_INFESTED_SPAWNS)
    {
        return;
    }

    let silverfish = from_type(kind, pos.to_f64(), world, Uuid::new_v4());
    if world.spawn_entity(silverfish.clone()) {
        world.broadcast_entity_event(
            silverfish.get_entity(),
            EntityStatus::SilverfishMergeAnim,
            ActorEventID::SilverfishMergeAnimation,
        );
    }
}
