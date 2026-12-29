use puffkin_core::block::registry::BlockActionResult;
use puffkin_core::item::common::spawn_egg;
use std::sync::Arc;

use puffkin_core::block::entities::mob_spawner::MobSpawnerBlockEntity;
use puffkin_core::entity::EntityBase;
use puffkin_core::entity::mob::spawn::{EntitySpawnReason, finalize_spawn};
use puffkin_core::entity::player::Player;
use puffkin_core::entity::r#type::from_type;
use puffkin_core::item::{ItemBehaviour, ItemMetadata};
use puffkin_core::plugin::api::events::entity::creature_spawn::CreatureSpawnReason;
use puffkin_core::server::Server;
use puffkin_core::world::{World, areas::rule, game_event::GameEventContext};
use puffkin_data::data_component_impl::EntityDataImpl;
use puffkin_data::entity::{EntityType, MobCategory};
use puffkin_data::game_event::GameEvent;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::statistic::StatisticCategory;
use puffkin_data::translation;
use puffkin_data::{Block, BlockDirection};
use puffkin_inventory::player::player_inventory::PlayerInventory;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_util::math::wrap_degrees;
use puffkin_util::text::TextComponent;
use puffkin_util::{Difficulty, Hand};
use uuid::Uuid;

pub struct SpawnEggItem;

impl ItemMetadata for SpawnEggItem {
    fn ids() -> Box<[u16]> {
        puffkin_data::entity::spawn_egg_ids()
    }
}

fn is_disallowed_in_peaceful(entity_type: &EntityType, world: &World) -> bool {
    entity_type.category == &MobCategory::MONSTER
        && entity_type != &EntityType::PIGLIN
        && entity_type != &EntityType::SHULKER
        && world.level_info.load().difficulty == Difficulty::Peaceful
}

/// Vanilla `EntityType.spawn` with the stack of a spawn egg.
pub fn spawn_from_egg(
    item: &ItemStack,
    entity_type: &'static EntityType,
    pos: Vector3<f64>,
    world: &Arc<World>,
    reason: EntitySpawnReason,
    user: Option<&Player>,
) -> bool {
    let mob = from_type(entity_type, pos, world, Uuid::new_v4());
    let entity = mob.get_entity();
    let yaw = wrap_degrees(world.random().next_f32() * 360.0);
    entity.set_rotation(yaw, 0.0);
    entity.head_yaw.store(yaw);
    entity.body_yaw.store(yaw);
    finalize_spawn(&mob, world, reason, None);
    spawn_egg::apply_entity_variant(item, mob.as_ref(), user);

    let event_reason = if reason == EntitySpawnReason::Dispenser {
        CreatureSpawnReason::DispenseEgg
    } else {
        CreatureSpawnReason::SpawnerEgg
    };
    let player = user.and_then(|user| world.get_player_by_uuid(user.gameprofile.id));
    if !world.spawn_creature(mob.clone(), event_reason, player) {
        return false;
    }
    if let Some(mob) = mob.get_mob() {
        mob.play_ambient_sound();
    }
    true
}

impl ItemBehaviour for SpawnEggItem {
    fn normal_use(&self, item: &Item, player: &Player) -> BlockActionResult {
        let (yaw, pitch) = player.rotation();
        self.normal_use_with_hand(item, player, yaw, pitch, Hand::Right)
    }

    fn normal_use_with_hand(
        &self,
        item: &Item,
        player: &Player,
        yaw: f32,
        pitch: f32,
        hand: Hand,
    ) -> BlockActionResult {
        let mut stack = player.inventory.get_stack_in_hand(hand);
        if stack.is_empty() || stack.item.id != item.id {
            return BlockActionResult::Pass;
        }
        if let Some(entity_type) = spawn_egg::entity_type_from_spawn_egg_stack(&stack) {
            let world = player.world();
            let (start_pos, end_pos) = self.get_start_and_end_pos_with_rotation(player, yaw, pitch);
            let hit = world.clip(&puffkin_world::clip::ClipContext::new(
                start_pos,
                end_pos,
                puffkin_world::clip::ClipBlock::Outline,
                puffkin_world::clip::ClipFluid::SourceOnly,
            ));

            if hit.is_miss {
                return BlockActionResult::Pass;
            }

            let hit_pos = hit.block_pos;
            let hit_block = world.get_block(&hit_pos);
            if hit_block != &Block::WATER && hit_block != &Block::LAVA {
                return BlockActionResult::Pass;
            }
            if is_disallowed_in_peaceful(entity_type, &world) {
                return BlockActionResult::Fail;
            }

            let pos = Vector3::new(
                f64::from(hit_pos.0.x) + 0.5,
                f64::from(hit_pos.0.y),
                f64::from(hit_pos.0.z) + 0.5,
            );
            if !player.areas_allow(rule::BUILD, pos) {
                return BlockActionResult::Fail;
            }
            if !spawn_from_egg(
                &stack,
                entity_type,
                pos,
                &world,
                EntitySpawnReason::SpawnItemUse,
                Some(player),
            ) {
                return BlockActionResult::Fail;
            }

            stack.decrement_unless_creative(player.gamemode.load(), 1);
            player.inventory.set_stack_in_hand(hand, stack.clone());
            let slot_index = match hand {
                Hand::Right => player.inventory.get_selected_slot() as usize,
                Hand::Left => PlayerInventory::OFF_HAND_SLOT,
            };
            player.sync_hand_slot(slot_index, stack);
            world.emit_game_event(GameEvent::EntityPlace.name(), pos);
            player.increment_stat(StatisticCategory::Used, i32::from(item.id), 1);
            BlockActionResult::Success
        } else {
            BlockActionResult::Fail
        }
    }

