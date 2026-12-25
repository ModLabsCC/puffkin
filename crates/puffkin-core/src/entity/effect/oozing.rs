use uuid::Uuid;

use puffkin_data::damage::DamageType;
use puffkin_data::entity::EntityType;
use puffkin_util::math::vector3::Vector3;

use crate::entity::effect::MobEffect;
use crate::entity::living::LivingEntity;
use crate::entity::mob::slime::SlimeEntity;
use crate::entity::r#type::from_type;

const SPAWNED_COUNT: i64 = 2;

pub struct OozingMobEffect;

impl MobEffect for OozingMobEffect {
    fn on_mob_death(&self, living: &LivingEntity, _amplifier: u8, _damage_type: &DamageType) {
        // Slimes are immune
        if living.entity.entity_type == &EntityType::SLIME {
            return;
        }

        let world = living.entity.world.load();
        let pos = living.entity.pos.load();
        let spawn_pos = Vector3::new(pos.x, pos.y + 0.5, pos.z);

        // Vanilla `numberOfSlimesToSpawn`.
        let max_cramming = world.level_info.load().game_rules.max_entity_cramming;
        let count = if max_cramming < 1 {
            SPAWNED_COUNT
        } else {
            let nearby_slimes = world
                .get_entities_of_type_at_box(
                    &living.entity.bounding_box.load().expand_all(2.0),
                    |entity_type| entity_type == &EntityType::SLIME,
                )
                .len() as i64;
            (max_cramming - nearby_slimes).clamp(0, SPAWNED_COUNT)
        };

        // Slimes of size 2 (medium slimes)
        for _ in 0..count {
            let entity_arc = from_type(&EntityType::SLIME, spawn_pos, &world, Uuid::new_v4());
            let entity = entity_arc.get_entity();

            if let Some(slime) = entity_arc.cast_any().downcast_ref::<SlimeEntity>() {
                slime.set_size(2, true);
            }

            entity.set_pos(spawn_pos);
            entity.yaw.store(world.random().next_f32() * 360.0);
            entity.pitch.store(0.0);

            world.spawn_entity(entity_arc);
        }
    }
}
