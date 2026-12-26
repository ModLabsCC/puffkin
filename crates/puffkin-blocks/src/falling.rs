use puffkin_core::block::common::falling;
use puffkin_core::{
    block::{
        BlockBehaviour, BlockMetadata, GetStateForNeighborUpdateArgs, OnPlaceArgs,
        OnScheduledTickArgs, PlacedArgs,
    },
    entity::falling::FallingEntity,
};
use puffkin_data::{BlockId, BlockStateId};
use puffkin_world::tick::TickPriority;
use puffkin_world::world::BlockAccessor;

pub struct FallingBlock;

impl FallingBlock {
    // FallingBlock.getDelayAfterPlace
    const DELAY_AFTER_PLACE: u8 = 2;

    /// `FallingBlock.onPlace`, for subclasses that override `getDelayAfterPlace` in vanilla (`DragonEggBlock`).
    pub fn placed_with_delay(args: &PlacedArgs<'_>, delay: u8) {
        args.world
            .schedule_block_tick(args.block, *args.position, delay, TickPriority::Normal);
    }

    /// `FallingBlock.updateShape`, for subclasses that override `getDelayAfterPlace`.
    #[must_use]
    pub fn get_state_for_neighbor_update_with_delay(
        args: &GetStateForNeighborUpdateArgs<'_>,
        delay: u8,
    ) -> BlockStateId {
        args.level.schedule_block_tick(
            args.block,
            *args.position,
            delay.into(),
            TickPriority::Normal,
        );
        args.state_id
    }
}

impl BlockMetadata for FallingBlock {
    fn ids() -> Box<[BlockId]> {
        [
            BlockId::GRAVEL,
            BlockId::SAND,
            BlockId::RED_SAND,
            BlockId::WHITE_CONCRETE_POWDER,
            BlockId::ORANGE_CONCRETE_POWDER,
            BlockId::MAGENTA_CONCRETE_POWDER,
            BlockId::LIGHT_BLUE_CONCRETE_POWDER,
            BlockId::YELLOW_CONCRETE_POWDER,
            BlockId::LIME_CONCRETE_POWDER,
            BlockId::PINK_CONCRETE_POWDER,
            BlockId::GRAY_CONCRETE_POWDER,
            BlockId::LIGHT_GRAY_CONCRETE_POWDER,
            BlockId::CYAN_CONCRETE_POWDER,
            BlockId::PURPLE_CONCRETE_POWDER,
            BlockId::BLUE_CONCRETE_POWDER,
            BlockId::BROWN_CONCRETE_POWDER,
            BlockId::GREEN_CONCRETE_POWDER,
            BlockId::RED_CONCRETE_POWDER,
            BlockId::BLACK_CONCRETE_POWDER,
        ]
        .into()
    }
}

impl BlockBehaviour for FallingBlock {
    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        // Vanilla getPlacementState uses shouldSolidify (own position OR neighbors),
        // so powder placed directly into water hardens even without a water neighbor.
        if let Some(concrete) = falling::concrete_of(args.block)
            && falling::should_solidify(
                args.world,
                args.position,
                args.world.get_block_state(args.position),
            )
        {
            return concrete.default_state.id;
        }
        args.block.default_state.id
    }

    fn placed(&self, args: PlacedArgs<'_>) {
        Self::placed_with_delay(&args, Self::DELAY_AFTER_PLACE);
    }

    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        if let Some(concrete) = falling::concrete_of(args.block)
            && falling::touches_liquid(args.level, args.position)
        {
            return concrete.default_state.id;
        }

        Self::get_state_for_neighbor_update_with_delay(&args, Self::DELAY_AFTER_PLACE)
    }

    fn on_scheduled_tick(&self, args: OnScheduledTickArgs<'_>) {
        let (block, state) = args.world.get_block_and_state(&args.position.down());
        if !falling::can_fall_through(state, block) || args.position.0.y < args.world.min_y {
            return;
        }
        let state = args.world.get_block_state(args.position);
        FallingEntity::replace_spawn(args.world, *args.position, state.id);
    }
}