    fn use_on_block(
        &self,
        item: &mut ItemStack,
        player: &Player,
        location: BlockPos,
        face: BlockDirection,
        _cursor_pos: Vector3<f32>,
        _block: &Block,
        _server: &Server,
    ) -> BlockActionResult {
        if let Some(entity_type) = spawn_egg::entity_type_from_spawn_egg_stack(item) {
            let world = player.world();

            if let Some(block_entity) = world.get_block_entity(&location)
                && matches!(
                    block_entity.resource_location(),
                    MobSpawnerBlockEntity::ID
                        | puffkin_core::block::entities::trial_spawner::TrialSpawnerBlockEntity::ID
                )
            {
                let Some(data) = item.get_data_component::<EntityDataImpl>() else {
                    return BlockActionResult::Fail;
                };
                if data.get_entity_type().is_none()
                    || (!entity_type.allowed_in_peaceful
                        && world.level_info.load().difficulty == Difficulty::Peaceful)
                {
                    return BlockActionResult::Fail;
                }
                if !world.level_info.load().game_rules.spawner_blocks_work {
                    player.send_system_message_raw(
                        &TextComponent::translate(
                            translation::java::ADVMODE_NOTENABLED_SPAWNER,
                            [],
                        ),
                        false,
                    );
                    return BlockActionResult::Fail;
                }
                let tag = data
                    .nbt
                    .as_ref()
                    .filter(|_| spawn_egg::can_place_op_nbt(player));
                if let Some(spawner) = block_entity
                    .as_any()
                    .downcast_ref::<MobSpawnerBlockEntity>()
                {
                    spawner.set_entity_data(entity_type, tag, world.random());
                    world.update_block_entity(&block_entity);
                } else if let Some(trial_spawner) = block_entity
                    .as_any()
                    .downcast_ref::<puffkin_core::block::entities::trial_spawner::TrialSpawnerBlockEntity>()
                {
                    trial_spawner.set_entity_type(entity_type, tag, &world);
                    world.update_block_entity(&block_entity);
                } else {
                    return BlockActionResult::Fail;
                }
                world.emit_game_event_with_context(
                    GameEvent::BlockChange.name(),
                    location.to_centered_f64(),
                    &GameEventContext::new(Some(player), None),
                );
                item.decrement_unless_creative(player.gamemode.load(), 1);
                return BlockActionResult::Success;
            }

            if is_disallowed_in_peaceful(entity_type, &world) {
                return BlockActionResult::Fail;
            }

            let target_state = world.get_block_state(&location);
            let spawn_block_pos = if target_state.collision_shapes.is_empty() {
                location
            } else {
                BlockPos(location.0 + face.to_offset())
            };
            let pos = Vector3::new(
                f64::from(spawn_block_pos.0.x) + 0.5,
                f64::from(spawn_block_pos.0.y),
                f64::from(spawn_block_pos.0.z) + 0.5,
            );
            if spawn_from_egg(
                item,
                entity_type,
                pos,
                &world,
                EntitySpawnReason::SpawnItemUse,
                Some(player),
            ) {
                item.decrement_unless_creative(player.gamemode.load(), 1);
                world.emit_game_event(GameEvent::EntityPlace.name(), spawn_block_pos.to_f64());
            }
            BlockActionResult::Success
        } else {
            BlockActionResult::Pass
        }
    }

    fn use_on_entity(
        &self,
        item: &mut ItemStack,
        player: &Player,
        entity: Arc<dyn EntityBase>,
    ) -> bool {
        if let Some(entity_type) = spawn_egg::entity_type_from_spawn_egg_stack(item)
            && entity.get_entity().entity_type.id == entity_type.id
        {
            let world = player.world();
            if is_disallowed_in_peaceful(entity_type, &world) {
                return false;
            }
            let pos = entity.get_entity().pos.load();
            // Vanilla `spawnOffspringFromSpawnEgg`: the clicked animal is both parents, so the
            // baby gets its variant and attributes.
            let mob = entity
                .get_mob()
                .and_then(puffkin_core::entity::mob::Mob::as_animal)
                .map_or_else(
                    || from_type(entity_type, pos, &world, Uuid::new_v4()),
                    |animal| animal.get_breed_offspring(entity.as_ref()),
                );
            // no baby form, no offspring.
            if !mob
                .get_mob()
                .is_some_and(puffkin_core::entity::mob::Mob::spawn_as_baby)
            {
                return false;
            }
            mob.get_entity().set_rotation(0.0, 0.0);
            spawn_egg::apply_entity_variant(item, mob.as_ref(), Some(player));
            if world.spawn_creature(
                mob.clone(),
                CreatureSpawnReason::SpawnerEgg,
                world.get_player_by_uuid(player.gameprofile.id),
            ) {
                item.decrement_unless_creative(player.gamemode.load(), 1);
                world.emit_game_event(GameEvent::EntityPlace.name(), pos);
                if let (Some(parent), Some(offspring)) = (entity.get_mob(), mob.get_mob()) {
                    parent.on_offspring_spawned_from_egg(player, offspring);
                }
                return true;
            }
        }
        false
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
