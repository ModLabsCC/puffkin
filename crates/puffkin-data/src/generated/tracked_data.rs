/* This file is generated. Do not edit manually. */
use crate::meta_data_type::MetaDataType;
use puffkin_util::version::JavaMinecraftVersion;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TrackedId(pub u8);
impl TrackedId {
    #[must_use]
    pub const fn get(&self, _version: &JavaMinecraftVersion) -> u8 {
        self.0
    }
}
impl From<TrackedId> for u8 {
    fn from(id: TrackedId) -> u8 {
        id.0
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TrackedData {
    pub id: TrackedId,
    pub r#type: MetaDataType,
}
impl TrackedData {
    #[must_use]
    pub const fn new(id: TrackedId, r#type: MetaDataType) -> Self {
        Self { id, r#type }
    }
    #[must_use]
    pub const fn get(&self, _version: &JavaMinecraftVersion) -> u8 {
        self.id.0
    }
}
pub mod abstract_arrow {
    pub use super::abstract_hurting_projectile::*;
    use super::*;
    pub const ID_FLAGS: TrackedData = TrackedData {
        id: TrackedId(8u8),
        r#type: MetaDataType::BYTE,
    };
    pub const IN_GROUND: TrackedData = TrackedData {
        id: TrackedId(10u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const PIERCE_LEVEL: TrackedData = TrackedData {
        id: TrackedId(9u8),
        r#type: MetaDataType::BYTE,
    };
}
pub mod abstract_boat {
    pub use super::spruce_boat::*;
    use super::*;
}
pub mod abstract_chest_boat {
    pub use super::spruce_chest_boat::*;
    use super::*;
}
pub mod abstract_chested_horse {
    pub use super::donkey::*;
    use super::*;
}
pub mod abstract_cow {
    pub use super::ageable_mob::*;
    use super::*;
}
pub mod abstract_cube_mob {
    pub use super::magma_cube::*;
    use super::*;
}
pub mod abstract_fish {
    pub use super::cod::*;
    use super::*;
}
pub mod abstract_golem {
    pub use super::water_animal::*;
    use super::*;
}
pub mod abstract_horse {
    pub use super::zombie_horse::*;
    use super::*;
}
pub mod abstract_hurting_projectile {
    pub use super::leash_fence_knot_entity::*;
    use super::*;
}
pub mod abstract_illager {
    pub use super::vindicator::*;
    use super::*;
}
pub mod abstract_minecart {
    pub use super::spawner_minecart::*;
    use super::*;
}
pub mod abstract_minecart_container {
    pub use super::abstract_minecart::*;
    use super::*;
}
pub mod abstract_nautilus {
    pub use super::nautilus::*;
    use super::*;
}
pub mod abstract_piglin {
    pub use super::piglin_brute::*;
    use super::*;
}
pub mod abstract_schooling_fish {
    pub use super::abstract_fish::*;
    use super::*;
}
pub mod abstract_skeleton {
    pub use super::ambient_creature::*;
    use super::*;
}
pub mod abstract_thrown_potion {
    pub use super::thrown_splash_potion::*;
    use super::*;
}
pub mod abstract_villager {
    pub use super::wandering_trader::*;
    use super::*;
}
pub mod abstract_wind_charge {
    pub use super::breeze_wind_charge::*;
    use super::*;
}
pub mod acacia_boat {
    pub use super::chest_raft::*;
    use super::*;
}
pub mod acacia_chest_boat {
    pub use super::birch_chest_boat::*;
    use super::*;
}
pub mod ageable_mob {
    pub use super::animal::*;
    use super::*;
}
pub mod ageable_water_creature {
    pub use super::abstract_cow::*;
    use super::*;
}
pub mod allay {
    pub use super::patrolling_monster::*;
    use super::*;
    pub const CAN_DUPLICATE: TrackedData = DATA_CAN_DUPLICATE;
    pub const DANCING: TrackedData = DATA_DANCING;
    pub const DATA_CAN_DUPLICATE: TrackedData = TrackedData {
        id: TrackedId(17u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const DATA_DANCING: TrackedData = TrackedData {
        id: TrackedId(16u8),
        r#type: MetaDataType::BOOLEAN,
    };
}
pub mod ambient_creature {
    pub use super::wither_skeleton::*;
    use super::*;
}
pub mod animal {
    pub use super::squid::*;
    use super::*;
}
pub mod area_effect_cloud {
    pub use super::abstract_hurting_projectile::*;
    use super::*;
    pub const DATA_PARTICLE: TrackedData = TrackedData {
        id: TrackedId(10u8),
        r#type: MetaDataType::PARTICLE,
    };
    pub const DATA_RADIUS: TrackedData = TrackedData {
        id: TrackedId(8u8),
        r#type: MetaDataType::FLOAT,
    };
    pub const DATA_WAITING: TrackedData = TrackedData {
        id: TrackedId(9u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const PARTICLE: TrackedData = DATA_PARTICLE;
    pub const RADIUS: TrackedData = DATA_RADIUS;
    pub const WAITING: TrackedData = DATA_WAITING;
}
pub mod armadillo {
    pub use super::ageable_water_creature::*;
    use super::*;
    pub const ARMADILLO_STATE: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::ARMADILLO_STATE,
    };
}
pub mod armor_stand {
    pub use super::living_entity::*;
    use super::*;
    pub const BODY_POSE: TrackedData = DATA_BODY_POSE;
    pub const CLIENT_FLAGS: TrackedData = DATA_CLIENT_FLAGS;
    pub const DATA_BODY_POSE: TrackedData = TrackedData {
        id: TrackedId(17u8),
        r#type: MetaDataType::ROTATIONS,
    };
    pub const DATA_CLIENT_FLAGS: TrackedData = TrackedData {
        id: TrackedId(15u8),
        r#type: MetaDataType::BYTE,
    };
    pub const DATA_HEAD_POSE: TrackedData = TrackedData {
        id: TrackedId(16u8),
        r#type: MetaDataType::ROTATIONS,
    };
    pub const DATA_LEFT_ARM_POSE: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::ROTATIONS,
    };
    pub const DATA_LEFT_LEG_POSE: TrackedData = TrackedData {
        id: TrackedId(20u8),
        r#type: MetaDataType::ROTATIONS,
    };
    pub const DATA_RIGHT_ARM_POSE: TrackedData = TrackedData {
        id: TrackedId(19u8),
        r#type: MetaDataType::ROTATIONS,
    };
    pub const DATA_RIGHT_LEG_POSE: TrackedData = TrackedData {
        id: TrackedId(21u8),
        r#type: MetaDataType::ROTATIONS,
    };
    pub const HEAD_POSE: TrackedData = DATA_HEAD_POSE;
    pub const LEFT_ARM_POSE: TrackedData = DATA_LEFT_ARM_POSE;
    pub const LEFT_LEG_POSE: TrackedData = DATA_LEFT_LEG_POSE;
    pub const RIGHT_ARM_POSE: TrackedData = DATA_RIGHT_ARM_POSE;
    pub const RIGHT_LEG_POSE: TrackedData = DATA_RIGHT_LEG_POSE;
}
pub mod arrow {
    pub use super::spectral_arrow::*;
    use super::*;
    pub const ID_EFFECT_COLOR: TrackedData = TrackedData {
        id: TrackedId(11u8),
        r#type: MetaDataType::INT,
    };
}
pub mod avatar {
    pub use super::living_entity::*;
    use super::*;
    pub const DATA_PLAYER_MAIN_HAND: TrackedData = TrackedData {
        id: TrackedId(15u8),
        r#type: MetaDataType::HUMANOID_ARM,
    };
    pub const DATA_PLAYER_MODE_CUSTOMISATION: TrackedData = TrackedData {
        id: TrackedId(16u8),
        r#type: MetaDataType::BYTE,
    };
    pub const MAIN_ARM_ID: TrackedData = DATA_PLAYER_MAIN_HAND;
    pub const PLAYER_MAIN_HAND: TrackedData = DATA_PLAYER_MAIN_HAND;
    pub const PLAYER_MODE_CUSTOMISATION: TrackedData = DATA_PLAYER_MODE_CUSTOMISATION;
    pub const PLAYER_MODE_CUSTOMIZATION_ID: TrackedData = DATA_PLAYER_MODE_CUSTOMISATION;
}
pub mod axolotl {
    pub use super::ageable_water_creature::*;
    use super::*;
    pub const DATA_PLAYING_DEAD: TrackedData = TrackedData {
        id: TrackedId(19u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const DATA_VARIANT: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::INT,
    };
    pub const FROM_BUCKET: TrackedData = TrackedData {
        id: TrackedId(20u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const PLAYING_DEAD: TrackedData = DATA_PLAYING_DEAD;
    pub const VARIANT: TrackedData = DATA_VARIANT;
}
pub mod bamboo_chest_raft {
    pub use super::acacia_chest_boat::*;
    use super::*;
}
pub mod bamboo_raft {
    pub use super::acacia_boat::*;
    use super::*;
}
pub mod bat {
    pub use super::patrolling_monster::*;
    use super::*;
    pub const DATA_ID_FLAGS: TrackedData = TrackedData {
        id: TrackedId(16u8),
        r#type: MetaDataType::BYTE,
    };
    pub const ID_FLAGS: TrackedData = DATA_ID_FLAGS;
}
pub mod bee {
    pub use super::ageable_water_creature::*;
    use super::*;
    pub const ANGER_END_TIME: TrackedData = DATA_ANGER_END_TIME;
    pub const DATA_ANGER_END_TIME: TrackedData = TrackedData {
        id: TrackedId(19u8),
        r#type: MetaDataType::LONG,
    };
    pub const DATA_FLAGS: TrackedData = DATA_FLAGS_ID;
    pub const DATA_FLAGS_ID: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::BYTE,
    };
    pub const FLAGS: TrackedData = DATA_FLAGS_ID;
    pub const FLAGS_ID: TrackedData = DATA_FLAGS_ID;
    pub const TAMEABLE_FLAGS: TrackedData = DATA_FLAGS_ID;
}
pub mod birch_boat {
    pub use super::oak_boat::*;
    use super::*;
}
pub mod birch_chest_boat {
    pub use super::oak_chest_boat::*;
    use super::*;
}
pub mod blaze {
    pub use super::vex::*;
    use super::*;
}
pub mod block_attached_entity {
    pub use super::throwable_projectile::*;
    use super::*;
}
pub mod block_display {
    pub use super::display::*;
    use super::*;
    pub const BLOCK_STATE: TrackedData = DATA_BLOCK_STATE_ID;
    pub const BLOCK_STATE_ID: TrackedData = DATA_BLOCK_STATE_ID;
    pub const DATA_BLOCK_STATE: TrackedData = DATA_BLOCK_STATE_ID;
    pub const DATA_BLOCK_STATE_ID: TrackedData = TrackedData {
        id: TrackedId(23u8),
        r#type: MetaDataType::BLOCK_STATE,
    };
}
pub mod boat {
    pub use super::vehicle_entity::*;
    use super::*;
    pub const DATA_ID_BUBBLE_TIME: TrackedData = TrackedData {
        id: TrackedId(13u8),
        r#type: MetaDataType::INT,
    };
    pub const DATA_ID_PADDLE_LEFT: TrackedData = TrackedData {
        id: TrackedId(11u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const DATA_ID_PADDLE_RIGHT: TrackedData = TrackedData {
        id: TrackedId(12u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const ID_BUBBLE_TIME: TrackedData = DATA_ID_BUBBLE_TIME;
    pub const ID_PADDLE_LEFT: TrackedData = DATA_ID_PADDLE_LEFT;
    pub const ID_PADDLE_RIGHT: TrackedData = DATA_ID_PADDLE_RIGHT;
}
pub mod bogged {
    pub use super::patrolling_monster::*;
    use super::*;
    pub const DATA_SHEARED: TrackedData = TrackedData {
        id: TrackedId(16u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const SHEARED: TrackedData = DATA_SHEARED;
}
pub mod breeze {
    pub use super::stray::*;
    use super::*;
}
pub mod breeze_wind_charge {
    pub use super::dragon_fireball::*;
    use super::*;
}
pub mod camel {
    pub use super::skeleton_horse::*;
    use super::*;
    pub const DASH: TrackedData = TrackedData {
        id: TrackedId(19u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const LAST_POSE_CHANGE_TICK: TrackedData = TrackedData {
        id: TrackedId(20u8),
        r#type: MetaDataType::LONG,
    };
}
pub mod camel_husk {
    pub use super::camel::*;
    use super::*;
}
pub mod cat {
    pub use super::shoulder_riding_entity::*;
    use super::*;
    pub const CAT_COLLAR_COLOR: TrackedData = DATA_COLLAR_COLOR;
    pub const CAT_VARIANT: TrackedData = DATA_VARIANT_ID;
    pub const CAT_VARIANT_ID: TrackedData = DATA_VARIANT_ID;
    pub const COLLAR_COLOR: TrackedData = DATA_COLLAR_COLOR;
    pub const DATA_COLLAR_COLOR: TrackedData = TrackedData {
        id: TrackedId(23u8),
        r#type: MetaDataType::INT,
    };
    pub const DATA_SOUND_VARIANT: TrackedData = DATA_SOUND_VARIANT_ID;
    pub const DATA_SOUND_VARIANT_ID: TrackedData = TrackedData {
        id: TrackedId(24u8),
        r#type: MetaDataType::CAT_SOUND_VARIANT,
    };
    pub const DATA_VARIANT: TrackedData = DATA_VARIANT_ID;
    pub const DATA_VARIANT_ID: TrackedData = TrackedData {
        id: TrackedId(20u8),
        r#type: MetaDataType::CAT_VARIANT,
    };
    pub const HEAD_DOWN: TrackedData = RELAX_STATE_ONE;
    pub const IN_SLEEPING_POSE: TrackedData = IS_LYING;
    pub const IS_LYING: TrackedData = TrackedData {
        id: TrackedId(21u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const RELAX_STATE_ONE: TrackedData = TrackedData {
        id: TrackedId(22u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const SOUND_VARIANT: TrackedData = DATA_SOUND_VARIANT_ID;
    pub const SOUND_VARIANT_ID: TrackedData = DATA_SOUND_VARIANT_ID;
    pub const VARIANT: TrackedData = DATA_VARIANT_ID;
    pub const VARIANT_ID: TrackedData = DATA_VARIANT_ID;
}
pub mod cave_spider {
    pub use super::iron_golem::*;
    use super::*;
}
pub mod cherry_boat {
    pub use super::bamboo_raft::*;
    use super::*;
}
pub mod cherry_chest_boat {
    pub use super::bamboo_chest_raft::*;
    use super::*;
}
pub mod chest_boat {
    pub use super::birch_boat::*;
    use super::*;
}
pub mod chest_minecart {
    pub use super::tnt_minecart::*;
    use super::*;
}
pub mod chest_raft {
    pub use super::chest_boat::*;
    use super::*;
}
pub mod chicken {
    pub use super::ageable_water_creature::*;
    use super::*;
    pub const DATA_SOUND_VARIANT: TrackedData = DATA_SOUND_VARIANT_ID;
    pub const DATA_SOUND_VARIANT_ID: TrackedData = TrackedData {
        id: TrackedId(19u8),
        r#type: MetaDataType::CHICKEN_SOUND_VARIANT,
    };
    pub const DATA_VARIANT: TrackedData = DATA_VARIANT_ID;
    pub const DATA_VARIANT_ID: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::CHICKEN_VARIANT,
    };
    pub const SOUND_VARIANT: TrackedData = DATA_SOUND_VARIANT_ID;
    pub const SOUND_VARIANT_ID: TrackedData = DATA_SOUND_VARIANT_ID;
    pub const VARIANT: TrackedData = DATA_VARIANT_ID;
    pub const VARIANT_ID: TrackedData = DATA_VARIANT_ID;
}
pub mod cod {
    pub use super::patrolling_monster::*;
    use super::*;
    pub const FROM_BUCKET: TrackedData = TrackedData {
        id: TrackedId(16u8),
        r#type: MetaDataType::BOOLEAN,
    };
}
pub mod command_block_minecart {
    pub use super::abstract_minecart_container::*;
    use super::*;
    pub const DATA_ID_COMMAND_NAME: TrackedData = TrackedData {
        id: TrackedId(13u8),
        r#type: MetaDataType::STRING,
    };
    pub const DATA_ID_LAST_OUTPUT: TrackedData = TrackedData {
        id: TrackedId(14u8),
        r#type: MetaDataType::COMPONENT,
    };
    pub const ID_COMMAND_NAME: TrackedData = DATA_ID_COMMAND_NAME;
    pub const ID_LAST_OUTPUT: TrackedData = DATA_ID_LAST_OUTPUT;
}
pub mod copper_golem {
    pub use super::patrolling_monster::*;
    use super::*;
    pub const COPPER_GOLEM_STATE: TrackedData = TrackedData {
        id: TrackedId(17u8),
        r#type: MetaDataType::COPPER_GOLEM_STATE,
    };
    pub const DATA_WEATHER_STATE: TrackedData = TrackedData {
        id: TrackedId(16u8),
        r#type: MetaDataType::WEATHERING_COPPER_STATE,
    };
    pub const WEATHER_STATE: TrackedData = DATA_WEATHER_STATE;
}
pub mod cow {
    pub use super::ageable_water_creature::*;
    use super::*;
    pub const DATA_SOUND_VARIANT: TrackedData = DATA_SOUND_VARIANT_ID;
    pub const DATA_SOUND_VARIANT_ID: TrackedData = TrackedData {
        id: TrackedId(19u8),
        r#type: MetaDataType::COW_SOUND_VARIANT,
    };
    pub const DATA_VARIANT: TrackedData = DATA_VARIANT_ID;
    pub const DATA_VARIANT_ID: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::COW_VARIANT,
    };
    pub const SOUND_VARIANT: TrackedData = DATA_SOUND_VARIANT_ID;
    pub const SOUND_VARIANT_ID: TrackedData = DATA_SOUND_VARIANT_ID;
    pub const VARIANT: TrackedData = DATA_VARIANT_ID;
    pub const VARIANT_ID: TrackedData = DATA_VARIANT_ID;
}
pub mod creaking {
    pub use super::patrolling_monster::*;
    use super::*;
    pub const CAN_MOVE: TrackedData = TrackedData {
        id: TrackedId(16u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const HOME_POS: TrackedData = TrackedData {
        id: TrackedId(19u8),
        r#type: MetaDataType::OPTIONAL_BLOCK_POS,
    };
    pub const IS_ACTIVE: TrackedData = TrackedData {
        id: TrackedId(17u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const IS_TEARING_DOWN: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::BOOLEAN,
    };
}
pub mod creeper {
    pub use super::patrolling_monster::*;
    use super::*;
    pub const CHARGED: TrackedData = DATA_IS_POWERED;
    pub const DATA_IS_IGNITED: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const DATA_IS_POWERED: TrackedData = TrackedData {
        id: TrackedId(17u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const DATA_SWELL_DIR: TrackedData = TrackedData {
        id: TrackedId(16u8),
        r#type: MetaDataType::INT,
    };
    pub const FUSE_ID: TrackedData = DATA_SWELL_DIR;
    pub const IS_IGNITED: TrackedData = DATA_IS_IGNITED;
    pub const IS_POWERED: TrackedData = DATA_IS_POWERED;
    pub const SWELL_DIR: TrackedData = DATA_SWELL_DIR;
}
pub mod cushion {
    pub use super::abstract_hurting_projectile::*;
    use super::*;
    pub const COLOR: TrackedData = DATA_COLOR;
    pub const DATA_COLOR: TrackedData = TrackedData {
        id: TrackedId(8u8),
        r#type: MetaDataType::DYE_COLOR,
    };
}
pub mod dark_oak_boat {
    pub use super::abstract_boat::*;
    use super::*;
}
pub mod dark_oak_chest_boat {
    pub use super::abstract_chest_boat::*;
    use super::*;
}
pub mod display {
    pub use super::abstract_hurting_projectile::*;
    use super::*;
    pub const BILLBOARD: TrackedData = DATA_BILLBOARD_RENDER_CONSTRAINTS_ID;
    pub const BILLBOARD_RENDER_CONSTRAINTS: TrackedData = DATA_BILLBOARD_RENDER_CONSTRAINTS_ID;
    pub const BILLBOARD_RENDER_CONSTRAINTS_ID: TrackedData = DATA_BILLBOARD_RENDER_CONSTRAINTS_ID;
    pub const BRIGHTNESS: TrackedData = DATA_BRIGHTNESS_OVERRIDE_ID;
    pub const BRIGHTNESS_OVERRIDE: TrackedData = DATA_BRIGHTNESS_OVERRIDE_ID;
    pub const BRIGHTNESS_OVERRIDE_ID: TrackedData = DATA_BRIGHTNESS_OVERRIDE_ID;
    pub const DATA_BILLBOARD_RENDER_CONSTRAINTS: TrackedData = DATA_BILLBOARD_RENDER_CONSTRAINTS_ID;
    pub const DATA_BILLBOARD_RENDER_CONSTRAINTS_ID: TrackedData = TrackedData {
        id: TrackedId(15u8),
        r#type: MetaDataType::BYTE,
    };
    pub const DATA_BRIGHTNESS_OVERRIDE: TrackedData = DATA_BRIGHTNESS_OVERRIDE_ID;
    pub const DATA_BRIGHTNESS_OVERRIDE_ID: TrackedData = TrackedData {
        id: TrackedId(16u8),
        r#type: MetaDataType::INT,
    };
    pub const DATA_GLOW_COLOR_OVERRIDE: TrackedData = DATA_GLOW_COLOR_OVERRIDE_ID;
    pub const DATA_GLOW_COLOR_OVERRIDE_ID: TrackedData = TrackedData {
        id: TrackedId(22u8),
        r#type: MetaDataType::INT,
    };
    pub const DATA_HEIGHT: TrackedData = DATA_HEIGHT_ID;
    pub const DATA_HEIGHT_ID: TrackedData = TrackedData {
        id: TrackedId(21u8),
        r#type: MetaDataType::FLOAT,
    };
    pub const DATA_LEFT_ROTATION: TrackedData = DATA_LEFT_ROTATION_ID;
    pub const DATA_LEFT_ROTATION_ID: TrackedData = TrackedData {
        id: TrackedId(13u8),
        r#type: MetaDataType::QUATERNION,
    };
    pub const DATA_POS_ROT_INTERPOLATION_DURATION: TrackedData =
        DATA_POS_ROT_INTERPOLATION_DURATION_ID;
    pub const DATA_POS_ROT_INTERPOLATION_DURATION_ID: TrackedData = TrackedData {
        id: TrackedId(10u8),
        r#type: MetaDataType::INT,
    };
    pub const DATA_RIGHT_ROTATION: TrackedData = DATA_RIGHT_ROTATION_ID;
    pub const DATA_RIGHT_ROTATION_ID: TrackedData = TrackedData {
        id: TrackedId(14u8),
        r#type: MetaDataType::QUATERNION,
    };
    pub const DATA_SCALE: TrackedData = DATA_SCALE_ID;
    pub const DATA_SCALE_ID: TrackedData = TrackedData {
        id: TrackedId(12u8),
        r#type: MetaDataType::VECTOR3,
    };
    pub const DATA_SHADOW_RADIUS: TrackedData = DATA_SHADOW_RADIUS_ID;
    pub const DATA_SHADOW_RADIUS_ID: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::FLOAT,
    };
    pub const DATA_SHADOW_STRENGTH: TrackedData = DATA_SHADOW_STRENGTH_ID;
    pub const DATA_SHADOW_STRENGTH_ID: TrackedData = TrackedData {
        id: TrackedId(19u8),
        r#type: MetaDataType::FLOAT,
    };
    pub const DATA_TRANSFORMATION_INTERPOLATION_DURATION: TrackedData =
        DATA_TRANSFORMATION_INTERPOLATION_DURATION_ID;
    pub const DATA_TRANSFORMATION_INTERPOLATION_DURATION_ID: TrackedData = TrackedData {
        id: TrackedId(9u8),
        r#type: MetaDataType::INT,
    };
    pub const DATA_TRANSFORMATION_INTERPOLATION_START_DELTA_TICKS: TrackedData =
        DATA_TRANSFORMATION_INTERPOLATION_START_DELTA_TICKS_ID;
    pub const DATA_TRANSFORMATION_INTERPOLATION_START_DELTA_TICKS_ID: TrackedData = TrackedData {
        id: TrackedId(8u8),
        r#type: MetaDataType::INT,
    };
    pub const DATA_TRANSLATION: TrackedData = DATA_TRANSLATION_ID;
    pub const DATA_TRANSLATION_ID: TrackedData = TrackedData {
        id: TrackedId(11u8),
        r#type: MetaDataType::VECTOR3,
    };
    pub const DATA_VIEW_RANGE: TrackedData = DATA_VIEW_RANGE_ID;
    pub const DATA_VIEW_RANGE_ID: TrackedData = TrackedData {
        id: TrackedId(17u8),
        r#type: MetaDataType::FLOAT,
    };
    pub const DATA_WIDTH: TrackedData = DATA_WIDTH_ID;
    pub const DATA_WIDTH_ID: TrackedData = TrackedData {
        id: TrackedId(20u8),
        r#type: MetaDataType::FLOAT,
    };
    pub const GLOW_COLOR_OVERRIDE: TrackedData = DATA_GLOW_COLOR_OVERRIDE_ID;
    pub const GLOW_COLOR_OVERRIDE_ID: TrackedData = DATA_GLOW_COLOR_OVERRIDE_ID;
    pub const HEIGHT: TrackedData = DATA_HEIGHT_ID;
    pub const HEIGHT_ID: TrackedData = DATA_HEIGHT_ID;
    pub const INTERPOLATION_DURATION: TrackedData = DATA_TRANSFORMATION_INTERPOLATION_DURATION_ID;
    pub const LEFT_ROTATION: TrackedData = DATA_LEFT_ROTATION_ID;
    pub const LEFT_ROTATION_ID: TrackedData = DATA_LEFT_ROTATION_ID;
    pub const POS_ROT_INTERPOLATION_DURATION: TrackedData = DATA_POS_ROT_INTERPOLATION_DURATION_ID;
    pub const POS_ROT_INTERPOLATION_DURATION_ID: TrackedData =
        DATA_POS_ROT_INTERPOLATION_DURATION_ID;
    pub const RIGHT_ROTATION: TrackedData = DATA_RIGHT_ROTATION_ID;
    pub const RIGHT_ROTATION_ID: TrackedData = DATA_RIGHT_ROTATION_ID;
    pub const SCALE: TrackedData = DATA_SCALE_ID;
    pub const SCALE_ID: TrackedData = DATA_SCALE_ID;
    pub const SHADOW_RADIUS: TrackedData = DATA_SHADOW_RADIUS_ID;
    pub const SHADOW_RADIUS_ID: TrackedData = DATA_SHADOW_RADIUS_ID;
    pub const SHADOW_STRENGTH: TrackedData = DATA_SHADOW_STRENGTH_ID;
    pub const SHADOW_STRENGTH_ID: TrackedData = DATA_SHADOW_STRENGTH_ID;
    pub const START_INTERPOLATION: TrackedData =
        DATA_TRANSFORMATION_INTERPOLATION_START_DELTA_TICKS_ID;
    pub const TELEPORT_DURATION: TrackedData = DATA_POS_ROT_INTERPOLATION_DURATION_ID;
    pub const TRANSFORMATION_INTERPOLATION_DURATION: TrackedData =
        DATA_TRANSFORMATION_INTERPOLATION_DURATION_ID;
    pub const TRANSFORMATION_INTERPOLATION_DURATION_ID: TrackedData =
        DATA_TRANSFORMATION_INTERPOLATION_DURATION_ID;
    pub const TRANSFORMATION_INTERPOLATION_START_DELTA_TICKS: TrackedData =
        DATA_TRANSFORMATION_INTERPOLATION_START_DELTA_TICKS_ID;
    pub const TRANSFORMATION_INTERPOLATION_START_DELTA_TICKS_ID: TrackedData =
        DATA_TRANSFORMATION_INTERPOLATION_START_DELTA_TICKS_ID;
    pub const TRANSLATION: TrackedData = DATA_TRANSLATION_ID;
    pub const TRANSLATION_ID: TrackedData = DATA_TRANSLATION_ID;
    pub const VIEW_RANGE: TrackedData = DATA_VIEW_RANGE_ID;
    pub const VIEW_RANGE_ID: TrackedData = DATA_VIEW_RANGE_ID;
    pub const WIDTH: TrackedData = DATA_WIDTH_ID;
    pub const WIDTH_ID: TrackedData = DATA_WIDTH_ID;
}
pub mod dolphin {
    pub use super::ageable_water_creature::*;
    use super::*;
    pub const GOT_FISH: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const MOISTNESS_LEVEL: TrackedData = TrackedData {
        id: TrackedId(19u8),
        r#type: MetaDataType::INT,
    };
}
pub mod donkey {
    pub use super::mule::*;
    use super::*;
}
pub mod dragon_fireball {
    pub use super::shulker_bullet::*;
    use super::*;
}
pub mod drowned {
    pub use super::zombie::*;
    use super::*;
}
pub mod egg {
    pub use super::abstract_hurting_projectile::*;
    use super::*;
    pub const DATA_ITEM_STACK: TrackedData = TrackedData {
        id: TrackedId(8u8),
        r#type: MetaDataType::ITEM_STACK,
    };
    pub const ITEM_STACK: TrackedData = DATA_ITEM_STACK;
}
pub mod elder_guardian {
    pub use super::guardian::*;
    use super::*;
}
pub mod end_crystal {
    pub use super::abstract_hurting_projectile::*;
    use super::*;
    pub const BEAM_TARGET: TrackedData = DATA_BEAM_TARGET;
    pub const DATA_BEAM_TARGET: TrackedData = TrackedData {
        id: TrackedId(8u8),
        r#type: MetaDataType::OPTIONAL_BLOCK_POS,
    };
    pub const DATA_SHOW_BOTTOM: TrackedData = TrackedData {
        id: TrackedId(9u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const SHOW_BOTTOM: TrackedData = DATA_SHOW_BOTTOM;
}
pub mod ender_dragon {
    pub use super::patrolling_monster::*;
    use super::*;
    pub const DATA_PHASE: TrackedData = TrackedData {
        id: TrackedId(16u8),
        r#type: MetaDataType::INT,
    };
    pub const PHASE: TrackedData = DATA_PHASE;
}
pub mod ender_pearl {
    pub use super::thrown_egg::*;
    use super::*;
}
pub mod enderman {
    pub use super::patrolling_monster::*;
    use super::*;
    pub const CARRY_STATE: TrackedData = DATA_CARRY_STATE;
    pub const CREEPY: TrackedData = DATA_CREEPY;
    pub const DATA_CARRY_STATE: TrackedData = TrackedData {
        id: TrackedId(16u8),
        r#type: MetaDataType::OPTIONAL_BLOCK_STATE,
    };
    pub const DATA_CREEPY: TrackedData = TrackedData {
        id: TrackedId(17u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const DATA_STARED_AT: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const STARED_AT: TrackedData = DATA_STARED_AT;
}
pub mod endermite {
    pub use super::parched::*;
    use super::*;
}
pub mod entity {
    use super::*;
    pub const AIR: TrackedData = DATA_AIR_SUPPLY_ID;
    pub const AIR_SUPPLY: TrackedData = DATA_AIR_SUPPLY_ID;
    pub const AIR_SUPPLY_ID: TrackedData = DATA_AIR_SUPPLY_ID;
    pub const CUSTOM_NAME: TrackedData = DATA_CUSTOM_NAME;
    pub const CUSTOM_NAME_VISIBLE: TrackedData = DATA_CUSTOM_NAME_VISIBLE;
    pub const DATA_AIR_SUPPLY: TrackedData = DATA_AIR_SUPPLY_ID;
    pub const DATA_AIR_SUPPLY_ID: TrackedData = TrackedData {
        id: TrackedId(1u8),
        r#type: MetaDataType::INT,
    };
    pub const DATA_CUSTOM_NAME: TrackedData = TrackedData {
        id: TrackedId(2u8),
        r#type: MetaDataType::OPTIONAL_COMPONENT,
    };
    pub const DATA_CUSTOM_NAME_VISIBLE: TrackedData = TrackedData {
        id: TrackedId(3u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const DATA_NO_GRAVITY: TrackedData = TrackedData {
        id: TrackedId(5u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const DATA_POSE: TrackedData = TrackedData {
        id: TrackedId(6u8),
        r#type: MetaDataType::POSE,
    };
    pub const DATA_SHARED_FLAGS: TrackedData = DATA_SHARED_FLAGS_ID;
    pub const DATA_SHARED_FLAGS_ID: TrackedData = TrackedData {
        id: TrackedId(0u8),
        r#type: MetaDataType::BYTE,
    };
    pub const DATA_SILENT: TrackedData = TrackedData {
        id: TrackedId(4u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const DATA_TICKS_FROZEN: TrackedData = TrackedData {
        id: TrackedId(7u8),
        r#type: MetaDataType::INT,
    };
    pub const FROZEN_TICKS: TrackedData = DATA_TICKS_FROZEN;
    pub const NO_GRAVITY: TrackedData = DATA_NO_GRAVITY;
    pub const POSE: TrackedData = DATA_POSE;
    pub const SHARED_FLAGS: TrackedData = DATA_SHARED_FLAGS_ID;
    pub const SHARED_FLAGS_ID: TrackedData = DATA_SHARED_FLAGS_ID;
    pub const SILENT: TrackedData = DATA_SILENT;
    pub const TICKS_FROZEN: TrackedData = DATA_TICKS_FROZEN;
}
pub mod evoker {
    pub use super::abstract_illager::*;
    use super::*;
    pub const DATA_SPELL_CASTING: TrackedData = DATA_SPELL_CASTING_ID;
    pub const DATA_SPELL_CASTING_ID: TrackedData = TrackedData {
        id: TrackedId(17u8),
        r#type: MetaDataType::BYTE,
    };
    pub const SPELL_CASTING: TrackedData = DATA_SPELL_CASTING_ID;
    pub const SPELL_CASTING_ID: TrackedData = DATA_SPELL_CASTING_ID;
}
pub mod evoker_fangs {
    pub use super::wind_charge::*;
    use super::*;
}
pub mod experience_bottle {
    pub use super::lingering_potion::*;
    use super::*;
}
pub mod experience_orb {
    pub use super::abstract_hurting_projectile::*;
    use super::*;
    pub const DATA_VALUE: TrackedData = TrackedData {
        id: TrackedId(8u8),
        r#type: MetaDataType::INT,
    };
    pub const VALUE: TrackedData = DATA_VALUE;
}
pub mod eye_of_ender {
    pub use super::ender_pearl::*;
    use super::*;
}
pub mod falling_block {
    pub use super::abstract_hurting_projectile::*;
    use super::*;
    pub const DATA_START_POS: TrackedData = TrackedData {
        id: TrackedId(8u8),
        r#type: MetaDataType::BLOCK_POS,
    };
    pub const START_POS: TrackedData = DATA_START_POS;
}
pub mod falling_block_entity {
    pub use super::falling_block::*;
    use super::*;
}
pub mod fireball {
    pub use super::egg::*;
    use super::*;
}
pub mod firework_rocket {
    pub use super::abstract_hurting_projectile::*;
    use super::*;
    pub const ATTACHED_TO_TARGET: TrackedData = DATA_ATTACHED_TO_TARGET;
    pub const DATA_ATTACHED_TO_TARGET: TrackedData = TrackedData {
        id: TrackedId(9u8),
        r#type: MetaDataType::OPTIONAL_UNSIGNED_INT,
    };
    pub const DATA_ID_FIREWORKS_ITEM: TrackedData = TrackedData {
        id: TrackedId(8u8),
        r#type: MetaDataType::ITEM_STACK,
    };
    pub const DATA_SHOT_AT_ANGLE: TrackedData = TrackedData {
        id: TrackedId(10u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const ID_FIREWORKS_ITEM: TrackedData = DATA_ID_FIREWORKS_ITEM;
    pub const SHOT_AT_ANGLE: TrackedData = DATA_SHOT_AT_ANGLE;
}
pub mod firework_rocket_entity {
    pub use super::firework_rocket::*;
    use super::*;
}
pub mod fishing_bobber {
    pub use super::fishing_hook::*;
    use super::*;
}
pub mod fishing_hook {
    pub use super::abstract_hurting_projectile::*;
    use super::*;
    pub const BITING: TrackedData = DATA_BITING;
    pub const DATA_BITING: TrackedData = TrackedData {
        id: TrackedId(9u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const DATA_HOOKED_ENTITY: TrackedData = TrackedData {
        id: TrackedId(8u8),
        r#type: MetaDataType::INT,
    };
    pub const HOOKED_ENTITY: TrackedData = DATA_HOOKED_ENTITY;
}
pub mod fox {
    pub use super::rabbit::*;
    use super::*;
    pub const DATA_FLAGS: TrackedData = DATA_FLAGS_ID;
    pub const DATA_FLAGS_ID: TrackedData = TrackedData {
        id: TrackedId(19u8),
        r#type: MetaDataType::BYTE,
    };
    pub const DATA_TRUSTED_ID_0: TrackedData = TrackedData {
        id: TrackedId(20u8),
        r#type: MetaDataType::OPTIONAL_LIVING_ENTITY_REFERENCE,
    };
    pub const DATA_TRUSTED_ID_1: TrackedData = TrackedData {
        id: TrackedId(21u8),
        r#type: MetaDataType::OPTIONAL_LIVING_ENTITY_REFERENCE,
    };
    pub const FLAGS: TrackedData = DATA_FLAGS_ID;
    pub const FLAGS_ID: TrackedData = DATA_FLAGS_ID;
    pub const TAMEABLE_FLAGS: TrackedData = DATA_FLAGS_ID;
    pub const TRUSTED_ID_0: TrackedData = DATA_TRUSTED_ID_0;
    pub const TRUSTED_ID_1: TrackedData = DATA_TRUSTED_ID_1;
}
pub mod frog {
    pub use super::ageable_water_creature::*;
    use super::*;
    pub const DATA_TONGUE_TARGET: TrackedData = DATA_TONGUE_TARGET_ID;
    pub const DATA_TONGUE_TARGET_ID: TrackedData = TrackedData {
        id: TrackedId(19u8),
        r#type: MetaDataType::OPTIONAL_UNSIGNED_INT,
    };
    pub const DATA_VARIANT: TrackedData = DATA_VARIANT_ID;
    pub const DATA_VARIANT_ID: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::FROG_VARIANT,
    };
    pub const TONGUE_TARGET: TrackedData = DATA_TONGUE_TARGET_ID;
    pub const TONGUE_TARGET_ID: TrackedData = DATA_TONGUE_TARGET_ID;
    pub const VARIANT: TrackedData = DATA_VARIANT_ID;
    pub const VARIANT_ID: TrackedData = DATA_VARIANT_ID;
}
pub mod frostbite {
    pub use super::drowned::*;
    use super::*;
}
pub mod furnace_minecart {
    pub use super::abstract_minecart_container::*;
    use super::*;
    pub const DATA_ID_FUEL: TrackedData = TrackedData {
        id: TrackedId(13u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const ID_FUEL: TrackedData = DATA_ID_FUEL;
}
pub mod ghast {
    pub use super::patrolling_monster::*;
    use super::*;
    pub const DATA_IS_CHARGING: TrackedData = TrackedData {
        id: TrackedId(16u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const IS_CHARGING: TrackedData = DATA_IS_CHARGING;
}
pub mod giant {
    pub use super::mob::*;
    use super::*;
}
pub mod glow_item_frame {
    pub use super::item_frame::*;
    use super::*;
}
pub mod glow_squid {
    pub use super::ageable_water_creature::*;
    use super::*;
    pub const DARK_TICKS_REMAINING: TrackedData = DATA_DARK_TICKS_REMAINING;
    pub const DATA_DARK_TICKS_REMAINING: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::INT,
    };
}
pub mod goat {
    pub use super::ageable_water_creature::*;
    use super::*;
    pub const DATA_HAS_LEFT_HORN: TrackedData = TrackedData {
        id: TrackedId(19u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const DATA_HAS_RIGHT_HORN: TrackedData = TrackedData {
        id: TrackedId(20u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const DATA_IS_SCREAMING_GOAT: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const HAS_LEFT_HORN: TrackedData = DATA_HAS_LEFT_HORN;
    pub const HAS_RIGHT_HORN: TrackedData = DATA_HAS_RIGHT_HORN;
    pub const IS_SCREAMING_GOAT: TrackedData = DATA_IS_SCREAMING_GOAT;
}
pub mod guardian {
    pub use super::patrolling_monster::*;
    use super::*;
    pub const DATA_ID_ATTACK_TARGET: TrackedData = TrackedData {
        id: TrackedId(17u8),
        r#type: MetaDataType::INT,
    };
    pub const DATA_ID_MOVING: TrackedData = TrackedData {
        id: TrackedId(16u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const ID_ATTACK_TARGET: TrackedData = DATA_ID_ATTACK_TARGET;
    pub const ID_MOVING: TrackedData = DATA_ID_MOVING;
}
pub mod hanging_entity {
    pub use super::abstract_hurting_projectile::*;
    use super::*;
    pub const DATA_DIRECTION: TrackedData = TrackedData {
        id: TrackedId(8u8),
        r#type: MetaDataType::DIRECTION,
    };
    pub const DIRECTION: TrackedData = DATA_DIRECTION;
}
pub mod happy_ghast {
    pub use super::ageable_water_creature::*;
    use super::*;
    pub const IS_LEASH_HOLDER: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const STAYS_STILL: TrackedData = TrackedData {
        id: TrackedId(19u8),
        r#type: MetaDataType::BOOLEAN,
    };
}
pub mod hoglin {
    pub use super::ageable_water_creature::*;
    use super::*;
    pub const DATA_IMMUNE_TO_ZOMBIFICATION: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const IMMUNE_TO_ZOMBIFICATION: TrackedData = DATA_IMMUNE_TO_ZOMBIFICATION;
}
pub mod hopper_minecart {
    pub use super::minecart_chest::*;
    use super::*;
}
pub mod horse {
    pub use super::skeleton_horse::*;
    use super::*;
    pub const DATA_ID_TYPE_VARIANT: TrackedData = TrackedData {
        id: TrackedId(19u8),
        r#type: MetaDataType::INT,
    };
    pub const ID_TYPE_VARIANT: TrackedData = DATA_ID_TYPE_VARIANT;
}
pub mod husk {
    pub use super::zoglin::*;
    use super::*;
    pub const DATA_DROWNED_CONVERSION: TrackedData = DATA_DROWNED_CONVERSION_ID;
    pub const DATA_DROWNED_CONVERSION_ID: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const DATA_FROSTBITE_CONVERSION: TrackedData = DATA_FROSTBITE_CONVERSION_ID;
    pub const DATA_FROSTBITE_CONVERSION_ID: TrackedData = TrackedData {
        id: TrackedId(19u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const DATA_SPECIAL_TYPE: TrackedData = DATA_SPECIAL_TYPE_ID;
    pub const DATA_SPECIAL_TYPE_ID: TrackedData = TrackedData {
        id: TrackedId(17u8),
        r#type: MetaDataType::INT,
    };
    pub const DROWNED_CONVERSION: TrackedData = DATA_DROWNED_CONVERSION_ID;
    pub const DROWNED_CONVERSION_ID: TrackedData = DATA_DROWNED_CONVERSION_ID;
    pub const FROSTBITE_CONVERSION: TrackedData = DATA_FROSTBITE_CONVERSION_ID;
    pub const FROSTBITE_CONVERSION_ID: TrackedData = DATA_FROSTBITE_CONVERSION_ID;
    pub const SPECIAL_TYPE: TrackedData = DATA_SPECIAL_TYPE_ID;
    pub const SPECIAL_TYPE_ID: TrackedData = DATA_SPECIAL_TYPE_ID;
}
pub mod ice_ball {
    pub use super::fireball::*;
    use super::*;
}
pub mod illusioner {
    pub use super::evoker::*;
    use super::*;
}
pub mod interaction {
    pub use super::abstract_hurting_projectile::*;
    use super::*;
    pub const DATA_HEIGHT: TrackedData = DATA_HEIGHT_ID;
    pub const DATA_HEIGHT_ID: TrackedData = TrackedData {
        id: TrackedId(9u8),
        r#type: MetaDataType::FLOAT,
    };
    pub const DATA_RESPONSE: TrackedData = DATA_RESPONSE_ID;
    pub const DATA_RESPONSE_ID: TrackedData = TrackedData {
        id: TrackedId(10u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const DATA_WIDTH: TrackedData = DATA_WIDTH_ID;
    pub const DATA_WIDTH_ID: TrackedData = TrackedData {
        id: TrackedId(8u8),
        r#type: MetaDataType::FLOAT,
    };
    pub const HEIGHT: TrackedData = DATA_HEIGHT_ID;
    pub const HEIGHT_ID: TrackedData = DATA_HEIGHT_ID;
    pub const RESPONSE: TrackedData = DATA_RESPONSE_ID;
    pub const RESPONSE_ID: TrackedData = DATA_RESPONSE_ID;
    pub const WIDTH: TrackedData = DATA_WIDTH_ID;
    pub const WIDTH_ID: TrackedData = DATA_WIDTH_ID;
}
pub mod iron_golem {
    pub use super::spider::*;
    use super::*;
}
pub mod item {
    pub use super::abstract_hurting_projectile::*;
    use super::*;
    pub const DATA_ITEM: TrackedData = TrackedData {
        id: TrackedId(8u8),
        r#type: MetaDataType::ITEM_STACK,
    };
    pub const ITEM: TrackedData = DATA_ITEM;
    pub const STACK: TrackedData = DATA_ITEM;
}
pub mod item_display {
    pub use super::display::*;
    use super::*;
    pub const DATA_ITEM_DISPLAY: TrackedData = DATA_ITEM_DISPLAY_ID;
    pub const DATA_ITEM_DISPLAY_ID: TrackedData = TrackedData {
        id: TrackedId(24u8),
        r#type: MetaDataType::BYTE,
    };
    pub const DATA_ITEM_STACK: TrackedData = DATA_ITEM_STACK_ID;
    pub const DATA_ITEM_STACK_ID: TrackedData = TrackedData {
        id: TrackedId(23u8),
        r#type: MetaDataType::ITEM_STACK,
    };
    pub const ITEM: TrackedData = DATA_ITEM_STACK_ID;
    pub const ITEM_DISPLAY: TrackedData = DATA_ITEM_DISPLAY_ID;
    pub const ITEM_DISPLAY_ID: TrackedData = DATA_ITEM_DISPLAY_ID;
    pub const ITEM_STACK: TrackedData = DATA_ITEM_STACK_ID;
    pub const ITEM_STACK_ID: TrackedData = DATA_ITEM_STACK_ID;
}
pub mod item_entity {
    pub use super::item::*;
    use super::*;
}
pub mod item_frame {
    pub use super::hanging_entity::*;
    use super::*;
    pub const DATA_ITEM: TrackedData = TrackedData {
        id: TrackedId(9u8),
        r#type: MetaDataType::ITEM_STACK,
    };
    pub const DATA_ROTATION: TrackedData = TrackedData {
        id: TrackedId(10u8),
        r#type: MetaDataType::INT,
    };
    pub const ITEM: TrackedData = DATA_ITEM;
    pub const ROTATION: TrackedData = DATA_ROTATION;
    pub const STACK: TrackedData = DATA_ITEM;
}
pub mod jungle_boat {
    pub use super::cherry_boat::*;
    use super::*;
}
pub mod jungle_chest_boat {
    pub use super::cherry_chest_boat::*;
    use super::*;
}
pub mod large_fireball {
    pub use super::splash_potion::*;
    use super::*;
}
pub mod leash_fence_knot_entity {
    pub use super::block_attached_entity::*;
    use super::*;
}
pub mod leash_knot {
    pub use super::marker::*;
    use super::*;
}
pub mod lightning_bolt {
    pub use super::evoker_fangs::*;
    use super::*;
}
pub mod lingering_potion {
    pub use super::small_fireball::*;
    use super::*;
}
pub mod living_entity {
    pub use super::abstract_hurting_projectile::*;
    use super::*;
    pub const ARROW_COUNT: TrackedData = DATA_ARROW_COUNT_ID;
    pub const ARROW_COUNT_ID: TrackedData = DATA_ARROW_COUNT_ID;
    pub const DATA_ARROW_COUNT: TrackedData = DATA_ARROW_COUNT_ID;
    pub const DATA_ARROW_COUNT_ID: TrackedData = TrackedData {
        id: TrackedId(12u8),
        r#type: MetaDataType::INT,
    };
    pub const DATA_EFFECT_AMBIENCE: TrackedData = DATA_EFFECT_AMBIENCE_ID;
    pub const DATA_EFFECT_AMBIENCE_ID: TrackedData = TrackedData {
        id: TrackedId(11u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const DATA_EFFECT_PARTICLES: TrackedData = TrackedData {
        id: TrackedId(10u8),
        r#type: MetaDataType::PARTICLES,
    };
    pub const DATA_HEALTH: TrackedData = DATA_HEALTH_ID;
    pub const DATA_HEALTH_ID: TrackedData = TrackedData {
        id: TrackedId(9u8),
        r#type: MetaDataType::FLOAT,
    };
    pub const DATA_LIVING_ENTITY_FLAGS: TrackedData = TrackedData {
        id: TrackedId(8u8),
        r#type: MetaDataType::BYTE,
    };
    pub const DATA_STINGER_COUNT: TrackedData = DATA_STINGER_COUNT_ID;
    pub const DATA_STINGER_COUNT_ID: TrackedData = TrackedData {
        id: TrackedId(13u8),
        r#type: MetaDataType::INT,
    };
    pub const EFFECT_AMBIENCE: TrackedData = DATA_EFFECT_AMBIENCE_ID;
    pub const EFFECT_AMBIENCE_ID: TrackedData = DATA_EFFECT_AMBIENCE_ID;
    pub const EFFECT_PARTICLES: TrackedData = DATA_EFFECT_PARTICLES;
    pub const HEALTH: TrackedData = DATA_HEALTH_ID;
    pub const HEALTH_ID: TrackedData = DATA_HEALTH_ID;
    pub const LIVING_ENTITY_FLAGS: TrackedData = DATA_LIVING_ENTITY_FLAGS;
    pub const LIVING_FLAGS: TrackedData = DATA_LIVING_ENTITY_FLAGS;
    pub const SLEEPING_POS: TrackedData = SLEEPING_POS_ID;
    pub const SLEEPING_POS_ID: TrackedData = TrackedData {
        id: TrackedId(14u8),
        r#type: MetaDataType::OPTIONAL_BLOCK_POS,
    };
    pub const STINGER_COUNT: TrackedData = DATA_STINGER_COUNT_ID;
    pub const STINGER_COUNT_ID: TrackedData = DATA_STINGER_COUNT_ID;
}
pub mod llama {
    pub use super::abstract_chested_horse::*;
    use super::*;
    pub const DATA_STRENGTH: TrackedData = DATA_STRENGTH_ID;
    pub const DATA_STRENGTH_ID: TrackedData = TrackedData {
        id: TrackedId(20u8),
        r#type: MetaDataType::INT,
    };
    pub const DATA_VARIANT: TrackedData = DATA_VARIANT_ID;
    pub const DATA_VARIANT_ID: TrackedData = TrackedData {
        id: TrackedId(21u8),
        r#type: MetaDataType::INT,
    };
    pub const STRENGTH: TrackedData = DATA_STRENGTH_ID;
    pub const STRENGTH_ID: TrackedData = DATA_STRENGTH_ID;
    pub const VARIANT: TrackedData = DATA_VARIANT_ID;
    pub const VARIANT_ID: TrackedData = DATA_VARIANT_ID;
}
pub mod llama_spit {
    pub use super::leash_knot::*;
    use super::*;
}
pub mod magma_cube {
    pub use super::slime::*;
    use super::*;
}
pub mod mangrove_boat {
    pub use super::dark_oak_boat::*;
    use super::*;
}
pub mod mangrove_chest_boat {
    pub use super::dark_oak_chest_boat::*;
    use super::*;
}
pub mod mannequin {
    pub use super::avatar::*;
    use super::*;
    pub const DATA_DESCRIPTION: TrackedData = TrackedData {
        id: TrackedId(19u8),
        r#type: MetaDataType::OPTIONAL_COMPONENT,
    };
    pub const DATA_IMMOVABLE: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const DATA_PROFILE: TrackedData = TrackedData {
        id: TrackedId(17u8),
        r#type: MetaDataType::RESOLVABLE_PROFILE,
    };
    pub const DESCRIPTION: TrackedData = DATA_DESCRIPTION;
    pub const IMMOVABLE: TrackedData = DATA_IMMOVABLE;
    pub const PROFILE: TrackedData = DATA_PROFILE;
}
pub mod marker {
    pub use super::entity::*;
    use super::*;
}
pub mod minecart {
    pub use super::vehicle_entity::*;
    use super::*;
    pub const DATA_ID_CUSTOM_DISPLAY_BLOCK: TrackedData = TrackedData {
        id: TrackedId(11u8),
        r#type: MetaDataType::OPTIONAL_BLOCK_STATE,
    };
    pub const DATA_ID_DISPLAY_OFFSET: TrackedData = TrackedData {
        id: TrackedId(12u8),
        r#type: MetaDataType::INT,
    };
    pub const ID_CUSTOM_DISPLAY_BLOCK: TrackedData = DATA_ID_CUSTOM_DISPLAY_BLOCK;
    pub const ID_DISPLAY_OFFSET: TrackedData = DATA_ID_DISPLAY_OFFSET;
}
pub mod minecart_chest {
    pub use super::chest_minecart::*;
    use super::*;
}
pub mod minecart_command_block {
    pub use super::command_block_minecart::*;
    use super::*;
}
pub mod minecart_furnace {
    pub use super::furnace_minecart::*;
    use super::*;
}
pub mod minecart_hopper {
    pub use super::hopper_minecart::*;
    use super::*;
}
pub mod minecart_spawner {
    pub use super::minecart_hopper::*;
    use super::*;
}
pub mod minecart_tnt {
    pub use super::minecart::*;
    use super::*;
}
pub mod mob {
    pub use super::living_entity::*;
    use super::*;
    pub const DATA_MOB_FLAGS: TrackedData = DATA_MOB_FLAGS_ID;
    pub const DATA_MOB_FLAGS_ID: TrackedData = TrackedData {
        id: TrackedId(15u8),
        r#type: MetaDataType::BYTE,
    };
    pub const MOB_FLAGS: TrackedData = DATA_MOB_FLAGS_ID;
    pub const MOB_FLAGS_ID: TrackedData = DATA_MOB_FLAGS_ID;
}
pub mod monster {
    pub use super::breeze::*;
    use super::*;
}
pub mod mooshroom {
    pub use super::ageable_water_creature::*;
    use super::*;
    pub const DATA_TYPE: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::INT,
    };
    pub const TYPE: TrackedData = DATA_TYPE;
}
pub mod mule {
    pub use super::skeleton_horse::*;
    use super::*;
    pub const DATA_ID_CHEST: TrackedData = TrackedData {
        id: TrackedId(19u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const ID_CHEST: TrackedData = DATA_ID_CHEST;
}
pub mod mushroom_cow {
    pub use super::mooshroom::*;
    use super::*;
}
pub mod nautilus {
    pub use super::shoulder_riding_entity::*;
    use super::*;
    pub const DASH: TrackedData = TrackedData {
        id: TrackedId(20u8),
        r#type: MetaDataType::BOOLEAN,
    };
}
pub mod oak_boat {
    pub use super::raft::*;
    use super::*;
}
pub mod oak_chest_boat {
    pub use super::pale_oak_boat::*;
    use super::*;
}
pub mod ocelot {
    pub use super::ageable_water_creature::*;
    use super::*;
    pub const DATA_TRUSTING: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const TRUSTING: TrackedData = DATA_TRUSTING;
}
pub mod ominous_item_spawner {
    pub use super::item_entity::*;
    use super::*;
}
pub mod painting {
    pub use super::hanging_entity::*;
    use super::*;
    pub const DATA_PAINTING_VARIANT: TrackedData = DATA_PAINTING_VARIANT_ID;
    pub const DATA_PAINTING_VARIANT_ID: TrackedData = TrackedData {
        id: TrackedId(9u8),
        r#type: MetaDataType::PAINTING_VARIANT,
    };
    pub const PAINTING_VARIANT: TrackedData = DATA_PAINTING_VARIANT_ID;
    pub const PAINTING_VARIANT_ID: TrackedData = DATA_PAINTING_VARIANT_ID;
}
pub mod pale_oak_boat {
    pub use super::mangrove_boat::*;
    use super::*;
}
pub mod pale_oak_chest_boat {
    pub use super::mangrove_chest_boat::*;
    use super::*;
}
pub mod panda {
    pub use super::abstract_villager::*;
    use super::*;
    pub const DATA_ID_FLAGS: TrackedData = TrackedData {
        id: TrackedId(23u8),
        r#type: MetaDataType::BYTE,
    };
    pub const EAT_COUNTER: TrackedData = TrackedData {
        id: TrackedId(20u8),
        r#type: MetaDataType::INT,
    };
    pub const HIDDEN_GENE: TrackedData = HIDDEN_GENE_ID;
    pub const HIDDEN_GENE_ID: TrackedData = TrackedData {
        id: TrackedId(22u8),
        r#type: MetaDataType::BYTE,
    };
    pub const ID_FLAGS: TrackedData = DATA_ID_FLAGS;
    pub const MAIN_GENE: TrackedData = MAIN_GENE_ID;
    pub const MAIN_GENE_ID: TrackedData = TrackedData {
        id: TrackedId(21u8),
        r#type: MetaDataType::BYTE,
    };
    pub const SNEEZE_COUNTER: TrackedData = TrackedData {
        id: TrackedId(19u8),
        r#type: MetaDataType::INT,
    };
}
pub mod parched {
    pub use super::monster::*;
    use super::*;
}
pub mod parrot {
    pub use super::shoulder_riding_entity::*;
    use super::*;
    pub const DATA_VARIANT: TrackedData = DATA_VARIANT_ID;
    pub const DATA_VARIANT_ID: TrackedData = TrackedData {
        id: TrackedId(20u8),
        r#type: MetaDataType::INT,
    };
    pub const VARIANT: TrackedData = DATA_VARIANT_ID;
    pub const VARIANT_ID: TrackedData = DATA_VARIANT_ID;
}
pub mod pathfinder_mob {
    pub use super::abstract_golem::*;
    use super::*;
}
pub mod patrolling_monster {
    pub use super::abstract_skeleton::*;
    use super::*;
}
pub mod phantom {
    pub use super::patrolling_monster::*;
    use super::*;
    pub const ID_SIZE: TrackedData = TrackedData {
        id: TrackedId(16u8),
        r#type: MetaDataType::INT,
    };
}
pub mod pig {
    pub use super::ageable_water_creature::*;
    use super::*;
    pub const BOOST_TIME: TrackedData = DATA_BOOST_TIME;
    pub const DATA_BOOST_TIME: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::INT,
    };
    pub const DATA_SOUND_VARIANT: TrackedData = DATA_SOUND_VARIANT_ID;
    pub const DATA_SOUND_VARIANT_ID: TrackedData = TrackedData {
        id: TrackedId(20u8),
        r#type: MetaDataType::PIG_SOUND_VARIANT,
    };
    pub const DATA_VARIANT: TrackedData = DATA_VARIANT_ID;
    pub const DATA_VARIANT_ID: TrackedData = TrackedData {
        id: TrackedId(19u8),
        r#type: MetaDataType::PIG_VARIANT,
    };
    pub const SOUND_VARIANT: TrackedData = DATA_SOUND_VARIANT_ID;
    pub const SOUND_VARIANT_ID: TrackedData = DATA_SOUND_VARIANT_ID;
    pub const VARIANT: TrackedData = DATA_VARIANT_ID;
    pub const VARIANT_ID: TrackedData = DATA_VARIANT_ID;
}
pub mod piglin {
    pub use super::abstract_piglin::*;
    use super::*;
    pub const BABY: TrackedData = DATA_BABY_ID;
    pub const BABY_ID: TrackedData = DATA_BABY_ID;
    pub const DATA_BABY: TrackedData = DATA_BABY_ID;
    pub const DATA_BABY_ID: TrackedData = TrackedData {
        id: TrackedId(17u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const DATA_IS_CHARGING_CROSSBOW: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const DATA_IS_DANCING: TrackedData = TrackedData {
        id: TrackedId(19u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const IS_CHARGING_CROSSBOW: TrackedData = DATA_IS_CHARGING_CROSSBOW;
    pub const IS_DANCING: TrackedData = DATA_IS_DANCING;
}
pub mod piglin_brute {
    pub use super::patrolling_monster::*;
    use super::*;
    pub const DATA_IMMUNE_TO_ZOMBIFICATION: TrackedData = TrackedData {
        id: TrackedId(16u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const IMMUNE_TO_ZOMBIFICATION: TrackedData = DATA_IMMUNE_TO_ZOMBIFICATION;
}
pub mod pillager {
    pub use super::abstract_illager::*;
    use super::*;
    pub const IS_CHARGING_CROSSBOW: TrackedData = TrackedData {
        id: TrackedId(17u8),
        r#type: MetaDataType::BOOLEAN,
    };
}
pub mod player {
    pub use super::avatar::*;
    use super::*;
    pub const ABSORPTION_AMOUNT: TrackedData = DATA_PLAYER_ABSORPTION_ID;
    pub const DATA_PLAYER_ABSORPTION: TrackedData = DATA_PLAYER_ABSORPTION_ID;
    pub const DATA_PLAYER_ABSORPTION_ID: TrackedData = TrackedData {
        id: TrackedId(17u8),
        r#type: MetaDataType::FLOAT,
    };
    pub const DATA_SCORE: TrackedData = DATA_SCORE_ID;
    pub const DATA_SCORE_ID: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::INT,
    };
    pub const DATA_SHOULDER_PARROT_LEFT: TrackedData = TrackedData {
        id: TrackedId(19u8),
        r#type: MetaDataType::OPTIONAL_UNSIGNED_INT,
    };
    pub const DATA_SHOULDER_PARROT_RIGHT: TrackedData = TrackedData {
        id: TrackedId(20u8),
        r#type: MetaDataType::OPTIONAL_UNSIGNED_INT,
    };
    pub const PLAYER_ABSORPTION: TrackedData = DATA_PLAYER_ABSORPTION_ID;
    pub const PLAYER_ABSORPTION_ID: TrackedData = DATA_PLAYER_ABSORPTION_ID;
    pub const SCORE: TrackedData = DATA_SCORE_ID;
    pub const SCORE_ID: TrackedData = DATA_SCORE_ID;
    pub const SHOULDER_PARROT_LEFT: TrackedData = DATA_SHOULDER_PARROT_LEFT;
    pub const SHOULDER_PARROT_RIGHT: TrackedData = DATA_SHOULDER_PARROT_RIGHT;
}
pub mod polar_bear {
    pub use super::ageable_water_creature::*;
    use super::*;
    pub const DATA_STANDING: TrackedData = DATA_STANDING_ID;
    pub const DATA_STANDING_ID: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const STANDING: TrackedData = DATA_STANDING_ID;
    pub const STANDING_ID: TrackedData = DATA_STANDING_ID;
}
pub mod poplar_boat {
    pub use super::jungle_boat::*;
    use super::*;
}
pub mod poplar_chest_boat {
    pub use super::jungle_chest_boat::*;
    use super::*;
}
pub mod primed_tnt {
    pub use super::tnt::*;
    use super::*;
}
pub mod projectile {
    pub use super::llama_spit::*;
    use super::*;
}
pub mod pufferfish {
    pub use super::abstract_schooling_fish::*;
    use super::*;
    pub const PUFF_STATE: TrackedData = TrackedData {
        id: TrackedId(17u8),
        r#type: MetaDataType::INT,
    };
}
pub mod rabbit {
    pub use super::ageable_water_creature::*;
    use super::*;
    pub const DATA_TYPE: TrackedData = DATA_TYPE_ID;
    pub const DATA_TYPE_ID: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::INT,
    };
    pub const TYPE: TrackedData = DATA_TYPE_ID;
    pub const TYPE_ID: TrackedData = DATA_TYPE_ID;
}
pub mod raft {
    pub use super::boat::*;
    use super::*;
}
pub mod raider {
    pub use super::patrolling_monster::*;
    use super::*;
    pub const IS_CELEBRATING: TrackedData = TrackedData {
        id: TrackedId(16u8),
        r#type: MetaDataType::BOOLEAN,
    };
}
pub mod ranged_zombie {
    pub use super::frostbite::*;
    use super::*;
}
pub mod ravager {
    pub use super::raider::*;
    use super::*;
}
pub mod salmon {
    pub use super::abstract_schooling_fish::*;
    use super::*;
    pub const DATA_TYPE: TrackedData = TrackedData {
        id: TrackedId(17u8),
        r#type: MetaDataType::INT,
    };
    pub const TYPE: TrackedData = DATA_TYPE;
}
pub mod sheep {
    pub use super::ageable_water_creature::*;
    use super::*;
    pub const DATA_WOOL: TrackedData = DATA_WOOL_ID;
    pub const DATA_WOOL_ID: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::BYTE,
    };
    pub const WOOL: TrackedData = DATA_WOOL_ID;
    pub const WOOL_ID: TrackedData = DATA_WOOL_ID;
}
pub mod shoulder_riding_entity {
    pub use super::tamable_animal::*;
    use super::*;
}
pub mod shulker {
    pub use super::patrolling_monster::*;
    use super::*;
    pub const ATTACH_FACE: TrackedData = DATA_ATTACH_FACE_ID;
    pub const ATTACH_FACE_ID: TrackedData = DATA_ATTACH_FACE_ID;
    pub const COLOR: TrackedData = DATA_COLOR_ID;
    pub const COLOR_ID: TrackedData = DATA_COLOR_ID;
    pub const DATA_ATTACH_FACE: TrackedData = DATA_ATTACH_FACE_ID;
    pub const DATA_ATTACH_FACE_ID: TrackedData = TrackedData {
        id: TrackedId(16u8),
        r#type: MetaDataType::DIRECTION,
    };
    pub const DATA_COLOR: TrackedData = DATA_COLOR_ID;
    pub const DATA_COLOR_ID: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::BYTE,
    };
    pub const DATA_PEEK: TrackedData = DATA_PEEK_ID;
    pub const DATA_PEEK_ID: TrackedData = TrackedData {
        id: TrackedId(17u8),
        r#type: MetaDataType::BYTE,
    };
    pub const PEEK: TrackedData = DATA_PEEK_ID;
    pub const PEEK_ID: TrackedData = DATA_PEEK_ID;
}
pub mod shulker_bullet {
    pub use super::lightning_bolt::*;
    use super::*;
}
pub mod silverfish {
    pub use super::endermite::*;
    use super::*;
}
pub mod skeleton {
    pub use super::patrolling_monster::*;
    use super::*;
    pub const DATA_STRAY_CONVERSION: TrackedData = DATA_STRAY_CONVERSION_ID;
    pub const DATA_STRAY_CONVERSION_ID: TrackedData = TrackedData {
        id: TrackedId(16u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const STRAY_CONVERSION: TrackedData = DATA_STRAY_CONVERSION_ID;
    pub const STRAY_CONVERSION_ID: TrackedData = DATA_STRAY_CONVERSION_ID;
}
pub mod skeleton_horse {
    pub use super::abstract_horse::*;
    use super::*;
}
pub mod slime {
    pub use super::ageable_water_creature::*;
    use super::*;
    pub const ID_SIZE: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::INT,
    };
}
pub mod small_fireball {
    pub use super::large_fireball::*;
    use super::*;
}
pub mod sniffer {
    pub use super::ageable_water_creature::*;
    use super::*;
    pub const DATA_DROP_SEED_AT_TICK: TrackedData = TrackedData {
        id: TrackedId(19u8),
        r#type: MetaDataType::INT,
    };
    pub const DATA_STATE: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::SNIFFER_STATE,
    };
    pub const DROP_SEED_AT_TICK: TrackedData = DATA_DROP_SEED_AT_TICK;
    pub const STATE: TrackedData = DATA_STATE;
}
pub mod snow_golem {
    pub use super::patrolling_monster::*;
    use super::*;
    pub const DATA_PUMPKIN: TrackedData = DATA_PUMPKIN_ID;
    pub const DATA_PUMPKIN_ID: TrackedData = TrackedData {
        id: TrackedId(16u8),
        r#type: MetaDataType::BYTE,
    };
    pub const PUMPKIN: TrackedData = DATA_PUMPKIN_ID;
    pub const PUMPKIN_ID: TrackedData = DATA_PUMPKIN_ID;
}
pub mod snowball {
    pub use super::ice_ball::*;
    use super::*;
}
pub mod spawner_minecart {
    pub use super::minecart_spawner::*;
    use super::*;
}
pub mod spectral_arrow {
    pub use super::abstract_arrow::*;
    use super::*;
}
pub mod spellcaster_illager {
    pub use super::illusioner::*;
    use super::*;
}
pub mod spider {
    pub use super::blaze::*;
    use super::*;
}
pub mod splash_potion {
    pub use super::eye_of_ender::*;
    use super::*;
}
pub mod spruce_boat {
    pub use super::poplar_boat::*;
    use super::*;
}
pub mod spruce_chest_boat {
    pub use super::poplar_chest_boat::*;
    use super::*;
}
pub mod squid {
    pub use super::zoglin::*;
    use super::*;
    pub const AGE_LOCKED: TrackedData = TrackedData {
        id: TrackedId(17u8),
        r#type: MetaDataType::BOOLEAN,
    };
}
pub mod stray {
    pub use super::giant::*;
    use super::*;
}
pub mod strider {
    pub use super::ageable_water_creature::*;
    use super::*;
    pub const BOOST_TIME: TrackedData = DATA_BOOST_TIME;
    pub const DATA_BOOST_TIME: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::INT,
    };
    pub const DATA_SUFFOCATING: TrackedData = TrackedData {
        id: TrackedId(19u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const SUFFOCATING: TrackedData = DATA_SUFFOCATING;
}
pub mod sulfur_cube {
    pub use super::abstract_cube_mob::*;
    use super::*;
    pub const FROM_BUCKET: TrackedData = TrackedData {
        id: TrackedId(20u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const MAX_FUSE: TrackedData = TrackedData {
        id: TrackedId(19u8),
        r#type: MetaDataType::INT,
    };
}
pub mod tadpole {
    pub use super::abstract_schooling_fish::*;
    use super::*;
    pub const AGE_LOCKED: TrackedData = TrackedData {
        id: TrackedId(17u8),
        r#type: MetaDataType::BOOLEAN,
    };
}
pub mod tamable_animal {
    pub use super::ageable_water_creature::*;
    use super::*;
    pub const DATA_FLAGS: TrackedData = DATA_FLAGS_ID;
    pub const DATA_FLAGS_ID: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::BYTE,
    };
    pub const DATA_OWNERUUID: TrackedData = DATA_OWNERUUID_ID;
    pub const DATA_OWNERUUID_ID: TrackedData = TrackedData {
        id: TrackedId(19u8),
        r#type: MetaDataType::OPTIONAL_LIVING_ENTITY_REFERENCE,
    };
    pub const FLAGS: TrackedData = DATA_FLAGS_ID;
    pub const FLAGS_ID: TrackedData = DATA_FLAGS_ID;
    pub const OWNERUUID: TrackedData = DATA_OWNERUUID_ID;
    pub const OWNERUUID_ID: TrackedData = DATA_OWNERUUID_ID;
    pub const OWNER_UUID: TrackedData = DATA_OWNERUUID_ID;
    pub const TAMEABLE_FLAGS: TrackedData = DATA_FLAGS_ID;
}
pub mod text_display {
    pub use super::display::*;
    use super::*;
    pub const BACKGROUND: TrackedData = DATA_BACKGROUND_COLOR_ID;
    pub const BACKGROUND_COLOR: TrackedData = DATA_BACKGROUND_COLOR_ID;
    pub const BACKGROUND_COLOR_ID: TrackedData = DATA_BACKGROUND_COLOR_ID;
    pub const DATA_BACKGROUND_COLOR: TrackedData = DATA_BACKGROUND_COLOR_ID;
    pub const DATA_BACKGROUND_COLOR_ID: TrackedData = TrackedData {
        id: TrackedId(25u8),
        r#type: MetaDataType::INT,
    };
    pub const DATA_LINE_WIDTH: TrackedData = DATA_LINE_WIDTH_ID;
    pub const DATA_LINE_WIDTH_ID: TrackedData = TrackedData {
        id: TrackedId(24u8),
        r#type: MetaDataType::INT,
    };
    pub const DATA_STYLE_FLAGS: TrackedData = DATA_STYLE_FLAGS_ID;
    pub const DATA_STYLE_FLAGS_ID: TrackedData = TrackedData {
        id: TrackedId(27u8),
        r#type: MetaDataType::BYTE,
    };
    pub const DATA_TEXT: TrackedData = DATA_TEXT_ID;
    pub const DATA_TEXT_ID: TrackedData = TrackedData {
        id: TrackedId(23u8),
        r#type: MetaDataType::COMPONENT,
    };
    pub const DATA_TEXT_OPACITY: TrackedData = DATA_TEXT_OPACITY_ID;
    pub const DATA_TEXT_OPACITY_ID: TrackedData = TrackedData {
        id: TrackedId(26u8),
        r#type: MetaDataType::BYTE,
    };
    pub const LINE_WIDTH: TrackedData = DATA_LINE_WIDTH_ID;
    pub const LINE_WIDTH_ID: TrackedData = DATA_LINE_WIDTH_ID;
    pub const STYLE_FLAGS: TrackedData = DATA_STYLE_FLAGS_ID;
    pub const STYLE_FLAGS_ID: TrackedData = DATA_STYLE_FLAGS_ID;
    pub const TEXT: TrackedData = DATA_TEXT_ID;
    pub const TEXT_DISPLAY_FLAGS: TrackedData = DATA_STYLE_FLAGS_ID;
    pub const TEXT_ID: TrackedData = DATA_TEXT_ID;
    pub const TEXT_OPACITY: TrackedData = DATA_TEXT_OPACITY_ID;
    pub const TEXT_OPACITY_ID: TrackedData = DATA_TEXT_OPACITY_ID;
}
pub mod throwable_ball_projectile {
    pub use super::thrown_experience_bottle::*;
    use super::*;
}
pub mod throwable_item_projectile {
    pub use super::throwable_ball_projectile::*;
    use super::*;
}
pub mod throwable_projectile {
    pub use super::abstract_wind_charge::*;
    use super::*;
}
pub mod thrown_egg {
    pub use super::snowball::*;
    use super::*;
}
pub mod thrown_enderpearl {
    pub use super::experience_bottle::*;
    use super::*;
}
pub mod thrown_experience_bottle {
    pub use super::thrown_lingering_potion::*;
    use super::*;
}
pub mod thrown_lingering_potion {
    pub use super::abstract_thrown_potion::*;
    use super::*;
}
pub mod thrown_splash_potion {
    pub use super::thrown_enderpearl::*;
    use super::*;
}
pub mod thrown_trident {
    pub use super::trident::*;
    use super::*;
}
pub mod tnt {
    pub use super::abstract_hurting_projectile::*;
    use super::*;
    pub const BLOCK_STATE: TrackedData = DATA_BLOCK_STATE_ID;
    pub const BLOCK_STATE_ID: TrackedData = DATA_BLOCK_STATE_ID;
    pub const DATA_BLOCK_STATE: TrackedData = DATA_BLOCK_STATE_ID;
    pub const DATA_BLOCK_STATE_ID: TrackedData = TrackedData {
        id: TrackedId(9u8),
        r#type: MetaDataType::BLOCK_STATE,
    };
    pub const DATA_FUSE: TrackedData = DATA_FUSE_ID;
    pub const DATA_FUSE_ID: TrackedData = TrackedData {
        id: TrackedId(8u8),
        r#type: MetaDataType::INT,
    };
    pub const FUSE: TrackedData = DATA_FUSE_ID;
    pub const FUSE_ID: TrackedData = DATA_FUSE_ID;
}
pub mod tnt_minecart {
    pub use super::minecart_tnt::*;
    use super::*;
}
pub mod trader_llama {
    pub use super::llama::*;
    use super::*;
}
pub mod trident {
    pub use super::spectral_arrow::*;
    use super::*;
    pub const ID_FOIL: TrackedData = TrackedData {
        id: TrackedId(12u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const ID_LOYALTY: TrackedData = TrackedData {
        id: TrackedId(11u8),
        r#type: MetaDataType::BYTE,
    };
}
pub mod tropical_fish {
    pub use super::abstract_schooling_fish::*;
    use super::*;
    pub const DATA_ID_TYPE_VARIANT: TrackedData = TrackedData {
        id: TrackedId(17u8),
        r#type: MetaDataType::INT,
    };
    pub const ID_TYPE_VARIANT: TrackedData = DATA_ID_TYPE_VARIANT;
}
pub mod turtle {
    pub use super::ageable_water_creature::*;
    use super::*;
    pub const HAS_EGG: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const LAYING_EGG: TrackedData = TrackedData {
        id: TrackedId(19u8),
        r#type: MetaDataType::BOOLEAN,
    };
}
pub mod vehicle_entity {
    pub use super::abstract_hurting_projectile::*;
    use super::*;
    pub const DAMAGE_WOBBLE_SIDE: TrackedData = DATA_ID_HURTDIR;
    pub const DAMAGE_WOBBLE_STRENGTH: TrackedData = DATA_ID_DAMAGE;
    pub const DAMAGE_WOBBLE_TICKS: TrackedData = DATA_ID_HURT;
    pub const DATA_ID_DAMAGE: TrackedData = TrackedData {
        id: TrackedId(10u8),
        r#type: MetaDataType::FLOAT,
    };
    pub const DATA_ID_HURT: TrackedData = TrackedData {
        id: TrackedId(8u8),
        r#type: MetaDataType::INT,
    };
    pub const DATA_ID_HURTDIR: TrackedData = TrackedData {
        id: TrackedId(9u8),
        r#type: MetaDataType::INT,
    };
    pub const ID_DAMAGE: TrackedData = DATA_ID_DAMAGE;
    pub const ID_HURT: TrackedData = DATA_ID_HURT;
    pub const ID_HURTDIR: TrackedData = DATA_ID_HURTDIR;
}
pub mod vex {
    pub use super::patrolling_monster::*;
    use super::*;
    pub const DATA_FLAGS: TrackedData = DATA_FLAGS_ID;
    pub const DATA_FLAGS_ID: TrackedData = TrackedData {
        id: TrackedId(16u8),
        r#type: MetaDataType::BYTE,
    };
    pub const FLAGS: TrackedData = DATA_FLAGS_ID;
    pub const FLAGS_ID: TrackedData = DATA_FLAGS_ID;
    pub const TAMEABLE_FLAGS: TrackedData = DATA_FLAGS_ID;
}
pub mod villager {
    pub use super::abstract_villager::*;
    use super::*;
    pub const DATA_VILLAGER_DATA: TrackedData = TrackedData {
        id: TrackedId(19u8),
        r#type: MetaDataType::VILLAGER_DATA,
    };
    pub const DATA_VILLAGER_DATA_FINALIZED: TrackedData = TrackedData {
        id: TrackedId(20u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const VILLAGER_DATA: TrackedData = DATA_VILLAGER_DATA;
    pub const VILLAGER_DATA_FINALIZED: TrackedData = DATA_VILLAGER_DATA_FINALIZED;
}
pub mod vindicator {
    pub use super::ravager::*;
    use super::*;
}
pub mod wandering_trader {
    pub use super::ageable_water_creature::*;
    use super::*;
    pub const DATA_UNHAPPY_COUNTER: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::INT,
    };
    pub const HEAD_ROLLING_TIME_LEFT: TrackedData = DATA_UNHAPPY_COUNTER;
    pub const UNHAPPY_COUNTER: TrackedData = DATA_UNHAPPY_COUNTER;
}
pub mod warden {
    pub use super::patrolling_monster::*;
    use super::*;
    pub const CLIENT_ANGER_LEVEL: TrackedData = TrackedData {
        id: TrackedId(16u8),
        r#type: MetaDataType::INT,
    };
}
pub mod water_animal {
    pub use super::silverfish::*;
    use super::*;
}
pub mod wind_charge {
    pub use super::projectile::*;
    use super::*;
}
pub mod witch {
    pub use super::abstract_illager::*;
    use super::*;
    pub const DATA_USING_ITEM: TrackedData = TrackedData {
        id: TrackedId(17u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const USING_ITEM: TrackedData = DATA_USING_ITEM;
}
pub mod wither {
    pub use super::patrolling_monster::*;
    use super::*;
    pub const DATA_ID_INV: TrackedData = TrackedData {
        id: TrackedId(19u8),
        r#type: MetaDataType::INT,
    };
    pub const DATA_TARGET_A: TrackedData = TrackedData {
        id: TrackedId(16u8),
        r#type: MetaDataType::INT,
    };
    pub const DATA_TARGET_B: TrackedData = TrackedData {
        id: TrackedId(17u8),
        r#type: MetaDataType::INT,
    };
    pub const DATA_TARGET_C: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::INT,
    };
    pub const ID_INV: TrackedData = DATA_ID_INV;
    pub const TARGET_A: TrackedData = DATA_TARGET_A;
    pub const TARGET_B: TrackedData = DATA_TARGET_B;
    pub const TARGET_C: TrackedData = DATA_TARGET_C;
}
pub mod wither_boss {
    pub use super::wither::*;
    use super::*;
}
pub mod wither_skeleton {
    pub use super::pathfinder_mob::*;
    use super::*;
}
pub mod wither_skull {
    pub use super::abstract_hurting_projectile::*;
    use super::*;
    pub const DANGEROUS: TrackedData = DATA_DANGEROUS;
    pub const DATA_DANGEROUS: TrackedData = TrackedData {
        id: TrackedId(8u8),
        r#type: MetaDataType::BOOLEAN,
    };
}
pub mod wolf {
    pub use super::shoulder_riding_entity::*;
    use super::*;
    pub const ANGER_END_TIME: TrackedData = DATA_ANGER_END_TIME;
    pub const COLLAR_COLOR: TrackedData = DATA_COLLAR_COLOR;
    pub const DATA_ANGER_END_TIME: TrackedData = TrackedData {
        id: TrackedId(22u8),
        r#type: MetaDataType::LONG,
    };
    pub const DATA_COLLAR_COLOR: TrackedData = TrackedData {
        id: TrackedId(21u8),
        r#type: MetaDataType::INT,
    };
    pub const DATA_INTERESTED: TrackedData = DATA_INTERESTED_ID;
    pub const DATA_INTERESTED_ID: TrackedData = TrackedData {
        id: TrackedId(20u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const DATA_SOUND_VARIANT: TrackedData = DATA_SOUND_VARIANT_ID;
    pub const DATA_SOUND_VARIANT_ID: TrackedData = TrackedData {
        id: TrackedId(24u8),
        r#type: MetaDataType::WOLF_SOUND_VARIANT,
    };
    pub const DATA_VARIANT: TrackedData = DATA_VARIANT_ID;
    pub const DATA_VARIANT_ID: TrackedData = TrackedData {
        id: TrackedId(23u8),
        r#type: MetaDataType::WOLF_VARIANT,
    };
    pub const INTERESTED: TrackedData = DATA_INTERESTED_ID;
    pub const INTERESTED_ID: TrackedData = DATA_INTERESTED_ID;
    pub const SOUND_VARIANT: TrackedData = DATA_SOUND_VARIANT_ID;
    pub const SOUND_VARIANT_ID: TrackedData = DATA_SOUND_VARIANT_ID;
    pub const VARIANT: TrackedData = DATA_VARIANT_ID;
    pub const VARIANT_ID: TrackedData = DATA_VARIANT_ID;
    pub const WOLF_COLLAR_COLOR: TrackedData = DATA_COLLAR_COLOR;
    pub const WOLF_VARIANT_ID: TrackedData = DATA_VARIANT_ID;
}
pub mod zoglin {
    pub use super::patrolling_monster::*;
    use super::*;
    pub const BABY: TrackedData = DATA_BABY_ID;
    pub const BABY_ID: TrackedData = DATA_BABY_ID;
    pub const DATA_BABY: TrackedData = DATA_BABY_ID;
    pub const DATA_BABY_ID: TrackedData = TrackedData {
        id: TrackedId(16u8),
        r#type: MetaDataType::BOOLEAN,
    };
}
pub mod zombie {
    pub use super::husk::*;
    use super::*;
}
pub mod zombie_horse {
    pub use super::ageable_water_creature::*;
    use super::*;
    pub const DATA_ID_FLAGS: TrackedData = TrackedData {
        id: TrackedId(18u8),
        r#type: MetaDataType::BYTE,
    };
    pub const ID_FLAGS: TrackedData = DATA_ID_FLAGS;
}
pub mod zombie_nautilus {
    pub use super::abstract_nautilus::*;
    use super::*;
    pub const DATA_VARIANT: TrackedData = DATA_VARIANT_ID;
    pub const DATA_VARIANT_ID: TrackedData = TrackedData {
        id: TrackedId(21u8),
        r#type: MetaDataType::ZOMBIE_NAUTILUS_VARIANT,
    };
    pub const VARIANT: TrackedData = DATA_VARIANT_ID;
    pub const VARIANT_ID: TrackedData = DATA_VARIANT_ID;
}
pub mod zombie_villager {
    pub use super::zombified_piglin::*;
    use super::*;
    pub const CONVERTING: TrackedData = DATA_CONVERTING_ID;
    pub const CONVERTING_ID: TrackedData = DATA_CONVERTING_ID;
    pub const DATA_CONVERTING: TrackedData = DATA_CONVERTING_ID;
    pub const DATA_CONVERTING_ID: TrackedData = TrackedData {
        id: TrackedId(20u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const DATA_VILLAGER_DATA: TrackedData = TrackedData {
        id: TrackedId(21u8),
        r#type: MetaDataType::VILLAGER_DATA,
    };
    pub const DATA_VILLAGER_DATA_FINALIZED: TrackedData = TrackedData {
        id: TrackedId(22u8),
        r#type: MetaDataType::BOOLEAN,
    };
    pub const VILLAGER_DATA: TrackedData = DATA_VILLAGER_DATA;
    pub const VILLAGER_DATA_FINALIZED: TrackedData = DATA_VILLAGER_DATA_FINALIZED;
}
pub mod zombified_piglin {
    pub use super::ranged_zombie::*;
    use super::*;
}
