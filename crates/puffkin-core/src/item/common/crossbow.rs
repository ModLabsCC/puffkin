//! Charging and shooting crossbows, for players and mobs.

use crate::entity::EntityBase;
use crate::entity::mob::Mob;
use crate::entity::player::Player;
use crate::item::projectile_weapon::ProjectileWeaponItem;
use puffkin_data::data_component::DataComponent;
use puffkin_data::data_component_impl::{
    ChargedProjectilesImpl, EnchantmentsImpl, EquipmentSlot, IntangibleProjectileImpl,
};
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::sound::{Sound, SoundCategory};
use puffkin_util::math::vector3::Vector3;
use puffkin_util::random::RandomSource;
use puffkin_util::{GameMode, Hand};
use std::sync::Arc;
use std::sync::atomic::Ordering;

pub const USE_DURATION: i32 = 72000;

pub const HIGH_SHOT_PITCH: f32 = 0.63;

pub const LOW_SHOT_PITCH: f32 = 0.43;

pub const MOB_ARROW_POWER: f32 = 1.6;

#[must_use]
pub fn get_charge_duration(stack: &ItemStack) -> i32 {
    crate::enchantment::EnchantmentHelper::modify_crossbow_charge_time(stack, 25).max(1)
}

/// Start and middle charging sounds from vanilla `CrossbowItem.onUseTick`, played once
/// as the charge crosses 20% and 50%.
pub fn play_charging_progress_sounds(
    world: &crate::world::World,
    pos: &Vector3<f64>,
    stack: &ItemStack,
    use_ticks: i32,
) {
    let charge_time = get_charge_duration(stack) as f32;
    let prev_percent = (use_ticks - 1) as f32 / charge_time;
    let tick_percent = use_ticks as f32 / charge_time;
    let quick_charge = quick_charge_level(stack);

    if prev_percent < 0.2 && tick_percent >= 0.2 {
        let start_sound = match quick_charge {
            1 => Sound::ItemCrossbowQuickCharge1,
            2 => Sound::ItemCrossbowQuickCharge2,
            3.. => Sound::ItemCrossbowQuickCharge3,
            _ => Sound::ItemCrossbowLoadingStart,
        };
        world.play_sound_fine(start_sound, SoundCategory::Players, pos, 0.5, 1.0);
    }

    if prev_percent < 0.5 && tick_percent >= 0.5 && quick_charge == 0 {
        world.play_sound_fine(
            Sound::ItemCrossbowLoadingMiddle,
            SoundCategory::Players,
            pos,
            0.5,
            1.0,
        );
    }
}

pub fn play_loading_end_sound(
    world: &crate::world::World,
    pos: &Vector3<f64>,
    category: SoundCategory,
) {
    world.play_sound_fine(
        Sound::ItemCrossbowLoadingEnd,
        category,
        pos,
        1.0,
        1.0 / (world.random().next_f32() * 0.5 + 1.0) + 0.2,
    );
}

#[must_use]
pub const fn durability_use(projectile: &ItemStack) -> i32 {
    if projectile.item.id == Item::FIREWORK_ROCKET.id {
        3
    } else {
        1
    }
}

pub fn clear_charged_projectiles(stack: &mut ItemStack) {
    stack
        .patch
        .retain(|(id, _)| *id != DataComponent::ChargedProjectiles);
}

pub fn load_projectiles_into_stack(
    stack: &mut ItemStack,
    projectile: &ItemStack,
    is_creative: bool,
) -> Option<bool> {
    let drawn = ProjectileWeaponItem::draw(stack, projectile, is_creative);
    let used_ammo = drawn
        .first()?
        .get_data_component::<IntangibleProjectileImpl>()
        .is_none();
    let charged_nbts: Vec<_> = drawn.iter().filter_map(ItemStack::to_nbt).collect();
    clear_charged_projectiles(stack);
    stack.patch.push((
        DataComponent::ChargedProjectiles,
        Some(Box::new(ChargedProjectilesImpl {
            projectiles: charged_nbts,
        })),
    ));
    Some(used_ammo)
}

#[must_use]
pub fn read_charging_stack(
    user: &dyn crate::entity::EntityBase,
) -> Option<(Hand, EquipmentSlot, ItemStack)> {
    let living = user.get_living_entity()?;
    let active_hand = *living
        .active_hand
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let hand = if user.get_player().is_some() {
        active_hand.unwrap_or(Hand::Right)
    } else {
        active_hand?
    };
    let slot = if hand == Hand::Left {
        EquipmentSlot::OFF_HAND
    } else {
        EquipmentSlot::MAIN_HAND
    };
    if let Some(player) = user.get_player() {
        let stack = player.inventory().get_stack_in_hand(hand);
        return (!stack.is_empty() && stack.item.id == Item::CROSSBOW.id)
            .then_some((hand, slot, stack));
    }
    let used_id = living
        .item_in_use
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
        .filter(|item| !item.is_empty())
        .map(|item| item.item.id)?;
    if used_id != Item::CROSSBOW.id {
        return None;
    }
    let current = living
        .entity_equipment
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&slot);
    (!current.is_empty() && current.item.id == Item::CROSSBOW.id).then_some((hand, slot, current))
}

