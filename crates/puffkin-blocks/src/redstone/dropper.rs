use std::sync::Arc;
use std::sync::Mutex;

use puffkin_core::block::common::chests::unpack_loot_table_for_menu;
use puffkin_core::block::common::redstone::block_receives_redstone_power;
use puffkin_core::block::registry::BlockActionResult;
use puffkin_core::block::{
    BlockBehaviour, GetComparatorOutputArgs, GetScreenHandlerFactoryArgs, NormalUseArgs,
    OnNeighborUpdateArgs, OnPlaceArgs, OnScheduledTickArgs,
};
use puffkin_core::entity::item::ItemEntity;
use puffkin_core::entity::{Entity, EntityBase};

use puffkin_core::block::entities::dropper::DropperBlockEntity;
use puffkin_core::block::entities::hopper::HopperBlockEntity;
use puffkin_data::BlockStateId;
use puffkin_data::block_properties::Facing;
use puffkin_data::entity::EntityType;
use puffkin_data::world::WorldEvent;
use puffkin_data::{FacingExt, translation};
use puffkin_inventory::Inventory;
use puffkin_inventory::generic_container_screen_handler::create_generic_3x3;
use puffkin_inventory::player::player_inventory::PlayerInventory;
use puffkin_inventory::screen_handler::{
    InventoryPlayer, ScreenHandlerFactory, SharedScreenHandler,
};
use puffkin_macros::puffkin_block;
use puffkin_util::math::vector3::Vector3;
use puffkin_util::text::TextComponent;
use puffkin_world::tick::{TickPriority, TickSpeed};
use puffkin_world::world::BlockFlags;

struct DropperScreenFactory {
    inventory: Arc<dyn Inventory>,
    loot_pending: bool,
}

impl ScreenHandlerFactory for DropperScreenFactory {
    fn create_screen_handler(
        &self,
        sync_id: u8,
        player_inventory: &Arc<PlayerInventory>,
        player: &dyn InventoryPlayer,
    ) -> Option<SharedScreenHandler> {
        if self.loot_pending && player.is_spectator() {
            return None;
        }
        let handler = create_generic_3x3(sync_id, player_inventory, self.inventory.clone(), player);
        let screen_handler_arc = Arc::new(Mutex::new(handler));

        Some(screen_handler_arc as SharedScreenHandler)
    }

    fn get_display_name(&self) -> TextComponent {
        puffkin_macros::translate_cross!(
            translation::java::CONTAINER_DROPPER,
            translation::bedrock::CONTAINER_DROPPER
        )
    }
}

#[puffkin_block("minecraft:dropper")]
pub struct DropperBlock;

type DispenserLikeProperties = puffkin_data::block_properties::DispenserLikeProperties;

const fn to_normal(facing: Facing) -> Vector3<f64> {
    match facing {
        Facing::North => Vector3::new(0., 0., -1.),
        Facing::East => Vector3::new(1., 0., 0.),
        Facing::South => Vector3::new(0., 0., 1.),
        Facing::West => Vector3::new(-1., 0., 0.),
        Facing::Up => Vector3::new(0., 1., 0.),
        Facing::Down => Vector3::new(0., -1., 0.),
    }
}

const fn to_data3d(facing: Facing) -> i32 {
    match facing {
        Facing::North => 2,
        Facing::East => 5,
        Facing::South => 3,
        Facing::West => 4,
        Facing::Up => 1,
        Facing::Down => 0,
    }
}

