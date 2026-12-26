use puffkin_core::block::common::bubble_column;
use std::sync::Arc;

use puffkin_data::block_properties::BubbleColumnLikeProperties;
use puffkin_data::fluid::Fluid;
use puffkin_data::tag::{self, Taggable};
use puffkin_data::{Block, BlockDirection, BlockId, BlockStateId};
use puffkin_util::math::position::BlockPos;
use puffkin_world::tick::TickPriority;
use puffkin_world::world::{BlockFlags, ShapeUpdateLevel};

use puffkin_core::block::{
    BlockBehaviour, BlockMetadata, GetStateForNeighborUpdateArgs, OnEntityCollisionArgs,
    OnNeighborUpdateArgs, OnScheduledTickArgs, PlacedArgs,
};
use puffkin_core::world::World;

const CREATE_DELAY_TICKS: u8 = 20;
const UPDATE_DELAY_TICKS: u8 = 5;

pub struct BubbleColumnBlock;

impl BlockMetadata for BubbleColumnBlock {
    fn ids() -> Box<[BlockId]> {
        [BlockId::BUBBLE_COLUMN, BlockId::WATER].into()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ReconcileAction {
    SetBubble(bubble_column::BubbleColumnKind),
    RestoreWater,
    Stop,
}

fn source_water_state() -> BlockStateId {
    Fluid::WATER
        .states
        .iter()
        .find(|state| state.is_still && state.is_source)
        .map_or(BlockStateId::new_or_air(0), |state| state.block_state_id)
}

fn bubble_column_state(kind: bubble_column::BubbleColumnKind) -> BlockStateId {
    BubbleColumnLikeProperties {
        r#drag: matches!(kind, bubble_column::BubbleColumnKind::Downward),
    }
    .to_state_id(&Block::BUBBLE_COLUMN)
}

fn kind_from_support(block: &Block) -> Option<bubble_column::BubbleColumnKind> {
    if block.has_tag(&tag::Block::MINECRAFT_ENABLES_BUBBLE_COLUMN_PUSH_UP) {
        Some(bubble_column::BubbleColumnKind::Upward)
    } else if block.has_tag(&tag::Block::MINECRAFT_ENABLES_BUBBLE_COLUMN_DRAG_DOWN) {
        Some(bubble_column::BubbleColumnKind::Downward)
    } else {
        None
    }
}

fn kind_from_below(block: &Block, state: BlockStateId) -> Option<bubble_column::BubbleColumnKind> {
    if block == &Block::BUBBLE_COLUMN {
        Some(bubble_column::kind_from_state(state))
    } else {
        kind_from_support(block)
    }
}

fn is_source_water_state(state: BlockStateId) -> bool {
    let Some(fluid) = Fluid::from_state_id(state) else {
        return false;
    };

    fluid.has_tag(&tag::Fluid::MINECRAFT_BUBBLE_COLUMN_CAN_OCCUPY)
        && fluid.is_source(state)
        && fluid.states.iter().any(|fluid_state| {
            fluid_state.block_state_id == state && fluid_state.is_still && fluid_state.is_source
        })
}

fn reconcile_action(
    current_block: &Block,
    current_state: BlockStateId,
    below_block: &Block,
    below_state: BlockStateId,
) -> ReconcileAction {
    let current_is_bubble = current_block == &Block::BUBBLE_COLUMN;
    let current_is_source_water = is_source_water_state(current_state);

    if let Some(kind) = kind_from_below(below_block, below_state)
        && (current_is_bubble || current_is_source_water)
    {
        return ReconcileAction::SetBubble(kind);
    }

    if current_is_bubble {
        ReconcileAction::RestoreWater
    } else {
        ReconcileAction::Stop
    }
}

fn try_schedule_bubble_column(world: &dyn ShapeUpdateLevel, position: BlockPos, below: &Block) {
    if kind_from_support(below).is_some() {
        world.schedule_block_tick(
            &Block::WATER,
            position,
            CREATE_DELAY_TICKS.into(),
            TickPriority::Normal,
        );
    }
}

fn update_column(world: &Arc<World>, position: BlockPos, target_state: BlockStateId) {
    if world.get_block_state_id(&position) != target_state {
        world.set_block_state(&position, target_state, BlockFlags::NOTIFY_LISTENERS);
    }
    // Vanilla still walks upward when `position` already matches; an upper matching block stops.
    let mut pos = position.up();
    loop {
        let state = world.get_block_state_id(&pos);
        let block = Block::from_state_id(state);
        if (block != &Block::BUBBLE_COLUMN && !is_source_water_state(state))
            || state == target_state
        {
            return;
        }
        world.set_block_state(&pos, target_state, BlockFlags::NOTIFY_LISTENERS);
        pos = pos.up();
    }
}

impl BlockBehaviour for BubbleColumnBlock {
    fn on_entity_collision(&self, args: OnEntityCollisionArgs<'_>) {
        if args.block != &Block::BUBBLE_COLUMN {
            return;
        }

        if args.is_precise {
            bubble_column::entity_inside(args.world, args.position, args.state.id, args.entity);
        }

        if let Some(player) = args.entity.get_player() {
            player.breath_manager.reset(player);
        }
    }

    fn placed(&self, args: PlacedArgs<'_>) {
        if args.block == &Block::WATER && is_source_water_state(args.state_id) {
            let below = args.world.get_block(&args.position.down());
            try_schedule_bubble_column(args.world.as_ref(), *args.position, below);
        }
    }

    fn on_neighbor_update(&self, args: OnNeighborUpdateArgs<'_>) {
        if args.block == &Block::WATER
            && is_source_water_state(args.world.get_block_state_id(args.position))
        {
            let below = args.world.get_block(&args.position.down());
            try_schedule_bubble_column(args.world.as_ref(), *args.position, below);
        }
    }

    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        if args.block == &Block::WATER
            && args.direction == BlockDirection::Down
            && is_source_water_state(args.state_id)
        {
            let below = Block::from_state_id(args.neighbor_state_id);
            try_schedule_bubble_column(args.level, *args.position, below);
        } else if args.block == &Block::BUBBLE_COLUMN {
            let below = args.level.get_block_state_id(&args.position.down());
            if args.direction == BlockDirection::Down
                || (args.direction == BlockDirection::Up
                    && is_source_water_state(args.neighbor_state_id))
                || kind_from_below(Block::from_state_id(below), below).is_none()
            {
                args.level.schedule_block_tick(
                    args.block,
                    *args.position,
                    UPDATE_DELAY_TICKS.into(),
                    TickPriority::Normal,
                );
            }
        }
        args.state_id
    }

    fn on_scheduled_tick(&self, args: OnScheduledTickArgs<'_>) {
        let state = args.world.get_block_state_id(args.position);
        let block = Block::from_state_id(state);
        if block != &Block::BUBBLE_COLUMN && block != &Block::WATER {
            return;
        }

        let below_pos = args.position.down();
        let below_state = args.world.get_block_state_id(&below_pos);
        let below_block = Block::from_state_id(below_state);

        match reconcile_action(block, state, below_block, below_state) {
            ReconcileAction::SetBubble(kind) => {
                update_column(args.world, *args.position, bubble_column_state(kind));
            }
            ReconcileAction::RestoreWater => {
                update_column(args.world, *args.position, source_water_state());
            }
            ReconcileAction::Stop => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use puffkin_data::BlockStateId;
    use puffkin_data::fluid::{Falling, FlowingFluidProperties, Level};

    use super::*;

    fn flowing_water_state() -> BlockStateId {
        FlowingFluidProperties {
            r#falling: Falling::False,
            r#level: Level::L1,
        }
        .to_state_id(&Fluid::WATER)
    }

    #[test]
    fn support_tags_map_to_expected_kinds() {
        assert_eq!(
            kind_from_support(&Block::SOUL_SAND),
            Some(bubble_column::BubbleColumnKind::Upward)
        );
        assert_eq!(
            kind_from_support(&Block::MAGMA_BLOCK),
            Some(bubble_column::BubbleColumnKind::Downward)
        );
        assert_eq!(kind_from_support(&Block::STONE), None);
    }

    #[test]
    fn reconciliation_creates_from_upward_support() {
        assert_eq!(
            reconcile_action(
                &Block::WATER,
                source_water_state(),
                &Block::SOUL_SAND,
                Block::SOUL_SAND.default_state.id,
            ),
            ReconcileAction::SetBubble(bubble_column::BubbleColumnKind::Upward)
        );
    }

    #[test]
    fn reconciliation_creates_from_downward_support() {
        assert_eq!(
            reconcile_action(
                &Block::WATER,
                source_water_state(),
                &Block::MAGMA_BLOCK,
                Block::MAGMA_BLOCK.default_state.id,
            ),
            ReconcileAction::SetBubble(bubble_column::BubbleColumnKind::Downward)
        );
    }

    #[test]
    fn reconciliation_inherits_direction_from_lower_column() {
        let upward_state = bubble_column_state(bubble_column::BubbleColumnKind::Upward);
        let downward_state = bubble_column_state(bubble_column::BubbleColumnKind::Downward);

        assert_eq!(
            reconcile_action(
                &Block::WATER,
                source_water_state(),
                &Block::BUBBLE_COLUMN,
                upward_state
            ),
            ReconcileAction::SetBubble(bubble_column::BubbleColumnKind::Upward)
        );
        assert_eq!(
            reconcile_action(
                &Block::WATER,
                source_water_state(),
                &Block::BUBBLE_COLUMN,
                downward_state,
            ),
            ReconcileAction::SetBubble(bubble_column::BubbleColumnKind::Downward)
        );
    }

    #[test]
    fn reconciliation_rejects_flowing_water_and_air() {
        assert_eq!(
            reconcile_action(
                &Block::WATER,
                flowing_water_state(),
                &Block::SOUL_SAND,
                Block::SOUL_SAND.default_state.id,
            ),
            ReconcileAction::Stop
        );
        assert_eq!(
            reconcile_action(
                &Block::AIR,
                BlockStateId::AIR,
                &Block::SOUL_SAND,
                Block::SOUL_SAND.default_state.id,
            ),
            ReconcileAction::Stop
        );
    }

    #[test]
    fn reconciliation_restores_invalidated_column() {
        assert_eq!(
            reconcile_action(
                &Block::BUBBLE_COLUMN,
                bubble_column_state(bubble_column::BubbleColumnKind::Upward),
                &Block::STONE,
                Block::STONE.default_state.id,
            ),
            ReconcileAction::RestoreWater
        );
    }
}
