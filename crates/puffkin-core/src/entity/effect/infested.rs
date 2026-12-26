use std::f32::consts::FRAC_PI_2;

use uuid::Uuid;

use puffkin_data::damage::DamageType;
use puffkin_data::entity::EntityType;
use puffkin_data::sound::{Sound, SoundCategory};
use puffkin_util::math::quaternion;
use puffkin_util::math::vector3::Vector3;

use crate::entity::effect::MobEffect;
use crate::entity::living::LivingEntity;
use crate::entity::r#type::from_type;

pub struct InfestedMobEffect;

impl MobEffect for InfestedMobEffect {
    fn on_mob_hurt(
        &self,
        living: &LivingEntity,
        _amplifier: u8,
        _damage_type: &DamageType,
        _damage_amount: f32,
    ) {
        // Wither, ender dragon and silverfish are immune
        if living.entity.entity_type == &EntityType::WITHER
            || living.entity.entity_type == &EntityType::ENDER_DRAGON
            || living.entity.entity_type == &EntityType::SILVERFISH
        {
            return;
        }

        let world = living.entity.world.load();
        let random = &living.entity.random;

        // 10% chance to spawn
        if random.next_f32() <= 0.1 {
            let count = random.next_inbetween_i32(1, 2);
            let bbox = living.entity.bounding_box.load();
            let center = Vector3::new(
                f64::midpoint(bbox.min.x, bbox.max.x),
                f64::midpoint(bbox.min.y, bbox.max.y),
                f64::midpoint(bbox.min.z, bbox.max.z),
            );

            let look = living.entity.rotation().to_f32_lossy() * 0.3;
            let look = Vector3::new(look.x, look.y * 1.5, look.z);

            for _ in 0..count {
                let random_angle = random.next_inbetween_f32(-FRAC_PI_2, FRAC_PI_2);

                let silver = from_type(&EntityType::SILVERFISH, center, &world, Uuid::new_v4());
                let silver_entity = silver.get_entity();
                silver_entity.set_pos(center);
                silver_entity.yaw.store(world.random().next_f32() * 360.0);
                silver_entity
                    .velocity
                    .store(quaternion::rotate_y(look, random_angle).to_f64());

                world.spawn_entity(silver);
            }

            world.play_sound(Sound::EntitySilverfishHurt, SoundCategory::Hostile, &center);
        }
    }
}
