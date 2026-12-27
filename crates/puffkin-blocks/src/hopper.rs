use std::sync::Arc;
use std::sync::Mutex;

use puffkin_core::block::common::chests::unpack_loot_table_for_menu;
use puffkin_core::block::common::redstone::block_receives_redstone_power;
use puffkin_core::block::entities::hopper::HopperBlockEntity;
use puffkin_core::block::{BlockBehaviour, NormalUseArgs, registry::BlockActionResult};
use puffkin_core::block::{
    GetComparatorOutputArgs, GetScreenHandlerFactoryArgs, OnEntityCollisionArgs,
    OnNeighborUpdateArgs, OnPlaceArgs, PathComputationType, PlacedArgs,
};
use puffkin_core::world::World;

use puffkin_data::block_properties::FacingHopper;
use puffkin_data::{Block, BlockDirection, BlockState, BlockStateId, translation};
use puffkin_inventory::Inventory;
use puffkin_inventory::generic_container_screen_handler::create_hopper;
use puffkin_inventory::player::player_inventory::PlayerInventory;
use puffkin_inventory::screen_handler::{
    InventoryPlayer, ScreenHandlerFactory, SharedScreenHandler,
};
use puffkin_macros::puffkin_block;
use puffkin_util::math::position::BlockPos;
use puffkin_util::text::TextComponent;
use puffkin_world::world::BlockFlags;

struct HopperBlockScreenFactory {
    inventory: Arc<dyn Inventory>,
    loot_pending: bool,
}

impl ScreenHandlerFactory for HopperBlockScreenFactory {
    fn create_screen_handler(
        &self,
        sync_id: u8,
        player_inventory: &Arc<PlayerInventory>,
        player: &dyn InventoryPlayer,
    ) -> Option<SharedScreenHandler> {
        if self.loot_pending && player.is_spectator() {
            return None;
        }
        let concrete_handler =
            create_hopper(sync_id, player_inventory, self.inventory.clone(), player);
        let concrete_arc = Arc::new(Mutex::new(concrete_handler));

        Some(concrete_arc as SharedScreenHandler)
    }

    fn get_display_name(&self) -> TextComponent {
        puffkin_macros::translate_cross!(
            translation::java::CONTAINER_HOPPER,
            translation::bedrock::CONTAINER_HOPPER
        )
    }
}

#[puffkin_block("minecraft:hopper")]
pub struct HopperBlock;

type HopperLikeProperties = puffkin_data::block_properties::HopperLikeProperties;

// TODO vanilla `HopperBlock.entityInside`: an item entity touching `SUCK_AABB` is pulled in right away
// (through `tryMoveItems`, so the cooldown still applies), not only on the hopper's own transfer tick.
impl BlockBehaviour for HopperBlock {
    fn normal_use(&self, args: NormalUseArgs<'_>) -> BlockActionResult {
        if let Some(factory) = self.get_screen_handler_factory(GetScreenHandlerFactoryArgs {
            server: args.server,
            world: args.world,
            block: args.block,
            position: args.position,
            player: args.player,
        }) {
            args.player.increment_stat(
                puffkin_data::statistic::StatisticCategory::Custom,
                puffkin_data::statistic::CustomStatistic::InspectHopper as i32,
                1,
            );
            args.player
                .open_handled_screen(factory.as_ref(), Some(*args.position));
        }

        BlockActionResult::Success
    }

    fn get_screen_handler_factory(
        &self,
        args: GetScreenHandlerFactoryArgs<'_>,
    ) -> Option<Box<dyn ScreenHandlerFactory>> {
        let block_entity = args.world.get_block_entity(args.position)?;
        let loot_pending =
            unpack_loot_table_for_menu(args.world, block_entity.as_ref(), args.player);
        let inventory = block_entity.get_inventory()?;
        Some(Box::new(HopperBlockScreenFactory {
            inventory,
            loot_pending,
        }))
    }

    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        let mut props = HopperLikeProperties::default(args.block);
        props.facing = match args.direction {
            BlockDirection::North => FacingHopper::North,
            BlockDirection::East => FacingHopper::East,
            BlockDirection::South => FacingHopper::South,
            BlockDirection::West => FacingHopper::West,
            BlockDirection::Up | BlockDirection::Down => FacingHopper::Down,
        };
        props.enabled = true;
        props.to_state_id(args.block)
    }

    fn placed(&self, args: PlacedArgs<'_>) {
        if Block::from_state_id(args.old_state_id) != Block::from_state_id(args.state_id) {
            check_powered_state(args.world, args.position, args.state_id, args.block);
        }
    }

    fn on_neighbor_update(&self, args: OnNeighborUpdateArgs<'_>) {
        // Same guard as `RedstoneGateBlock::on_neighbor_update` (abstract_redstone_gate.rs):
        // the block at this position may have already changed since dispatch.
        if args.world.get_block(args.position) != args.block {
            return;
        }
        check_powered_state(
            args.world,
            args.position,
            args.world.get_block_state_id(args.position),
            args.block,
        );
    }

    fn on_entity_collision(&self, args: OnEntityCollisionArgs<'_>) {
        if let Some(entity) = args.world.get_block_entity(args.position)
            && let Some(hopper) = entity.as_any().downcast_ref::<HopperBlockEntity>()
        {
            hopper.entity_inside(args.block, args.state, args.world, args.entity);
        }
    }

    fn get_comparator_output(&self, args: GetComparatorOutputArgs<'_>) -> Option<u8> {
        puffkin_core::block::container_comparator_output(&args)
    }

    fn is_pathfindable(&self, _state: &BlockState, _computation_type: PathComputationType) -> bool {
        false
    }
}

fn check_powered_state(world: &Arc<World>, pos: &BlockPos, state_id: BlockStateId, block: &Block) {
    let powered = block_receives_redstone_power(world, pos);
    let mut state = HopperLikeProperties::from_state_id(state_id);
    let was_powered = !state.enabled;
    if powered != was_powered {
        let Some(powered) =
            crate::redstone::fire_block_redstone_event(world, *pos, state_id, was_powered, powered)
        else {
            return;
        };
        let signal = !powered;
        if signal != state.enabled {
            state.enabled = signal;
            world.set_block_state_if(
                pos,
                state.to_state_id(block),
                BlockFlags::NOTIFY_LISTENERS,
                |current| current == state_id,
            );
        }
    }
}
