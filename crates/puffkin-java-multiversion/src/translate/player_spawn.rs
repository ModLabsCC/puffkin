//! Player spawn info: play LOGIN, RESPAWN and `SET_DEFAULT_SPAWN_POSITION`.

use crate::legacy::LegacyWriteWith;
use puffkin_data::{dimension::Dimension, entity::EntityType};
use puffkin_protocol::{
    ServerPacket,
    java::client::play::{CLogin, CPlayerSpawnPosition, CRespawn, PlayerSpawnData},
    ser::{NetworkReadExt, NetworkReadSliceExt},
};
use puffkin_util::version::JavaMinecraftVersion;

use super::{dimension_type::legacy_id, known_entities::KnownEntities, registry};

/// The world a client is in.
pub struct CurrentWorld {
    pub dimension: Dimension,
    name: String,
}

impl Default for CurrentWorld {
    fn default() -> Self {
        Self {
            dimension: Dimension::OVERWORLD,
            name: String::new(),
        }
    }
}

impl CurrentWorld {
    fn enter(&mut self, spawn: &PlayerSpawnData) {
        self.dimension.clone_from(&spawn.dimension);
        spawn.world_name().clone_into(&mut self.name);
    }
}

/// LOGIN (play): game modes are var ints since 26.3, online mode added in 26.2.
pub fn login_from_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
    entities: &mut KnownEntities,
    world: &mut CurrentWorld,
) -> Option<Vec<u8>> {
    let entity_id = payload.get_i32_be().ok()?;
    // The own player never gets an ADD_ENTITY
    entities.clear();
    entities.insert(entity_id, EntityType::PLAYER.id);
    let is_hardcore = payload.get_bool().ok()?;
    let dimension_names = payload
        .get_list(|read| read.get_str().map(String::from))
        .ok()?;
    let max_players = payload.get_var_int().ok()?;
    let view_distance = payload.get_var_int().ok()?;
    let simulated_distance = payload.get_var_int().ok()?;
    let reduced_debug_info = payload.get_bool().ok()?;
    let enabled_respawn_screen = payload.get_bool().ok()?;
    let limited_crafting = payload.get_bool().ok()?;
    let spawn_data =
        PlayerSpawnData::read(&mut payload, &puffkin_data::packet::CURRENT_MC_VERSION).ok()?;
    world.enter(&spawn_data);
    let online_mode = payload.get_bool().ok()?;
    let enforce_secure_chat = payload.get_bool().ok()?;

    let packet = CLogin {
        entity_id,
        is_hardcore,
        dimension_names: &dimension_names,
        max_players,
        view_distance,
        simulated_distance,
        reduced_debug_info,
        enabled_respawn_screen,
        limited_crafting,
        spawn_data,
        online_mode,
        enforce_secure_chat,
    };
    let registry = registry::legacy_nbt(version, &packet.spawn_data.dimension);
    let mut out = Vec::new();
    packet
        .write_legacy_with(&mut out, &version, &registry)
        .ok()?;
    Some(out)
}

/// RESPAWN: same game mode change as LOGIN. Clients before 1.16 keep their level when the
/// dimension stays the same, so on the way to another world of it they visit another dimension.
pub fn respawns_from_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
    world: &mut CurrentWorld,
) -> Option<Vec<Vec<u8>>> {
    let packet = CRespawn::read(&mut payload, &puffkin_data::packet::CURRENT_MC_VERSION).ok()?;
    let spawn = &packet.player_spawn_info;
    let keeps_level = version < JavaMinecraftVersion::V_1_16
        && legacy_id(&spawn.dimension) == legacy_id(&world.dimension)
        && spawn.world_name() != world.name;
    world.enter(spawn);

    let respawn = |packet: &CRespawn| {
        let dimension = &packet.player_spawn_info.dimension;
        let registry = registry::legacy_nbt(version, dimension);
        let mut out = Vec::new();
        packet
            .write_legacy_with(&mut out, &version, &registry)
            .ok()?;
        Some(out)
    };
    let arrival = respawn(&packet)?;
    if !keeps_level {
        return Some(vec![arrival]);
    }
    let mut detour = packet;
    let dimension = &mut detour.player_spawn_info.dimension;
    *dimension = if legacy_id(dimension) == legacy_id(&Dimension::THE_NETHER) {
        Dimension::OVERWORLD
    } else {
        Dimension::THE_NETHER
    };
    Some(vec![respawn(&detour)?, arrival])
}

/// `SET_DEFAULT_SPAWN_POSITION`: dimension and pitch since 1.21.9, angle since 1.17, packed
/// position since 1.14 (`ViaBackwards`). Core's writer handles every older layout.
pub fn spawn_position_from_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<Vec<u8>> {
    let dimension = payload.get_str_borrowed().ok()?.to_string();
    let location = payload
        .get_block_pos(&puffkin_data::packet::CURRENT_MC_VERSION)
        .ok()?;
    let yaw = payload.get_f32_be().ok()?;
    let pitch = payload.get_f32_be().ok()?;
    super::legacy_bytes(
        &CPlayerSpawnPosition::new(location, yaw, pitch, dimension),
        version,
    )
}