impl BlockBehaviour for DropperBlock {
    fn tick_speed(&self) -> TickSpeed {
        TickSpeed::Machine
    }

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
                puffkin_data::statistic::CustomStatistic::InspectDropper as i32,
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
        Some(Box::new(DropperScreenFactory {
            inventory,
            loot_pending,
        }))
    }

    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        let mut props = DispenserLikeProperties::default(args.block);
        props.facing = args.player.get_entity().get_facing().opposite();
        props.to_state_id(args.block)
    }

    fn on_neighbor_update(&self, args: OnNeighborUpdateArgs<'_>) {
        let powered = block_receives_redstone_power(args.world, args.position)
            || block_receives_redstone_power(args.world, &args.position.up());

        let state_id = args.world.get_block_state(args.position).id;
        let mut props = DispenserLikeProperties::from_state_id(state_id);

        if powered == props.triggered {
            return;
        }
        let Some(powered) = crate::redstone::fire_block_redstone_event(
            args.world,
            *args.position,
            state_id,
            props.triggered,
            powered,
        ) else {
            return;
        };

        if powered && !props.triggered {
            props.triggered = true;
            if args
                .world
                .set_block_state_if(
                    args.position,
                    props.to_state_id(args.block),
                    BlockFlags::NOTIFY_LISTENERS,
                    |current| current == state_id,
                )
                .is_some()
            {
                args.world
                    .schedule_block_tick(args.block, *args.position, 4, TickPriority::Normal);
            }
        } else if !powered && props.triggered {
            props.triggered = false;
            args.world.set_block_state_if(
                args.position,
                props.to_state_id(args.block),
                BlockFlags::NOTIFY_LISTENERS,
                |current| current == state_id,
            );
        }
    }

    fn on_scheduled_tick(&self, args: OnScheduledTickArgs<'_>) {
        let (_block, state) = args.world.get_block_and_state(args.position);
        if let Some(block_entity) = args.world.get_block_entity(args.position) {
            let Some(dropper) = block_entity.as_any().downcast_ref::<DropperBlockEntity>() else {
                return;
            };

            let props = DispenserLikeProperties::from_state_id(state.id);
            let direction = props.facing.to_block_direction();
            if let Some((slot_index, item)) =
                dropper.get_random_slot(args.world.random(), direction)
            {
                let target_pos = args.position.offset(direction.to_offset());

                if let Some(container) =
                    HopperBlockEntity::get_container_at(args.world, &target_pos)
                {
                    // Taken and restored under the slot lock, a hopper filling the dropper meanwhile keeps its items.
                    let Some(one_item) = HopperBlockEntity::take_one(dropper, slot_index, &item)
                    else {
                        return;
                    };
                    if !HopperBlockEntity::add_item(
                        Some(dropper),
                        container.as_ref(),
                        one_item.clone(),
                        Some(direction.opposite()),
                    )
                    .is_empty()
                        && let Some(leftover) =
                            HopperBlockEntity::put_back(dropper, slot_index, one_item)
                    {
                        args.world.drop_stack(args.position, leftover);
                    }
                    return;
                }

                // No container found, dispense item into the world
                let Some(drop_item) = HopperBlockEntity::take_one(dropper, slot_index, &item)
                else {
                    return;
                };
                let facing = to_normal(props.facing);
                let mut pos = args.position.to_centered_f64().add(&(facing * 0.7));

                pos.y -= match props.facing {
                    Facing::Up | Facing::Down => 0.125,
                    _ => 0.15625,
                };

                let entity = Entity::new(args.world.clone(), pos, &EntityType::ITEM);
                let random = args.world.random();
                let rd = random.next_f64() * 0.1 + 0.2;

                let velocity = Vector3::new(
                    random.next_triangular(facing.x * rd, 0.017_227_5 * 6.),
                    random.next_triangular(0.2, 0.017_227_5 * 6.),
                    random.next_triangular(facing.z * rd, 0.017_227_5 * 6.),
                );

                let item_entity = Arc::new(ItemEntity::new_with_velocity(
                    entity, drop_item, velocity, 40,
                ));
                args.world.spawn_entity(item_entity);

                args.world
                    .sync_world_event(WorldEvent::SoundDispenserDispense, *args.position, 0);

                args.world.sync_world_event(
                    WorldEvent::ParticlesShootSmoke,
                    *args.position,
                    to_data3d(props.facing),
                );
            } else {
                args.world
                    .sync_world_event(WorldEvent::SoundDispenserFail, *args.position, 0);
            }
        }
    }

    fn get_comparator_output(&self, args: GetComparatorOutputArgs<'_>) -> Option<u8> {
        puffkin_core::block::container_comparator_output(&args)
    }
}
