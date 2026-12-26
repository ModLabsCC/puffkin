use std::sync::Arc;

use puffkin_data::enchantment::LevelBasedValue;
use puffkin_util::math::quaternion::Quaternion;
use puffkin_util::math::vector3::Vector3;

use super::EnchantmentEntityEffectExt;
use crate::entity::Entity;
use crate::entity::player::Player;
use crate::world::World;

/// Enchantment entity effect that applies a velocity impulse to an entity.
#[derive(Clone, Debug, PartialEq)]
pub struct ApplyEntityImpulse {
    pub direction: Vector3<f64>,
    pub coordinate_scale: Vector3<f64>,
    pub magnitude: LevelBasedValue,
}

impl ApplyEntityImpulse {
    #[must_use]
    pub const fn new(
        direction: Vector3<f64>,
        coordinate_scale: Vector3<f64>,
        magnitude: LevelBasedValue,
    ) -> Self {
        Self {
            direction,
            coordinate_scale,
            magnitude,
        }
    }

    pub fn apply(
        &self,
        world: &Arc<World>,
        enchantment_level: i32,
        owner: Option<&Arc<Player>>,
        entity: Option<&Entity>,
    ) {
        let Some(entity) = entity else {
            return;
        };

        let look = Quaternion::from_rotation(entity.pitch.load(), entity.yaw.load());
        let local_dir = look.transform(self.direction);

        let scale = self.coordinate_scale;
        let mag = f64::from(self.magnitude.calculate(enchantment_level));

        let impulse = Vector3::new(
            local_dir.x * scale.x * mag,
            local_dir.y * scale.y * mag,
            local_dir.z * scale.z * mag,
        );

        // A player's goes through `PlayerVelocityEvent`
        entity.add_velocity(impulse);
        if let Some(owner) = owner
            && owner.entity_id() == entity.entity_id
        {
            owner.living_entity.apply_post_impulse_grace_time(10);
        } else if let Some(entity_base) = world.get_entity_by_id(entity.entity_id)
            && let Some(living) = entity_base.get_living_entity()
        {
            living.apply_post_impulse_grace_time(10);
        }
    }
}

impl EnchantmentEntityEffectExt for ApplyEntityImpulse {
    fn apply(
        &self,
        world: &Arc<World>,
        enchantment_level: i32,
        owner: Option<&Arc<Player>>,
        entity: Option<&Entity>,
        _position: Vector3<f64>,
    ) {
        self.apply(world, enchantment_level, owner, entity);
    }
}
