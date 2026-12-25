use puffkin_core::block::common::lever;
use puffkin_core::block::common::lever::LeverLikePropertiesExt;

use crate::abstract_wall_mounting::WallMountedBlock;
use puffkin_core::block::{
    CanPlaceAtArgs, EmitsRedstonePowerArgs, ExplodeArgs, GetRedstonePowerArgs,
    GetStateForNeighborUpdateArgs, OnPlaceArgs, OnStateReplacedArgs,
};
use puffkin_data::{Block, BlockDirection, BlockStateId, block_properties::LeverLikeProperties};
use puffkin_macros::puffkin_block;

use puffkin_core::block::{BlockBehaviour, NormalUseArgs, registry::BlockActionResult};

#[puffkin_block("minecraft:lever")]
pub struct LeverBlock;

impl BlockBehaviour for LeverBlock {
    fn normal_use(&self, args: NormalUseArgs<'_>) -> BlockActionResult {
        lever::pull(args.world, args.position);
        BlockActionResult::Success
    }

    fn explode(&self, args: ExplodeArgs<'_>) {
        if args.explosion.can_trigger_blocks(args.world) {
            lever::pull(args.world, args.position);
        }
    }

    fn emits_redstone_power(&self, _args: EmitsRedstonePowerArgs<'_>) -> bool {
        true
    }

    fn get_weak_redstone_power(&self, args: GetRedstonePowerArgs<'_>) -> u8 {
        let props = LeverLikeProperties::from_state_id(args.state.id);
        if props.powered { 15 } else { 0 }
    }

    fn get_strong_redstone_power(&self, args: GetRedstonePowerArgs<'_>) -> u8 {
        let props = LeverLikeProperties::from_state_id(args.state.id);
        if props.powered && props.get_direction() == args.direction {
            15
        } else {
            0
        }
    }

    fn on_state_replaced(&self, args: OnStateReplacedArgs<'_>) {
        if !args.moved {
            let lever_props = LeverLikeProperties::from_state_id(args.old_state_id);

            if lever_props.powered {
                lever::update_neighbors(args.world, args.position, lever_props);
            }
        }
    }

    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        let mut props = LeverLikeProperties::default(args.block);
        (props.face, props.facing) = WallMountedBlock::get_placement_face_for_args(self, &args);

        props.to_state_id(args.block)
    }

    fn can_place_at(&self, args: CanPlaceAtArgs<'_>) -> bool {
        WallMountedBlock::can_place_at_args(self, &args)
    }

    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        WallMountedBlock::get_state_for_neighbor_update(self, args)
    }
}

impl WallMountedBlock for LeverBlock {
    fn get_direction(&self, state_id: BlockStateId, _block: &Block) -> BlockDirection {
        LeverLikeProperties::from_state_id(state_id).get_direction()
    }
}
