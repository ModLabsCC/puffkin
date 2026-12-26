use puffkin_core::item::common::crossbow;
use std::any::Any;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use puffkin_core::block::registry::BlockActionResult;
use puffkin_core::entity::EntityBase;
use puffkin_core::entity::player::Player;
use puffkin_core::item::projectile_weapon::ProjectileWeaponItem;
use puffkin_core::item::{ItemBehaviour, ItemMetadata};
use puffkin_data::data_component_impl::{ChargedProjectilesImpl, EquipmentSlot};
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::sound::Sound;
use puffkin_data::statistic::StatisticCategory;
use puffkin_util::math::quaternion::Quaternion;
use puffkin_util::math::vector3::Vector3;
use puffkin_util::{GameMode, Hand};

pub struct CrossbowItem;

impl ItemMetadata for CrossbowItem {
    fn ids() -> Box<[u16]> {
        Box::new([Item::CROSSBOW.id])
    }
}

impl ItemBehaviour for CrossbowItem {
    fn normal_use_with_hand(
        &self,
        _item: &Item,
        player: &Player,
        _yaw: f32,
        _pitch: f32,
        hand: Hand,
    ) -> BlockActionResult {
        let stack = player.inventory().get_stack_in_hand(hand);

        // Every crossbow carries a ChargedProjectiles component by default, so its mere
        // presence does not mean the crossbow is loaded. Vanilla checks the list is also
        // non-empty (CrossbowItem.java:68).
        if crossbow::is_charged(&stack) {
            Self::fire_projectiles(player, hand);
            return BlockActionResult::Consume;
        }

        let has_projectiles = player.find_crossbow_projectile().is_some();
        if !has_projectiles && player.gamemode.load() != GameMode::Creative {
            return BlockActionResult::Fail;
        }

        player
            .living_entity
            .set_active_hand(hand, stack, crossbow::USE_DURATION);
        BlockActionResult::Consume
    }

    fn on_use_tick(
        &self,
        _stack: &ItemStack,
        user: &dyn puffkin_core::entity::EntityBase,
        remaining_use_ticks: i32,
    ) {
        let Some((hand, slot, mut stack)) = crossbow::read_charging_stack(user) else {
            if let Some(player) = user.get_player() {
                player.living_entity.clear_active_hand();
            }
            return;
        };
        let entity = user.get_entity();
        let world = entity.world.load_full();
        let pos = entity.pos.load();
        let use_ticks = crossbow::USE_DURATION - remaining_use_ticks;
        crossbow::play_charging_progress_sounds(&world, &pos, &stack, use_ticks);

        if use_ticks >= crossbow::get_charge_duration(&stack)
            && !crossbow::is_charged(&stack)
            && crossbow::try_load_projectiles_for_living(user, hand, &slot, &mut stack)
        {
            crossbow::play_loading_end_sound(&world, &pos, user.sound_source());
        }
        if user.get_player().is_none()
            && let Some(living) = user.get_living_entity()
        {
            *living
                .item_in_use
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(stack);
        }
    }

    fn on_stopped_using(&self, stack: &ItemStack, player: &Player) {
        let remaining_use_ticks = player.living_entity.item_use_time.load(Ordering::Relaxed);
        if remaining_use_ticks > 0 {
            self.on_use_tick(stack, player, remaining_use_ticks);
        }
        player.living_entity.clear_active_hand();
    }