pub fn try_load_projectiles_for_living(
    user: &dyn crate::entity::EntityBase,
    hand: Hand,
    slot: &EquipmentSlot,
    stack: &mut ItemStack,
) -> bool {
    if let Some(player) = user.get_player() {
        return try_load_projectiles(player, hand, stack);
    }
    let Some(mob) = user.get_mob() else {
        return false;
    };
    try_load_mob_projectiles(mob, slot, stack)
}

pub fn try_load_mob_projectiles(
    mob: &dyn Mob,
    slot: &EquipmentSlot,
    out_stack: &mut ItemStack,
) -> bool {
    let living = &mob.get_mob_entity().living_entity;
    let loaded = {
        let mut equipment = living
            .entity_equipment
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut current = equipment.get(slot);
        if current.is_empty() || current.item.id != Item::CROSSBOW.id || is_charged(&current) {
            None
        } else {
            let ammo_slot = [EquipmentSlot::OFF_HAND, EquipmentSlot::MAIN_HAND]
                .into_iter()
                .find(|candidate| {
                    let held = equipment.get(candidate);
                    !held.is_empty() && ProjectileWeaponItem::is_arrow_or_firework(held.item)
                });
            let projectile = ammo_slot.as_ref().map_or_else(
                || ItemStack::new(1, &Item::ARROW),
                |candidate| equipment.get(candidate),
            );
            load_projectiles_into_stack(&mut current, &projectile, false).map(|used_ammo| {
                equipment.put(slot, current.clone());
                let mut updates = vec![(slot.clone(), current.clone())];
                if let Some(ammo_slot) = ammo_slot.filter(|_| used_ammo) {
                    let mut remaining = equipment.get(&ammo_slot);
                    if remaining.item_count > 1 {
                        remaining.item_count -= 1;
                    } else {
                        remaining = ItemStack::EMPTY.clone();
                    }
                    equipment.put(&ammo_slot, remaining.clone());
                    updates.push((ammo_slot, remaining));
                }
                (current, updates)
            })
        }
    };
    let Some((stack, updates)) = loaded else {
        return false;
    };
    living.send_equipment_changes(&updates);
    *out_stack = stack;
    true
}

/// Mirrors vanilla `LivingEntity.releaseUsingItem` completion for crossbow mobs.
pub fn release_using_mob(user: &dyn crate::entity::EntityBase) {
    let Some(living) = user.get_living_entity() else {
        return;
    };
    let remaining_use_ticks = living.item_use_time.load(Ordering::Relaxed);
    if remaining_use_ticks > 0
        && let Some((hand, slot, mut stack)) = read_charging_stack(user)
    {
        let use_ticks = USE_DURATION - remaining_use_ticks;
        let entity = user.get_entity();
        let world = entity.world.load_full();
        let pos = entity.pos.load();
        play_charging_progress_sounds(&world, &pos, &stack, use_ticks);
        if use_ticks >= get_charge_duration(&stack)
            && !is_charged(&stack)
            && try_load_projectiles_for_living(user, hand, &slot, &mut stack)
        {
            play_loading_end_sound(&world, &pos, user.sound_source());
        }
    }
    living.clear_active_hand();
}

pub fn read_mob_crossbow_ammo(
    living: &crate::entity::living::LivingEntity,
) -> Option<(EquipmentSlot, ItemStack, Vec<ItemStack>)> {
    let equipment = living
        .entity_equipment
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let slot = if equipment.get(&EquipmentSlot::MAIN_HAND).item.id == Item::CROSSBOW.id {
        EquipmentSlot::MAIN_HAND
    } else if equipment.get(&EquipmentSlot::OFF_HAND).item.id == Item::CROSSBOW.id {
        EquipmentSlot::OFF_HAND
    } else {
        return None;
    };
    let stack = equipment.get(&slot);
    if stack.is_empty() {
        return None;
    }
    let charged_projectiles: Vec<ItemStack> = stack
        .get_data_component::<ChargedProjectilesImpl>()
        .map(|c| {
            c.projectiles
                .iter()
                .filter_map(ItemStack::read_item_stack)
                .collect()
        })
        .filter(|list: &Vec<ItemStack>| !list.is_empty())?;
    Some((slot, stack, charged_projectiles))
}

