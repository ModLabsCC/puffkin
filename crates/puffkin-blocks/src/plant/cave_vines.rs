use puffkin_core::block::common::cave_vines;
use puffkin_data::block_properties::{CaveVinesLikeProperties, CaveVinesPlantLikeProperties};
use puffkin_data::item_stack::ItemStack;
use puffkin_data::{Block, BlockDirection, BlockId, BlockStateId};
use puffkin_util::math::position::BlockPos;
use puffkin_world::tick::TickPriority;
use puffkin_world::world::{BlockAccessor, BlockFlags};

use crate::plant::growth::may_grow;
use puffkin_core::block::registry::BlockActionResult;
use puffkin_core::block::{
    BlockBehaviour, BlockMetadata, BonemealArgs, CanPlaceAtArgs, GetStateForNeighborUpdateArgs,
    NormalUseArgs, OnPlaceArgs, OnScheduledTickArgs, RandomTickArgs, block_item_stack,
};
use puffkin_core::entity::EntityBase;

pub struct CaveVinesBlock;

impl BlockMetadata for CaveVinesBlock {
    fn ids() -> Box<[BlockId]> {
        [BlockId::CAVE_VINES, BlockId::CAVE_VINES_PLANT].into()
    }
}

impl CaveVinesBlock {
    #[must_use]
    pub fn can_survive(world: &dyn BlockAccessor, pos: &BlockPos) -> bool {
        let support_pos = pos.up();
        let (support_block, support_state) = world.get_block_and_state(&support_pos);
        if support_block.works_like(&Block::CAVE_VINES) || support_block == &Block::CAVE_VINES_PLANT
        {
            return true;
        }
        support_state.is_side_solid(BlockDirection::Down)
    }
}

