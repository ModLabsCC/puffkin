//! Warden rules that shriekers and poses use.

use std::sync::atomic::Ordering;

use puffkin_data::{effect::StatusEffect, entity::EntityPose, potion::Effect};
use puffkin_protocol::bedrock::client::set_actor_data::{
    MetadataValue, SyncedActorDataList, entity_data_flag as flag, entity_data_key as key,
};
use puffkin_util::math::vector3::Vector3;

use crate::entity::{Entity, EntityBase, effect::add_effect_to_players_around};
use crate::world::World;

pub const DARKNESS_DISPLAY_LIMIT: i32 = 200;

pub const DARKNESS_DURATION: i32 = 260;

pub fn apply_darkness_around(
    world: &World,
    position: Vector3<f64>,
    source: Option<&dyn EntityBase>,
    radius: f64,
) {
    let darkness = Effect {
        effect_type: &StatusEffect::DARKNESS,
        duration: DARKNESS_DURATION,
        amplifier: 0,
        ambient: false,
        show_particles: false,
        show_icon: false,
        blend: false,
    };
    add_effect_to_players_around(
        world,
        source,
        position,
        radius,
        &darkness,
        DARKNESS_DISPLAY_LIMIT,
    );
}

pub fn set_bedrock_pose(entity: &Entity, pose: EntityPose, data: &mut SyncedActorDataList) {
    const fn mask(flag: u32) -> i64 {
        1 << (flag - 64)
    }
    const POSES: i64 =
        mask(flag::EMERGING) | mask(flag::DIGGING) | mask(flag::SNIFFING) | mask(flag::ROARING);
    let value = match pose {
        EntityPose::Emerging => mask(flag::EMERGING),
        EntityPose::Digging => mask(flag::DIGGING),
        EntityPose::Sniffing => mask(flag::SNIFFING),
        EntityPose::Roaring => mask(flag::ROARING),
        _ => 0,
    };
    let previous = entity
        .bedrock_flags_two
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |flags| {
            Some((flags & !POSES) | value)
        })
        .unwrap_or_else(|old| old);
    data.set(
        key::FLAGS_TWO,
        MetadataValue::Int64((previous & !POSES) | value),
    );
}