#[cfg(test)]
mod tests {
    use crate::legacy::LegacyWrite;
    use puffkin_protocol::ClientPacket;
    use puffkin_protocol::VarInt;

    use super::*;

    #[test]
    fn login_outgoing_1_21_11_matches_direct_encode() {
        let dimension_names = vec!["minecraft:overworld".to_string()];
        let packet = CLogin {
            entity_id: 7,
            is_hardcore: false,
            dimension_names: &dimension_names,
            max_players: VarInt(20),
            view_distance: VarInt(10),
            simulated_distance: VarInt(10),
            reduced_debug_info: false,
            enabled_respawn_screen: true,
            limited_crafting: false,
            spawn_data: PlayerSpawnData::new(
                puffkin_data::dimension::Dimension::OVERWORLD,
                // 26.4 no longer sends the hashed seed
                0,
                1,
                -1,
                false,
                false,
                None,
                VarInt(0),
                VarInt(63),
            ),
            online_mode: true,
            enforce_secure_chat: false,
        };
        let mut payload = Vec::new();
        packet
            .write_packet_data(&mut payload, &puffkin_data::packet::CURRENT_MC_VERSION)
            .unwrap();
        let mut expected = Vec::new();
        let version = JavaMinecraftVersion::V_1_21_11;
        let registry = registry::legacy_nbt(version, &packet.spawn_data.dimension);
        packet
            .write_legacy_with(&mut expected, &version, &registry)
            .unwrap();
        let out = login_from_current(
            &payload,
            version,
            &mut KnownEntities::default(),
            &mut CurrentWorld::default(),
        )
        .unwrap();
        assert_eq!(out, expected);
    }

    #[test]
    fn another_world_of_the_same_dimension_replaces_the_level() {
        type V = JavaMinecraftVersion;

        let respawns = |worlds: [(&Dimension, &str); 2], version| {
            let mut world = CurrentWorld::default();
            let mut out = Vec::new();
            for (dimension, name) in worlds {
                let spawn = PlayerSpawnData::new(
                    dimension.clone(),
                    0,
                    0,
                    -1,
                    false,
                    false,
                    None,
                    VarInt(0),
                    VarInt(63),
                )
                .with_world_name(name);
                let mut payload = Vec::new();
                CRespawn::new(spawn, 0)
                    .write_packet_data(&mut payload, &puffkin_data::packet::CURRENT_MC_VERSION)
                    .unwrap();
                out = respawns_from_current(&payload, version, &mut world).unwrap();
            }
            out
        };
        let dimensions = |worlds, version| -> Vec<i8> {
            let respawns = respawns(worlds, version);
            // The last byte of the dimension
            respawns.iter().map(|respawn| respawn[3] as i8).collect()
        };
        let overworld = (&Dimension::OVERWORLD, "minecraft:overworld");
        let nether = (&Dimension::THE_NETHER, "minecraft:the_nether");
        for version in [V::V_1_7_6, V::V_1_12_2, V::V_1_15] {
            let lobby = (&Dimension::OVERWORLD, "minecraft:lobby");
            assert_eq!(dimensions([overworld, lobby], version), [-1, 0]);
            let caves = (&Dimension::THE_NETHER, "minecraft:caves");
            assert_eq!(dimensions([nether, caves], version), [0, -1]);
            // A death or another dimension
            assert_eq!(dimensions([overworld, overworld], version), [0]);
            assert_eq!(dimensions([overworld, nether], version), [-1]);
        }
        for version in [V::V_1_16, V::V_1_20, V::V_1_21_11] {
            let respawns = respawns(
                [overworld, (&Dimension::OVERWORLD, "minecraft:lobby")],
                version,
            );
            assert_eq!(respawns.len(), 1);
            let name = b"minecraft:lobby";
            assert!(respawns[0].windows(name.len()).any(|part| part == name));
        }
    }

    #[test]
    fn spawn_position_matches_each_older_layout() {
        use puffkin_util::math::{position::BlockPos, vector3::Vector3};

        let packet = || {
            CPlayerSpawnPosition::new(
                BlockPos(Vector3::new(12, 70, -5)),
                90.0,
                10.0,
                "minecraft:overworld".to_string(),
            )
        };
        let mut current = Vec::new();
        packet()
            .write_packet_data(&mut current, &puffkin_data::packet::CURRENT_MC_VERSION)
            .unwrap();
        for version in [
            JavaMinecraftVersion::V_1_21_7,
            JavaMinecraftVersion::V_1_16,
            JavaMinecraftVersion::V_1_8,
        ] {
            let mut expected = Vec::new();
            packet().write_legacy(&mut expected, &version).unwrap();
            assert_eq!(
                spawn_position_from_current(&current, version),
                Some(expected)
            );
        }
    }
}
