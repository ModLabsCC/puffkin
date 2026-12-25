use puffkin_core::block::common::fire;
use puffkin_data::Block;
use puffkin_data::BlockStateId;
use puffkin_macros::puffkin_block;

use puffkin_core::block::{
    BlockBehaviour, CanPlaceAtArgs, GetStateForNeighborUpdateArgs, PlacedArgs,
};

use super::FireBlockBase;
use puffkin_core::block::OnEntityCollisionArgs;

#[puffkin_block("minecraft:soul_fire")]
pub struct SoulFireBlock;

impl BlockBehaviour for SoulFireBlock {
    fn placed(&self, args: PlacedArgs<'_>) {
        FireBlockBase::on_place(&args);
    }

    fn on_entity_collision(&self, args: OnEntityCollisionArgs<'_>) {
        FireBlockBase::apply_fire_collision(args, 2.0);
    }

    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        if !fire::can_soul_fire_survive(args.world, args.position) {
            return Block::AIR.default_state.id;
        }

        args.state_id
    }

    fn can_place_at(&self, args: CanPlaceAtArgs<'_>) -> bool {
        fire::can_soul_fire_survive(args.block_accessor, args.position)
    }
}
