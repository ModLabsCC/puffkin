use crate::entity::projectile::owner::ProjectileOwner;
use std::sync::atomic::Ordering;

use puffkin_data::damage::DamageType;
use puffkin_util::math::vector3::Vector3;
use puffkin_util::math::{cos, sin};

use crate::{
    entity::{
        Entity, EntityBase,
        living::LivingEntity,
        projectile::{ProjectileHit, ThrownItemEntity},
    },
    server::Server,
};

pub const LLAMA_SPIT_GRAVITY: f64 = 0.06;

pub struct LlamaSpitEntity {
    pub thrown: ThrownItemEntity,
}

impl LlamaSpitEntity {
    #[must_use]
    pub const fn new(entity: Entity) -> Self {
        let thrown = ThrownItemEntity {
            entity,
            owner: ProjectileOwner::none(),
            gravity: LLAMA_SPIT_GRAVITY,
        };

        Self { thrown }
    }

    #[must_use]
    pub fn new_shot(entity: Entity, shooter: &Entity) -> Self {
        let owner_pos = shooter.pos.load();
        let body_yaw = shooter.body_yaw.load().to_radians();
        let offset = f64::from(shooter.entity_dimension.load().width + 1.0) * 0.5;
        let x = owner_pos.x - offset * f64::from(sin(body_yaw));
        let y = shooter.get_eye_y() - f64::from(0.1f32);
        let z = owner_pos.z + offset * f64::from(cos(body_yaw));
        entity.set_pos(Vector3::new(x, y, z));

        let thrown = ThrownItemEntity {
            entity,
            owner: ProjectileOwner::new(Some(shooter)),
            gravity: LLAMA_SPIT_GRAVITY,
        };

        Self { thrown }
    }
}

impl EntityBase for LlamaSpitEntity {
    fn get_projectile_owner(&self) -> Option<&ProjectileOwner> {
        Some(&self.thrown.owner)
    }

    fn tick(&self, caller: &dyn EntityBase, server: &Server) {
        if self.get_entity().touching_water.load(Ordering::Relaxed) {
            self.get_entity().remove();
            return;
        }
        self.thrown.process_tick(caller, server);
    }

    fn get_entity(&self) -> &Entity {
        self.thrown.get_entity()
    }

    fn get_living_entity(&self) -> Option<&LivingEntity> {
        None
    }

    fn cast_any(&self) -> &dyn std::any::Any {
        self
    }

    fn on_hit(&self, hit: ProjectileHit) {
        if let ProjectileHit::Entity {
            ref entity,
            hit_pos,
            ..
        } = hit
        {
            let world = self.get_entity().world.load();
            let owner = self.thrown.owner.get(&world);

            if entity.damage_with_context(
                entity.as_ref(),
                1.0,
                DamageType::SPIT,
                Some(hit_pos),
                Some(self),
                owner.as_deref(),
            ) {
                crate::enchantment::EnchantmentHelper::do_post_attack_effects(
                    entity.as_ref(),
                    owner.as_deref(),
                    Some(self),
                    DamageType::SPIT,
                );
            }
        }
    }
}