pub fn clear_charged_projectiles_if_unchanged(
    living: &crate::entity::living::LivingEntity,
    slot: &EquipmentSlot,
    weapon: &mut ItemStack,
) -> bool {
    if weapon
        .get_data_component::<ChargedProjectilesImpl>()
        .is_none()
    {
        return true;
    }
    let cleared = {
        let mut equipment = living
            .entity_equipment
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let current = equipment.get(slot);
        if current.is_empty() || !current.are_items_and_components_equal(weapon) {
            false
        } else {
            clear_charged_projectiles(weapon);
            equipment.put(slot, weapon.clone());
            true
        }
    };
    if cleared {
        living.send_equipment_changes(&[(slot.clone(), weapon.clone())]);
    }
    cleared
}

pub fn fire_mob_crossbow_shoot_event(world: &Arc<crate::world::World>, entity_id: i32) -> bool {
    let Some(server) = world.server.upgrade() else {
        return true;
    };
    let mut event = crate::plugin::api::events::entity::entity_shoot_bow::EntityShootBowEvent::new(
        entity_id,
        "minecraft:crossbow".to_string(),
        1.0,
    );
    event = server.plugin_manager.fire_blocking(&server, event);
    !event.cancelled
}

pub fn shot_sound_pitch(random: &RandomSource, index: usize) -> f32 {
    if index == 0 {
        return 1.0;
    }
    let base = if index & 1 == 1 {
        HIGH_SHOT_PITCH
    } else {
        LOW_SHOT_PITCH
    };
    1.0 / (random.next_f32() * 0.5 + 1.8) + base
}

/// Fires a mob's crossbow toward `target`, matching vanilla `CrossbowItem.performShooting`
/// and `CrossbowAttackMob.performCrossbowAttack`.
pub fn perform_mob_crossbow_attack(mob: &dyn Mob, target: &dyn EntityBase, power: f32) {
    let mob_entity = mob.get_mob_entity();
    let living = &mob_entity.living_entity;
    let entity = &living.entity;
    let world = entity.world.load_full();
    let mob_pos = entity.pos.load();

    let Some((slot, mut weapon, charged_projectiles)) = read_mob_crossbow_ammo(living) else {
        return;
    };
    if !fire_mob_crossbow_shoot_event(&world, entity.entity_id) {
        return;
    }

    if !clear_charged_projectiles_if_unchanged(living, &slot, &mut weapon) {
        return;
    }

    let target_entity = target.get_entity();
    let difficulty = world.level_info.load().difficulty as i32;
    let uncertainty = f64::from(14 - difficulty * 4);

    let max_angle = crate::enchantment::EnchantmentHelper::process_projectile_spread(&weapon, 0.0);
    let angle_step = if charged_projectiles.len() <= 1 {
        0.0
    } else {
        2.0 * max_angle / (charged_projectiles.len() as f32 - 1.0)
    };
    let angle_offset =
        ((charged_projectiles.len().saturating_sub(1)) % 2) as f32 * angle_step / 2.0;
    let mut direction = 1.0f32;
    let mut expected_weapon = weapon.clone();

    for (i, projectile) in charged_projectiles.iter().enumerate() {
        if projectile.is_empty() {
            continue;
        }
        let angle = angle_offset + direction * (i.div_ceil(2) as f32) * angle_step;
        direction = -direction;

        let spawned = create_mob_crossbow_projectile(
            &world,
            entity,
            target_entity,
            &weapon,
            projectile,
            angle,
            power,
            uncertainty,
        );
        world.play_sound_fine(
            Sound::ItemCrossbowShoot,
            mob.sound_source(),
            &mob_pos,
            1.0,
            shot_sound_pitch(&entity.random, i),
        );
        if !world.spawn_entity(spawned) {
            if !living.damage_equipped_item_matching(&world, &slot, &mut expected_weapon, 0) {
                break;
            }
            continue;
        }

        // Vanilla `ProjectileWeaponItem.shoot`: apply durability after each spawned projectile
        // only if the expected crossbow is still equipped, and abort on swap or break.
        let durability_use = durability_use(projectile);
        if !living.damage_equipped_item_matching(
            &world,
            &slot,
            &mut expected_weapon,
            durability_use,
        ) {
            break;
        }
    }

    if let Some(crossbow_mob) = mob.as_crossbow_attack_mob() {
        crossbow_mob.on_crossbow_attack_performed();
    }
}

