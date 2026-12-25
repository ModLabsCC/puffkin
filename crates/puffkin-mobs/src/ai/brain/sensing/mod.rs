//! What mobs with a brain notice.

pub mod adult;
pub mod armadillo_scare_detected;
pub mod axolotl_attackables;
mod breeze_attackables;
pub mod dummy;
pub mod frog_attackables;
pub mod golem;
pub mod hoglin_specific;
pub mod hurt_by;
pub mod is_in_water;
pub mod nearest_bed;
pub mod nearest_items;
pub mod nearest_living_entities;
pub mod nearest_players;
pub mod piglin_specific;
pub mod secondary_pois;
pub mod sensor_type;
pub mod tempting;
pub mod villager_babies;
pub mod villager_hostiles;
mod warden_entity;

pub use dummy::DummySensor;
pub use hurt_by::HurtBySensor;
pub use nearest_living_entities::NearestLivingEntitySensor;
pub use nearest_players::PlayerSensor;