impl BlockBehaviour for CaveVinesBlock {
    fn can_place_at(&self, args: CanPlaceAtArgs<'_>) -> bool {
        Self::can_survive(args.block_accessor, args.position)
    }

    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        if args.block.works_like(&Block::CAVE_VINES) {
            let below_block = args.world.get_block(&args.position.down());
            if below_block.works_like(&Block::CAVE_VINES) || below_block == &Block::CAVE_VINES_PLANT
            {
                return Block::CAVE_VINES_PLANT.default_state.id;
            }
            let mut props = CaveVinesLikeProperties::default(&Block::CAVE_VINES);
            props.age = args.world.random().next_bounded_i32(25) as u8;
            props.to_state_id(&Block::CAVE_VINES)
        } else {
            Block::CAVE_VINES_PLANT.default_state.id
        }
    }

    fn get_clone_item_stack(&self, _block: &Block, _state_id: BlockStateId) -> Option<ItemStack> {
        block_item_stack(&Block::CAVE_VINES)
    }

    fn random_tick(&self, args: RandomTickArgs<'_>) {
        if args.block.works_like(&Block::CAVE_VINES) {
            let state_id = args.world.get_block_state_id(args.position);
            let mut props = CaveVinesLikeProperties::from_state_id(state_id);
            if props.age < 25 && args.world.random().next_f64() < 0.1 {
                let growth_pos = args.position.down();
                if args.world.get_block_state(&growth_pos).is_air() {
                    props.age += 1;
                    props.berries = args.world.random().next_f32() < 0.11;
                    let new_state_id = props.to_state_id(&Block::CAVE_VINES);
                    if let Some(new_state_id) =
                        may_grow(args.world, args.position, &growth_pos, new_state_id)
                    {
                        args.world.set_block_state(
                            &growth_pos,
                            new_state_id,
                            BlockFlags::NOTIFY_ALL,
                        );
                    }
                }
            }
        }
    }

    fn on_scheduled_tick(&self, args: OnScheduledTickArgs<'_>) {
        if !Self::can_survive(args.world.as_ref(), args.position) {
            args.world
                .break_block(args.position, None, BlockFlags::NOTIFY_ALL);
        }
    }

    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        if args.block.works_like(&Block::CAVE_VINES) {
            if args.direction == BlockDirection::Up {
                if Self::can_survive(args.level, args.position) {
                    let below_block = args.level.get_block(&args.position.down());
                    if below_block.works_like(&Block::CAVE_VINES)
                        || below_block == &Block::CAVE_VINES_PLANT
                    {
                        let head_props = CaveVinesLikeProperties::from_state_id(args.state_id);
                        let mut body_props =
                            CaveVinesPlantLikeProperties::default(&Block::CAVE_VINES_PLANT);
                        body_props.berries = head_props.berries;
                        return body_props.to_state_id(&Block::CAVE_VINES_PLANT);
                    }
                } else {
                    args.level.schedule_block_tick(
                        args.block,
                        *args.position,
                        1,
                        TickPriority::Normal,
                    );
                }
            }
            if args.direction == BlockDirection::Down {
                let neighbor_block = args.level.get_block(args.neighbor_position);
                if neighbor_block.works_like(&Block::CAVE_VINES)
                    || neighbor_block == &Block::CAVE_VINES_PLANT
                {
                    let head_props = CaveVinesLikeProperties::from_state_id(args.state_id);
                    let mut body_props =
                        CaveVinesPlantLikeProperties::default(&Block::CAVE_VINES_PLANT);
                    body_props.berries = head_props.berries;
                    return body_props.to_state_id(&Block::CAVE_VINES_PLANT);
                }
            }
        } else {
            if args.direction == BlockDirection::Up && !Self::can_survive(args.level, args.position)
            {
                args.level
                    .schedule_block_tick(args.block, *args.position, 1, TickPriority::Normal);
            }
            if args.direction == BlockDirection::Down {
                let neighbor_block = args.level.get_block(args.neighbor_position);
                if !neighbor_block.works_like(&Block::CAVE_VINES)
                    && neighbor_block != &Block::CAVE_VINES_PLANT
                {
                    let body_props = CaveVinesPlantLikeProperties::from_state_id(args.state_id);
                    let mut head_props = CaveVinesLikeProperties::default(&Block::CAVE_VINES);
                    head_props.age = args.level.next_bounded_i32(25) as u8;
                    head_props.berries = body_props.berries;
                    return head_props.to_state_id(&Block::CAVE_VINES);
                }
            }
        }
        args.state_id
    }

    fn normal_use(&self, args: NormalUseArgs<'_>) -> BlockActionResult {
        if cave_vines::pick_berries(
            args.world,
            args.position,
            Some(args.player.as_ref() as &dyn EntityBase),
        ) {
            BlockActionResult::SuccessServer
        } else {
            BlockActionResult::Pass
        }
    }

    fn is_valid_bonemeal_target(&self, args: BonemealArgs<'_>) -> bool {
        if args.block.works_like(&Block::CAVE_VINES) {
            !CaveVinesLikeProperties::from_state_id(args.state_id).berries
        } else {
            args.block == &Block::CAVE_VINES_PLANT
                && !CaveVinesPlantLikeProperties::from_state_id(args.state_id).berries
        }
    }

    fn perform_bonemeal(&self, args: BonemealArgs<'_>) {
        if args.block.works_like(&Block::CAVE_VINES) {
            let mut props = CaveVinesLikeProperties::from_state_id(args.state_id);
            props.berries = true;
            args.world.set_block_state(
                args.position,
                props.to_state_id(args.block),
                BlockFlags::NOTIFY_ALL,
            );
        } else if args.block == &Block::CAVE_VINES_PLANT {
            let mut props = CaveVinesPlantLikeProperties::from_state_id(args.state_id);
            props.berries = true;
            args.world.set_block_state(
                args.position,
                props.to_state_id(args.block),
                BlockFlags::NOTIFY_ALL,
            );
        }
    }
}