#[expect(clippy::too_many_arguments)]
pub fn create_mob_crossbow_projectile(
    world: &Arc<crate::world::World>,
    shooter: &crate::entity::Entity,
    target: &crate::entity::Entity,
    weapon: &ItemStack,
    projectile: &ItemStack,
    angle: f32,
    power: f32,
    uncertainty: f64,
) -> Arc<dyn EntityBase> {
    let mob_pos = shooter.pos.load();
    let target_pos = target.pos.load();
    let dx = target_pos.x - mob_pos.x;
    let dz = target_pos.z - mob_pos.z;
    let horizontal_distance = dx.hypot(dz);
    let target_y = target_pos.y + f64::from(target.entity_dimension.load().height) / 3.0;

    if projectile.item.id == Item::FIREWORK_ROCKET.id {
        let spawn_y = shooter.get_eye_y() - f64::from(0.15f32);
        let rocket_entity = crate::entity::Entity::new(
            world.clone(),
            Vector3::new(mob_pos.x, spawn_y, mob_pos.z),
            &puffkin_data::entity::EntityType::FIREWORK_ROCKET,
        );
        let rocket =
            crate::entity::projectile::firework_rocket::FireworkRocketEntity::new_shot_at_angle(
                rocket_entity,
                shooter,
                projectile.copy_with_count(1),
            );
        let dy = target_y - spawn_y + horizontal_distance * 0.2;
        let shot = shot_vector_with_angle(Vector3::new(dx, dy, dz), angle);
        rocket
            .entity
            .set_velocity(shot.x, shot.y, shot.z, f64::from(power), uncertainty);
        Arc::new(rocket)
    } else {
        let arrow = ProjectileWeaponItem::create_projectile(
            world.clone(),
            shooter,
            weapon,
            projectile,
            false,
            false,
        );
        // Mob-shot arrows are non-collectible by survival players (vanilla `Pickup.DISALLOWED`).
        if arrow.pickup.load() == crate::entity::projectile::arrow::ArrowPickup::Allowed {
            arrow
                .pickup
                .store(crate::entity::projectile::arrow::ArrowPickup::Disallowed);
        }
        let dy = target_y - arrow.entity.pos.load().y + horizontal_distance * 0.2;
        let shot = shot_vector_with_angle(Vector3::new(dx, dy, dz), angle);
        arrow.set_velocity(shot.x, shot.y, shot.z, f64::from(power), uncertainty);
        Arc::new(arrow)
    }
}

#[must_use]
pub fn shot_vector_with_angle(original: Vector3<f64>, angle_degrees: f32) -> Vector3<f64> {
    let view = original.normalize();
    if angle_degrees == 0.0 {
        return view;
    }
    let mut perp = view.cross(&Vector3::new(0.0, 1.0, 0.0));
    if perp.length_squared() <= 1.0e-7 {
        perp = view.cross(&Vector3::new(1.0, 0.0, 0.0));
    }
    perp = perp.normalize();
    let rot_axis = rotate_around_axis(view, perp, std::f64::consts::FRAC_PI_2);
    rotate_around_axis(view, rot_axis, f64::from(angle_degrees).to_radians())
}

#[must_use]
pub fn rotate_around_axis(v: Vector3<f64>, axis: Vector3<f64>, radians: f64) -> Vector3<f64> {
    let axis = axis.normalize();
    let (sin, cos) = radians.sin_cos();
    let dot = axis.dot(&v);
    let cross = axis.cross(&v);
    Vector3::new(
        v.x * cos + cross.x * sin + axis.x * dot * (1.0 - cos),
        v.y * cos + cross.y * sin + axis.y * dot * (1.0 - cos),
        v.z * cos + cross.z * sin + axis.z * dot * (1.0 - cos),
    )
}

#[must_use]
pub fn is_charged(stack: &ItemStack) -> bool {
    stack
        .get_data_component::<ChargedProjectilesImpl>()
        .is_some_and(|charged| !charged.projectiles.is_empty())
}

#[must_use]
pub fn quick_charge_level(stack: &ItemStack) -> i32 {
    stack
        .get_data_component::<EnchantmentsImpl>()
        .and_then(|enchantments| {
            enchantments
                .enchantment
                .iter()
                .find(|(e, _)| **e == puffkin_data::Enchantment::QUICK_CHARGE)
                .map(|(_, level)| *level)
        })
        .unwrap_or(0)
}

pub fn try_load_projectiles(player: &Player, hand: Hand, stack: &mut ItemStack) -> bool {
    let arrow_slot = player.find_crossbow_projectile();
    let is_creative = player.gamemode.load() == GameMode::Creative;
    let projectile = match arrow_slot {
        Some(slot) => player.inventory().get_slot(slot),
        None if is_creative => ItemStack::new(1, &Item::ARROW),
        None => return false,
    };

    let Some(used_ammo) = load_projectiles_into_stack(stack, &projectile, is_creative) else {
        return false;
    };
    player.inventory().set_stack_in_hand(hand, stack.clone());

    if let Some(slot) = arrow_slot
        && used_ammo
    {
        player.consume_arrow(slot);
    }

    true
}