    fn get_use_duration(&self) -> i32 {
        crossbow::USE_DURATION
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

impl CrossbowItem {
    pub const ARROW_POWER: f32 = 3.15;
    pub const FIREWORK_POWER: f32 = 1.6;
    /// Loads default mob ammo (arrows, scaled by Multishot) into `stack`.
    pub fn load_mob_default_projectiles(stack: &mut ItemStack) -> bool {
        crossbow::load_projectiles_into_stack(stack, &ItemStack::new(1, &Item::ARROW), false)
            .is_some()
    }

    fn fire_projectiles(player: &Player, hand: Hand) {
        let mut held = player.inventory().get_stack_in_hand(hand);
        let projectiles: Vec<ItemStack> = match held.get_data_component::<ChargedProjectilesImpl>()
        {
            Some(charged) if !charged.projectiles.is_empty() => charged
                .projectiles
                .iter()
                .filter_map(ItemStack::read_item_stack)
                .collect(),
            _ => return,
        };
        crossbow::clear_charged_projectiles(&mut held);
        player.inventory().set_stack_in_hand(hand, held.clone());
        if projectiles.is_empty() {
            return;
        }

        let power = if projectiles
            .iter()
            .any(|p| p.item.id == Item::FIREWORK_ROCKET.id)
        {
            Self::FIREWORK_POWER
        } else {
            Self::ARROW_POWER
        };
        Self::shoot(player, hand, &held, &projectiles, power);

        let weapon_item = if player.inventory().get_stack_in_hand(hand).is_empty() {
            &Item::AIR
        } else {
            held.item
        };
        player.trigger_advancement(
            puffkin_core::entity::player::advancement::trigger::AdvancementTrigger::ShotCrossbow {
                item_id: weapon_item.registry_key.to_string(),
            },
        );
        player.increment_stat(StatisticCategory::Used, i32::from(weapon_item.id), 1);
    }

    fn shoot(
        player: &Player,
        hand: Hand,
        weapon: &ItemStack,
        projectiles: &[ItemStack],
        power: f32,
    ) {
        let world = player.world();
        let shooter = player.get_entity();
        let slot = if hand == Hand::Left {
            EquipmentSlot::OFF_HAND
        } else {
            EquipmentSlot::MAIN_HAND
        };

        let max_angle =
            puffkin_core::enchantment::EnchantmentHelper::process_projectile_spread(weapon, 0.0);
        let angle_step = if projectiles.len() == 1 {
            0.0
        } else {
            2.0 * max_angle / (projectiles.len() as f32 - 1.0)
        };
        let angle_offset = ((projectiles.len() - 1) % 2) as f32 * angle_step / 2.0;
        let mut direction = 1.0f32;
        let mut expected_weapon = weapon.clone();

        let (yaw, pitch) = (shooter.yaw.load(), shooter.pitch.load());
        let view = Vector3::rotation_vector(pitch, yaw);
        let up = Vector3::rotation_vector(pitch - 90.0, yaw);

        for (i, projectile) in projectiles.iter().enumerate() {
            if projectile.is_empty() {
                continue;
            }
            let angle = angle_offset + direction * (i.div_ceil(2) as f32) * angle_step;
            direction = -direction;
            let shot = Quaternion::from_angle_axis(angle.to_radians(), up)
                .transform_f32(view.to_f32_lossy())
                .to_f64();

            let spawned: Arc<dyn EntityBase> = if projectile.item.id == Item::FIREWORK_ROCKET.id {
                let pos = shooter.pos.load();
                let rocket_entity = puffkin_core::entity::Entity::new(
                    world.clone(),
                    Vector3::new(pos.x, shooter.get_eye_y() - f64::from(0.15f32), pos.z),
                    &puffkin_data::entity::EntityType::FIREWORK_ROCKET,
                );
                let rocket =
                    puffkin_core::entity::projectile::firework_rocket::FireworkRocketEntity::new_shot_at_angle(
                        rocket_entity,
                        shooter,
                        projectile.copy_with_count(1),
                    );
                rocket
                    .entity
                    .set_velocity(shot.x, shot.y, shot.z, f64::from(power), 1.0);
                Arc::new(rocket)
            } else {
                let arrow = ProjectileWeaponItem::create_projectile(
                    world.clone(),
                    shooter,
                    weapon,
                    projectile,
                    true,
                    false,
                );
                arrow.set_velocity(shot.x, shot.y, shot.z, f64::from(power), 1.0);
                Arc::new(arrow)
            };
            world.play_sound_fine(
                Sound::ItemCrossbowShoot,
                player.sound_source(),
                &shooter.pos.load(),
                1.0,
                crossbow::shot_sound_pitch(&shooter.random, i),
            );
            if !world.spawn_entity(spawned) {
                continue;
            }
            let Some(slot_index) = player.inventory().equipment_slot_index(&slot) else {
                break;
            };
            let current = player.inventory().get_slot(slot_index);
            if current.is_empty() || !current.are_items_and_components_equal(&expected_weapon) {
                continue;
            }

            player.damage_item_in_slot(&slot, crossbow::durability_use(projectile));
            let current = player.inventory().get_slot(slot_index);
            if current.is_empty() {
                break;
            }
            if current.item.id == expected_weapon.item.id {
                expected_weapon = current;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use puffkin_data::data_component::DataComponent;
    use puffkin_data::dimension::Dimension;
    use puffkin_data::entity::EntityType;
    use puffkin_util::math::vector2::Vector2;
    use puffkin_world::chunk::ChunkData;

    use super::*;
    use crate::test_support::world_in_dimension;
    use puffkin_core::entity::Entity;
    use puffkin_mobs::mob::piglin::PiglinEntity;
    use puffkin_mobs::passive::cow::CowEntity;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[tokio::test]
    async fn mob_crossbow_attack_damages_slot_per_projectile_and_aborts_on_break() -> TestResult {
        let folder = tempfile::tempdir()?;
        let world = world_in_dimension(&folder, Dimension::THE_NETHER.clone());
        world
            .level
            .loaded_chunks
            .insert(Vector2::new(0, 0), ChunkData::empty_sync(0, 0));

        let shooter = PiglinEntity::new(Entity::new(
            world.clone(),
            Vector3::new(0.5, 64.0, 0.5),
            &EntityType::PIGLIN,
        ));
        let target = CowEntity::new(Entity::new(
            world.clone(),
            Vector3::new(5.5, 64.0, 0.5),
            &EntityType::COW,
        ));
        world.spawn_entity(shooter.clone());
        world.spawn_entity(target.clone());

        let arrow_nbt = ItemStack::new(1, &Item::ARROW)
            .to_nbt()
            .ok_or("Expected arrow NBT")?;
        let mut crossbow = ItemStack::new(1, &Item::CROSSBOW);
        let max_damage = crossbow.get_max_damage().ok_or("Crossbow max damage")?;
        crossbow.set_damage(max_damage - 2);
        crossbow.patch.push((
            DataComponent::ChargedProjectiles,
            Some(Box::new(ChargedProjectilesImpl {
                projectiles: vec![arrow_nbt.clone(), arrow_nbt.clone(), arrow_nbt],
            })),
        ));
        shooter
            .mob_entity
            .set_item_slot(&EquipmentSlot::MAIN_HAND, crossbow);

        crossbow::perform_mob_crossbow_attack(shooter.as_ref(), target.as_ref(), 1.6);

        let spawned_arrows: Vec<_> = world
            .entities
            .load()
            .iter()
            .filter(|e| e.get_entity().entity_type == &EntityType::ARROW)
            .cloned()
            .collect();
        assert_eq!(spawned_arrows.len(), 2);
        for spawned in &spawned_arrows {
            let arrow = spawned
                .cast_any()
                .downcast_ref::<puffkin_core::entity::projectile::arrow::ArrowEntity>()
                .ok_or("Expected ArrowEntity")?;
            assert_eq!(
                arrow.pickup.load(),
                puffkin_core::entity::projectile::arrow::ArrowPickup::Disallowed
            );
        }
        assert!(shooter.main_hand_item().is_empty());

        let firework_nbt = ItemStack::new(1, &Item::FIREWORK_ROCKET)
            .to_nbt()
            .ok_or("Expected firework NBT")?;
        let mut firework_crossbow = ItemStack::new(1, &Item::CROSSBOW);
        firework_crossbow.set_damage(max_damage - 5);
        firework_crossbow.patch.push((
            DataComponent::ChargedProjectiles,
            Some(Box::new(ChargedProjectilesImpl {
                projectiles: vec![firework_nbt.clone()],
            })),
        ));
        shooter
            .mob_entity
            .set_item_slot(&EquipmentSlot::MAIN_HAND, firework_crossbow);

        crossbow::perform_mob_crossbow_attack(shooter.as_ref(), target.as_ref(), 1.6);
        assert_eq!(shooter.main_hand_item().get_damage(), max_damage - 2);

        let mut loaded_again = shooter.main_hand_item();
        loaded_again.patch.push((
            DataComponent::ChargedProjectiles,
            Some(Box::new(ChargedProjectilesImpl {
                projectiles: vec![firework_nbt],
            })),
        ));
        shooter
            .mob_entity
            .set_item_slot(&EquipmentSlot::MAIN_HAND, loaded_again);
        crossbow::perform_mob_crossbow_attack(shooter.as_ref(), target.as_ref(), 1.6);
        assert!(shooter.main_hand_item().is_empty());

        world.level.shutdown().await;
        Ok(())
    }

    struct SpawnHook {
        mode: Arc<std::sync::atomic::AtomicU8>,
        shooter: Arc<PiglinEntity>,
    }

    impl
        puffkin_core::plugin::EventRwHandler<
            puffkin_core::plugin::api::events::entity::entity_spawn::EntitySpawnEvent,
        > for SpawnHook
    {
        fn handle<'a>(
            &'a self,
            _server: &'a Arc<puffkin_core::server::Server>,
            event: &'a mut puffkin_core::plugin::api::events::entity::entity_spawn::EntitySpawnEvent,
        ) -> puffkin_core::plugin::BoxFuture<'a, ()> {
            Box::pin(async move {
                if event.entity_type != "minecraft:arrow" {
                    return;
                }
                match self.mode.load(std::sync::atomic::Ordering::Relaxed) {
                    1 => event.cancelled = true,
                    2 => {
                        self.shooter.mob_entity.set_item_slot(
                            &EquipmentSlot::MAIN_HAND,
                            ItemStack::new(1, &Item::GOLDEN_SWORD),
                        );
                    }
                    _ => {}
                }
            })
        }
    }

    fn arrow_count(world: &Arc<puffkin_core::world::World>) -> usize {
        world
            .entities
            .load()
            .iter()
            .filter(|e| e.get_entity().entity_type == &EntityType::ARROW)
            .count()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mob_crossbow_attack_skips_wear_on_cancelled_spawn_and_aborts_on_weapon_swap()
    -> TestResult {
        use std::sync::atomic::{AtomicU8, Ordering};

        use crate::test_support::server;
        use puffkin_core::plugin::api::events::EventPriority;

        let folder = tempfile::tempdir()?;
        let srv = server(&folder).await?;
        let world = srv.get_world_from_dimension(&Dimension::THE_NETHER);
        world
            .level
            .loaded_chunks
            .insert(Vector2::new(0, 0), ChunkData::empty_sync(0, 0));

        let shooter = PiglinEntity::new(Entity::new(
            world.clone(),
            Vector3::new(0.5, 64.0, 0.5),
            &EntityType::PIGLIN,
        ));
        let target = CowEntity::new(Entity::new(
            world.clone(),
            Vector3::new(5.5, 64.0, 0.5),
            &EntityType::COW,
        ));
        assert!(world.spawn_entity(shooter.clone()));
        assert!(world.spawn_entity(target.clone()));

        let mode = Arc::new(AtomicU8::new(1));
        srv.plugin_manager.register_blocking(
            Arc::new(SpawnHook {
                mode: Arc::clone(&mode),
                shooter: Arc::clone(&shooter),
            }),
            EventPriority::Highest,
            None,
        );

        let arrow_nbt = ItemStack::new(1, &Item::ARROW)
            .to_nbt()
            .ok_or("Expected arrow NBT")?;
        let mut crossbow = ItemStack::new(1, &Item::CROSSBOW);
        crossbow.patch.push((
            DataComponent::ChargedProjectiles,
            Some(Box::new(ChargedProjectilesImpl {
                projectiles: vec![arrow_nbt.clone(), arrow_nbt],
            })),
        ));
        shooter
            .mob_entity
            .set_item_slot(&EquipmentSlot::MAIN_HAND, crossbow.clone());

        crossbow::perform_mob_crossbow_attack(shooter.as_ref(), target.as_ref(), 1.6);
        assert_eq!(shooter.main_hand_item().get_damage(), 0);
        assert_eq!(arrow_count(&world), 0);

        mode.store(2, Ordering::Relaxed);
        shooter
            .mob_entity
            .set_item_slot(&EquipmentSlot::MAIN_HAND, crossbow);
        crossbow::perform_mob_crossbow_attack(shooter.as_ref(), target.as_ref(), 1.6);
        assert_eq!(shooter.main_hand_item().item.id, Item::GOLDEN_SWORD.id);
        assert_eq!(shooter.main_hand_item().get_damage(), 0);
        assert_eq!(arrow_count(&world), 1);

        srv.shutdown().await;
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn pillager_goal_shares_crossbow_on_use_tick_charging() -> TestResult {
        use std::borrow::Cow;

        use puffkin_data::Enchantment;
        use puffkin_data::data_component_impl::EnchantmentsImpl;

        use crate::test_support::server;
        use puffkin_mobs::mob::pillager::PillagerEntity;

        let folder = tempfile::tempdir()?;
        let srv = server(&folder).await?;
        let world = srv.get_world_from_dimension(&Dimension::OVERWORLD);
        world
            .level
            .loaded_chunks
            .insert(Vector2::new(0, 0), ChunkData::empty_sync(0, 0));

        let pillager = PillagerEntity::new(Entity::new(
            world.clone(),
            Vector3::new(0.5, 64.0, 0.5),
            &EntityType::PILLAGER,
        ));
        let target: Arc<dyn EntityBase> = CowEntity::new(Entity::new(
            world.clone(),
            Vector3::new(3.5, 64.0, 0.5),
            &EntityType::COW,
        ));
        assert!(world.spawn_entity(pillager.clone()));
        assert!(world.spawn_entity(target.clone()));

        let mut crossbow = ItemStack::new(1, &Item::CROSSBOW);
        crossbow.set_data_component(EnchantmentsImpl {
            enchantment: Cow::Owned(vec![
                (&Enchantment::QUICK_CHARGE, 2),
                (&Enchantment::MULTISHOT, 1),
            ]),
        });
        pillager
            .mob_entity
            .set_item_slot(&EquipmentSlot::MAIN_HAND, crossbow);
        pillager.mob_entity.set_target(Some(target));

        for _ in 0..25 {
            pillager.tick(pillager.as_ref(), &srv);
            let held = pillager
                .mob_entity
                .living_entity
                .held_item(pillager.as_ref());
            if crossbow::is_charged(&held) {
                break;
            }
        }

        let charged_held = pillager
            .mob_entity
            .living_entity
            .held_item(pillager.as_ref());
        let charged = charged_held
            .get_data_component::<ChargedProjectilesImpl>()
            .ok_or("Expected Pillager crossbow to charge through shared on_use_tick")?;
        assert_eq!(charged.projectiles.len(), 3);

        srv.shutdown().await;
        Ok(())
    }
}
