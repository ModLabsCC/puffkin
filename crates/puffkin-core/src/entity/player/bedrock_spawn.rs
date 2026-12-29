//! What Bedrock clients need to show a player, or anything that looks like one.

use puffkin_protocol::{
    bedrock::client::{
        CommandPermissionLevel, PlayerPermissionLevel, SerializedAbilitiesData,
        SerializedAbilitiesDataSerializedLayer, Skin,
        add_player::CAddPlayer,
        common::BuildPlatform,
        player_list::PlayerListEntry,
        set_actor_data::{MetadataValue, PropertySyncData, entity_data_key},
    },
    bedrock::network_item::NetworkItemStackDescriptor,
    codec::{var_long::VarLong, var_ulong::VarULong},
};
use puffkin_util::{GameMode, math::vector2::Vector2};

use crate::entity::Entity;

/// The tab list entry, which carries the skin and so has to come before the player itself.
pub fn list_entry(
    entity: &Entity,
    username: String,
    skin: Skin,
    is_sub_client: bool,
) -> PlayerListEntry {
    PlayerListEntry {
        uuid: entity.entity_uuid,
        entity_unique_id: VarLong(i64::from(entity.entity_id)),
        username,
        xuid: String::new(),
        platform_chat_id: String::new(),
        build_platform: BuildPlatform::Unknown,
        skin,
        is_teacher: false,
        is_host: false,
        is_sub_client,
        player_color: [0; 4],
    }
}

pub fn add_player(
    entity: &Entity,
    player_name: String,
    carried_item: NetworkItemStackDescriptor,
    game_mode: GameMode,
    shows_name: bool,
) -> CAddPlayer {
    let entity_id = i64::from(entity.entity_id);
    let mut entity_data = entity.bedrock_metadata();
    entity_data.set(
        entity_data_key::ALWAYS_SHOW_NAME_TAG,
        MetadataValue::Byte(i8::from(shows_name)),
    );
    CAddPlayer {
        uuid: entity.entity_uuid,
        player_name,
        target_runtime_id: VarULong(entity_id as u64),
        platform_chat_id: String::new(),
        position: entity.pos.load().to_f32_lossy(),
        velocity: entity.velocity.load().to_f32_lossy(),
        rotation: Vector2::new(entity.pitch.load(), entity.yaw.load()),
        y_head_rotation: entity.head_yaw.load(),
        carried_item,
        player_game_type: game_mode.into(),
        entity_data,
        synced_properties: PropertySyncData::default(),
        abilities_data: SerializedAbilitiesData {
            target_player_raw_id: entity_id,
            player_permissions: PlayerPermissionLevel::Visitor,
            command_permissions: CommandPermissionLevel::Any,
            layers: vec![SerializedAbilitiesDataSerializedLayer {
                serialized_layer: 0,
                abilities_set: 0,
                ability_value: 0,
                fly_speed: 0.05,
                vertical_fly_speed: 0.05,
                walk_speed: 0.1,
            }],
        },
        actor_links: entity.bedrock_actor_links(),
        passenger_of_block: None,
        device_id: String::new(),
        build_platform: BuildPlatform::Unknown,
    }
}
