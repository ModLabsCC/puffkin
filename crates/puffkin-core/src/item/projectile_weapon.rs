use std::sync::Arc;

use crate::enchantment::EnchantmentHelper;
use crate::entity::projectile::arrow::{ArrowEntity, ArrowPickup};
use crate::entity::{Entity, EntityBase};
use crate::world::World;
use crate::world::loot::LootContextParameters;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::sound::Sound;

/// Abstraction for projectile-firing weapons (Bow, Crossbow), matching vanilla `ProjectileWeaponItem`.
pub struct ProjectileWeaponItem;

impl ProjectileWeaponItem {
    pub const ARROW_SPEED_MULTIPLIER: f32 = 3.0;

    #[must_use]
    pub const fn is_arrow(item: &Item) -> bool {
        item.works_like(&Item::ARROW)
            || item.works_like(&Item::TIPPED_ARROW)
            || item.works_like(&Item::SPECTRAL_ARROW)
    }

    #[must_use]
    pub const fn is_arrow_or_firework(item: &Item) -> bool {
        Self::is_arrow(item) || item.works_like(&Item::FIREWORK_ROCKET)
    }

    /// Creates a projectile matching vanilla `ProjectileWeaponItem::createProjectile`.
    pub fn create_projectile(
        world: Arc<World>,
        shooter: &Entity,
        weapon: &ItemStack,
        projectile: &ItemStack,
        is_crit: bool,
        is_creative: bool,
    ) -> ArrowEntity {
        let arrow_entity = Entity::new(
            world,
            shooter.pos.load(),
            ArrowEntity::entity_type_for_item(projectile.item),
        );
        let pickup = if is_creative {
            ArrowPickup::CreativeOnly
        } else {
            ArrowPickup::Allowed
        };
        let arrow =
            ArrowEntity::new_shot_with_weapon(arrow_entity, shooter, projectile, weapon, pickup);
        if weapon.item.works_like(&Item::CROSSBOW) {
            arrow.set_sound_event(Sound::ItemCrossbowHit);
        }

        // Data-driven PROJECTILE_SPAWNED effects (e.g. Flame enchantment -> Ignite effect)
        arrow.apply_on_projectile_spawned(projectile);

        if is_crit {
            arrow.set_critical(true);
        }

        arrow
    }

    /// Draws ammo for projectile weapon matching vanilla `ProjectileWeaponItem::draw`.
    #[must_use]
    pub fn draw(
        shooter: &dyn EntityBase,
        weapon: &ItemStack,
        projectile: &ItemStack,
        is_creative: bool,
    ) -> Vec<ItemStack> {
        if projectile.item_count == 0 {
            return Vec::new();
        }

        let world = shooter.get_entity().world.load();
        let params = LootContextParameters::for_entity(&world, shooter);
        let num_projectiles = EnchantmentHelper::modify_value(weapon, 1.0, &params, |effects| {
            effects.projectile_count
        }) as usize;
        let mut drawn = Vec::with_capacity(num_projectiles);
        let projectile_copy = projectile.copy_with_count(1);

        for i in 0..num_projectiles {
            let drawn_stack = Self::use_ammo(
                &world,
                weapon,
                if i == 0 { projectile } else { &projectile_copy },
                is_creative,
                i > 0,
            );
            if drawn_stack.item_count > 0 {
                drawn.push(drawn_stack);
            }
        }

        drawn
    }

    /// Handles ammo usage logic matching vanilla `ProjectileWeaponItem::useAmmo`.
    #[must_use]
    pub fn use_ammo(
        world: &World,
        weapon: &ItemStack,
        projectile: &ItemStack,
        is_creative: bool,
        force_infinite: bool,
    ) -> ItemStack {
        let ammo_to_use = if force_infinite || is_creative {
            0
        } else {
            let params = LootContextParameters::for_item(world, projectile);
            EnchantmentHelper::modify_value(weapon, 1.0, &params, |effects| effects.ammo_use) as i32
        };

        if ammo_to_use > projectile.item_count as i32 {
            return ItemStack::EMPTY.clone();
        }

        let mut copy = projectile.copy_with_count(1);
        if ammo_to_use == 0 {
            copy.set_data_component(puffkin_data::data_component_impl::IntangibleProjectileImpl);
        }

        copy
    }

    /// How many degrees the outer projectiles of a shot are off its middle.
    #[must_use]
    pub fn spread(weapon: &ItemStack, shooter: &dyn EntityBase) -> f32 {
        let world = shooter.get_entity().world.load();
        let params = LootContextParameters::for_entity(&world, shooter);
        EnchantmentHelper::modify_value(weapon, 0.0, &params, |effects| effects.projectile_spread)
            .max(0.0)
    }

    /// Shoots projectiles matching vanilla `ProjectileWeaponItem::shoot`.
    #[allow(clippy::too_many_arguments)]
    pub fn shoot_projectiles(
        world: &Arc<World>,
        shooter: &Entity,
        weapon: &ItemStack,
        projectiles: &[ItemStack],
        power: f32,
        uncertainty: f32,
        is_crit: bool,
        is_creative: bool,
        shot_rotation: fn(f32, f32, f32) -> (f32, f32),
    ) {
        if projectiles.is_empty() {
            return;
        }

        let max_angle = Self::spread(weapon, shooter);
        let angle_step = if projectiles.len() == 1 {
            0.0
        } else {
            2.0 * max_angle / (projectiles.len() as f32 - 1.0)
        };
        let angle_offset = ((projectiles.len() - 1) % 2) as f32 * angle_step / 2.0;
        let mut direction = 1.0f32;

        let (yaw, pitch) = (shooter.yaw.load(), shooter.pitch.load());

        for (i, projectile) in projectiles.iter().enumerate() {
            if projectile.item_count == 0 {
                continue;
            }

            let angle = angle_offset + direction * (i.div_ceil(2) as f32) * angle_step;
            direction = -direction;
            let (shot_pitch, shot_yaw) = shot_rotation(pitch, yaw, angle);

            let arrow = Self::create_projectile(
                world.clone(),
                shooter,
                weapon,
                projectile,
                is_crit,
                is_creative,
            );
            arrow.shoot_from_rotation(shooter, shot_pitch, shot_yaw, 0.0, power, uncertainty);
            let arrow_arc: Arc<dyn EntityBase> = Arc::new(arrow);
            world.spawn_entity(arrow_arc);
        }
    }
}
