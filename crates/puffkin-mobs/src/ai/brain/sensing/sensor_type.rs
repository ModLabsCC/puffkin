//! Vanilla `SensorType`: every kind of sensor a brain can have.

use crate::ai::brain::sensing::{
    adult, armadillo_scare_detected, axolotl_attackables, breeze_attackables, dummy::DummySensor,
    frog_attackables, golem, hoglin_specific, hurt_by::HurtBySensor, is_in_water, nearest_bed,
    nearest_items, nearest_living_entities::NearestLivingEntitySensor,
    nearest_players::PlayerSensor, piglin_specific, secondary_pois, tempting, villager_babies,
    villager_hostiles, warden_entity,
};
use puffkin_core::entity::ai::brain::sensing::SensorType;

pub const DUMMY: SensorType = SensorType::new("minecraft:dummy", || Box::new(DummySensor));
pub const NEAREST_LIVING_ENTITIES: SensorType =
    SensorType::new("minecraft:nearest_living_entities", || {
        Box::new(NearestLivingEntitySensor)
    });
pub const NEAREST_PLAYERS: SensorType =
    SensorType::new("minecraft:nearest_players", || Box::new(PlayerSensor));
pub const HURT_BY: SensorType = SensorType::new("minecraft:hurt_by", || Box::new(HurtBySensor));
pub const NEAREST_ITEMS: SensorType = SensorType::new("minecraft:nearest_items", || {
    Box::new(nearest_items::NearestItemSensor)
});
pub const FOOD_TEMPTATIONS: SensorType = SensorType::new("minecraft:food_temptations", || {
    Box::new(tempting::TemptingSensor::for_animal())
});
pub const FROG_TEMPTATIONS: SensorType = SensorType::new("minecraft:frog_temptations", || {
    Box::new(tempting::TemptingSensor::for_frog())
});
pub const NAUTILUS_TEMPTATIONS: SensorType =
    SensorType::new("minecraft:nautilus_temptations", || {
        Box::new(tempting::TemptingSensor::for_nautilus())
    });
pub const FROG_ATTACKABLES: SensorType = SensorType::new("minecraft:frog_attackables", || {
    Box::new(frog_attackables::FrogAttackablesSensor)
});
pub const IS_IN_WATER: SensorType = SensorType::new("minecraft:is_in_water", || {
    Box::new(is_in_water::IsInWaterSensor)
});
pub const NEAREST_ADULT: SensorType =
    SensorType::new("minecraft:nearest_adult", || Box::new(adult::AdultSensor));
pub const NEAREST_ADULT_ANY_TYPE: SensorType =
    SensorType::new("minecraft:nearest_adult_any_type", || {
        Box::new(adult::AdultSensorAnyType)
    });
pub const NEAREST_BED: SensorType = SensorType::new("minecraft:nearest_bed", || {
    Box::<nearest_bed::NearestBedSensor>::default()
});
pub const VILLAGER_BABIES: SensorType = SensorType::new("minecraft:villager_babies", || {
    Box::new(villager_babies::VillagerBabiesSensor)
});
pub const VILLAGER_HOSTILES: SensorType = SensorType::new("minecraft:villager_hostiles", || {
    Box::new(villager_hostiles::VillagerHostilesSensor)
});
pub const SECONDARY_POIS: SensorType =
    SensorType::with_scan_rate("minecraft:secondary_pois", 40, || {
        Box::new(secondary_pois::SecondaryPoiSensor)
    });
pub const GOLEM_DETECTED: SensorType =
    SensorType::with_scan_rate("minecraft:golem_detected", 200, || {
        Box::new(golem::GolemSensor)
    });
pub const AXOLOTL_ATTACKABLES: SensorType =
    SensorType::new("minecraft:axolotl_attackables", || {
        Box::new(axolotl_attackables::AxolotlAttackablesSensor)
    });
pub const ARMADILLO_SCARE_DETECTED: SensorType =
    SensorType::with_scan_rate("minecraft:armadillo_scare_detected", 5, || {
        Box::new(armadillo_scare_detected::ArmadilloScareDetectedSensor)
    });
pub const PIGLIN_SPECIFIC: SensorType = SensorType::new("minecraft:piglin_specific_sensor", || {
    Box::new(piglin_specific::PiglinSpecificSensor)
});
pub const PIGLIN_BRUTE_SPECIFIC: SensorType =
    SensorType::new("minecraft:piglin_brute_specific_sensor", || {
        Box::new(piglin_specific::PiglinBruteSpecificSensor)
    });
pub const HOGLIN_SPECIFIC: SensorType = SensorType::new("minecraft:hoglin_specific_sensor", || {
    Box::new(hoglin_specific::HoglinSpecificSensor)
});
pub const BREEZE_ATTACK_ENTITY: SensorType =
    SensorType::new("minecraft:breeze_attack_entity_sensor", || {
        Box::new(breeze_attackables::BreezeAttackEntitySensor)
    });
pub const WARDEN_ENTITY: SensorType = SensorType::new("minecraft:warden_entity_sensor", || {
    Box::new(warden_entity::WardenEntitySensor)
});
