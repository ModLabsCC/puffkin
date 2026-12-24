//! Entity movement: `MOVE_ENTITY_POS`, `MOVE_ENTITY_POS_ROT`, `MOVE_ENTITY_ROT`, `ENTITY_POSITION_SYNC`,
//! `SET_ENTITY_MOTION`, `PLAYER_ROTATION`, `PLAYER_POSITION`.

use super::{
    chat::rotate_head_from_current,
    known_entities::{KnownEntities, KnownEntity},
    legacy_bytes, read_current,
};
use crate::legacy::{LegacyPacket, ids::clientbound::play};
use puffkin_protocol::{
    codec::lp_vector_3d::LpVector3d,
    java::client::play::{
        CEntityPositionSync, CEntityVelocity, CPlayerPosition, CPlayerRotation, CUpdateEntityPos,
        CUpdateEntityPosRot, CUpdateEntityRot,
    },
    ser::{NetworkReadExt, NetworkWriteExt},
};
use puffkin_util::{
    math::{pack_degrees, vector3::Vector3},
    version::JavaMinecraftVersion,
};

/// 90 degrees, 256 being a full turn.
pub const QUARTER_TURN: u8 = 64;

/// The 1/4096 blocks in a step of 1/32 blocks, which clients before 1.9 move in.
const STEP: i32 = 128;

/// The most steps in one packet.
const MAX_STEPS: u32 = i8::MAX as u32;

pub fn is_boat(entity: &str) -> bool {
    entity.ends_with("_boat") || entity.ends_with("_raft")
}

/// Boats were turned against their yaw.
pub fn quarter_turns_before_1_9(entity: &KnownEntity) -> u8 {
    entity
        .entity_type()
        .is_some_and(|entity| is_boat(entity.resource_name))
        .into()
}

/// Half the height of the entities whose position was their middle before 1.8.
fn middle_before_1_8(entity: &str) -> f64 {
    match entity {
        _ if is_boat(entity) => 0.3,
        _ if entity.ends_with("minecart") => 0.35,
        "falling_block" | "tnt" => 0.49,
        "item" => 0.125,
        "experience_orb" => 0.25,
        "end_crystal" => 1.0,
        _ => 0.0,
    }
}

/// Changes an absolute position to the client's and remembers what gets lost in its steps.
pub fn place_before_1_9(
    entity: &mut KnownEntity,
    position: &mut Vector3<f64>,
    version: JavaMinecraftVersion,
) {
    if version < JavaMinecraftVersion::V_1_8
        && let Some(entity) = entity.entity_type()
    {
        position.y += middle_before_1_8(entity.resource_name);
    }
    let lost = |position: f64| {
        let steps = position * 32.0;
        ((steps - steps.floor()) * f64::from(STEP)).round() as i32
    };
    entity.unsent_move = Vector3::new(lost(position.x), lost(position.y), lost(position.z));
}

/// The moves with which clients before 1.9 follow one of up to 8 blocks. The part of a step that is
/// left over goes to the next move, as entities would drift away from their position otherwise.
fn moves_before_1_9(entity: &mut KnownEntity, delta: Vector3<i16>) -> Vec<Vector3<i16>> {
    let nearest_step = |unsent: i32| (unsent + STEP / 2).div_euclid(STEP);
    let part = |steps: i32, i: i32, count: i32| {
        ((steps * (i + 1) / count - steps * i / count) * STEP) as i16
    };

    let unsent = &mut entity.unsent_move;
    unsent.x += i32::from(delta.x);
    unsent.y += i32::from(delta.y);
    unsent.z += i32::from(delta.z);
    let (x, y, z) = (
        nearest_step(unsent.x),
        nearest_step(unsent.y),
        nearest_step(unsent.z),
    );
    unsent.x -= x * STEP;
    unsent.y -= y * STEP;
    unsent.z -= z * STEP;

    let farthest = x.unsigned_abs().max(y.unsigned_abs()).max(z.unsigned_abs());
    let count = farthest.div_ceil(MAX_STEPS).max(1) as i32;
    (0..count)
        .map(|i| Vector3::new(part(x, i, count), part(y, i, count), part(z, i, count)))
        .collect()
}

/// `MOVE_ENTITY_POS` before 1.9.
pub fn pos_moves_from_current(
    payload: &[u8],
    version: JavaMinecraftVersion,
    entities: &mut KnownEntities,
) -> Option<Vec<Vec<u8>>> {
    let packet: CUpdateEntityPos = read_current(payload)?;
    moves_before_1_9(entities.get_mut(packet.entity_id.0)?, packet.delta)
        .into_iter()
        .map(|delta| {
            let packet = CUpdateEntityPos {
                delta,
                ..packet.clone()
            };
            legacy_bytes(&packet, version)
        })
        .collect()
}

/// `MOVE_ENTITY_POS_ROT` before 1.9.
pub fn pos_rot_moves_from_current(
    payload: &[u8],
    version: JavaMinecraftVersion,
    entities: &mut KnownEntities,
) -> Option<Vec<Vec<u8>>> {
    let packet: CUpdateEntityPosRot = read_current(payload)?;
    let entity = entities.get_mut(packet.entity_id.0)?;
    let yaw = packet
        .yaw
        .wrapping_sub(quarter_turns_before_1_9(entity) * QUARTER_TURN);
    moves_before_1_9(entity, packet.delta)
        .into_iter()
        .map(|delta| {
            let packet = CUpdateEntityPosRot {
                delta,
                yaw,
                ..packet.clone()
            };
            legacy_bytes(&packet, version)
        })
        .collect()
}

/// `MOVE_ENTITY_ROT` before 1.9.
pub fn turn_from_current(
    payload: &[u8],
    version: JavaMinecraftVersion,
    entities: &mut KnownEntities,
) -> Option<Vec<u8>> {
    let mut packet: CUpdateEntityRot = read_current(payload)?;
    let entity = entities.get_mut(packet.entity_id.0)?;
    packet.yaw = packet
        .yaw
        .wrapping_sub(quarter_turns_before_1_9(entity) * QUARTER_TURN);
    legacy_bytes(&packet, version)
}

/// The head yaw in `ENTITY_POSITION_SYNC`, a packet of its own before 26.4.
pub fn head_rotation_from_sync(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<(i32, Vec<u8>)> {
    let sync = read_position_sync(&mut payload)?;
    let mut current = Vec::new();
    current.write_var_int(&sync.entity_id).ok()?;
    current.push(pack_degrees(sync.head_yaw));
    Some((
        play::ROTATE_HEAD.to_id(version),
        rotate_head_from_current(&current, version)?,
    ))
}

pub fn pos_from_current(payload: &[u8], version: JavaMinecraftVersion) -> Option<Vec<u8>> {
    super::reencode_current::<CUpdateEntityPos>(payload, version)
}

pub fn pos_rot_from_current(payload: &[u8], version: JavaMinecraftVersion) -> Option<Vec<u8>> {
    super::reencode_current::<CUpdateEntityPosRot>(payload, version)
}

/// On ground moved in front of the rotation in 26.3.
pub fn rot_from_current(payload: &[u8], version: JavaMinecraftVersion) -> Option<Vec<u8>> {
    super::reencode_current::<CUpdateEntityRot>(payload, version)
}

/// The older packet of `ENTITY_POSITION_SYNC`: since 26.3 a path replaces the delta, 26.4 adds the
/// head yaw. `None` for non-linear paths.
// TODO: the velocity older clients expect is sent as zero.
fn read_position_sync(read: &mut &[u8]) -> Option<CEntityPositionSync> {
    let entity_id = read.get_var_int().ok()?;
    if read.get_var_int().ok()?.0 != 0 {
        return None;
    }
    let position = Vector3::new(
        read.get_f64_be().ok()?,
        read.get_f64_be().ok()?,
        read.get_f64_be().ok()?,
    );
    let yaw = read.get_f32_be().ok()?;
    let pitch = read.get_f32_be().ok()?;
    let head_yaw = read.get_f32_be().ok()?;
    let on_ground = read.get_bool().ok()?;
    Some(CEntityPositionSync::new(
        entity_id,
        position,
        Vector3::new(0.0, 0.0, 0.0),
        yaw,
        pitch,
        head_yaw,
        on_ground,
    ))
}

/// `ENTITY_POSITION_SYNC`, as `(client packet id, payload)`; `TELEPORT_ENTITY` before 1.21.2.
pub fn position_sync_from_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
    entities: &mut KnownEntities,
) -> Option<(i32, Vec<u8>)> {
    let packet = read_position_sync(&mut payload)?;
    Some((
        CEntityPositionSync::legacy_id(version)?,
        write_position(packet, version, entities)?,
    ))
}

fn write_position(
    mut packet: CEntityPositionSync,
    version: JavaMinecraftVersion,
    entities: &mut KnownEntities,
) -> Option<Vec<u8>> {
    if version < JavaMinecraftVersion::V_1_9 {
        let entity = entities.get_mut(packet.entity_id.0)?;
        place_before_1_9(entity, &mut packet.position, version);
        packet.yaw -= 90.0 * f32::from(quarter_turns_before_1_9(entity));
    }
    legacy_bytes(&packet, version)
}

/// `TELEPORT_ENTITY` (vehicle teleport since 1.21.2): drops relative teleports before 1.21.2.
pub fn teleport_entity_from_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
    entities: &mut KnownEntities,
) -> Option<Vec<u8>> {
    if version >= JavaMinecraftVersion::V_1_21_2 {
        return Some(payload.to_vec());
    }
    let entity_id = payload.get_var_int().ok()?;
    let position = Vector3::new(
        payload.get_f64_be().ok()?,
        payload.get_f64_be().ok()?,
        payload.get_f64_be().ok()?,
    );
    let delta = Vector3::new(
        payload.get_f64_be().ok()?,
        payload.get_f64_be().ok()?,
        payload.get_f64_be().ok()?,
    );
    let yaw = payload.get_f32_be().ok()?;
    let pitch = payload.get_f32_be().ok()?;
    let relatives = payload.get_i32_be().ok()?;
    if relatives != 0 {
        return None;
    }
    let on_ground = payload.get_bool().ok()?;
    let packet = CEntityPositionSync::new(entity_id, position, delta, yaw, pitch, yaw, on_ground);
    write_position(packet, version, entities)
}

/// `SET_ENTITY_MOTION`: packed velocity since 1.21.9, three shorts before. Core's writer handles
/// every older layout.
pub fn entity_motion_from_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<Vec<u8>> {
    let entity_id = payload.get_var_int().ok()?;
    let LpVector3d(velocity) = LpVector3d::read(&mut payload).ok()?;
    legacy_bytes(&CEntityVelocity::new(entity_id, velocity), version)
}

/// `PLAYER_ROTATION`: each angle got a relative flag in 1.21.9.
// TODO: relative rotations need the player's rotation (ViaBackwards `PlayerRotationStorage`);
// they are dropped. Core itself only sends absolute ones.
pub fn player_rotation_from_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<Vec<u8>> {
    let yaw = payload.get_f32_be().ok()?;
    let relative_yaw = payload.get_bool().ok()?;
    let pitch = payload.get_f32_be().ok()?;
    let relative_pitch = payload.get_bool().ok()?;
    if relative_yaw || relative_pitch {
        return None;
    }
    legacy_bytes(&CPlayerRotation { yaw, pitch }, version)
}

/// `PLAYER_POSITION`: core's writer has every layout; before 1.21.2 the flags are a byte and
/// the teleport id comes last.
// TODO: the delta is dropped before 1.21.2; Via sends it as a separate entity motion
pub fn player_position_from_current(
    payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<Vec<u8>> {
    super::reencode_current::<CPlayerPosition>(payload, version)
}

/// `PROJECTILE_POWER`: a vector before 1.21, which one number can't give.
pub fn projectile_power_from_current(
    payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<Vec<u8>> {
    (version >= JavaMinecraftVersion::V_1_21).then(|| payload.to_vec())
}

#[cfg(test)]
mod tests {
    use crate::legacy::LegacyWrite;
    use puffkin_data::{entity::EntityType, packet::CURRENT_MC_VERSION};
    use puffkin_protocol::ClientPacket;
    use puffkin_protocol::VarInt;
    use puffkin_protocol::ser::NetworkWriteExt;

    use super::*;

    const VERSIONS: [JavaMinecraftVersion; 3] = [
        JavaMinecraftVersion::V_1_21_11,
        JavaMinecraftVersion::V_1_12_2,
        JavaMinecraftVersion::V_1_7_6,
    ];

    fn check(
        packet: &impl LegacyWrite,
        translate: fn(&[u8], JavaMinecraftVersion) -> Option<Vec<u8>>,
    ) {
        let current = legacy_bytes(packet, CURRENT_MC_VERSION).unwrap();
        for version in VERSIONS {
            assert_eq!(
                translate(&current, version),
                legacy_bytes(packet, version),
                "{version:?}"
            );
        }
    }

    #[test]
    fn player_position_matches_direct_encode() {
        check(
            &CPlayerPosition::new(
                VarInt(3),
                Vector3::new(1.5, 64.0, -2.5),
                Vector3::new(0.0, 0.0, 0.0),
                90.0,
                10.0,
                Vec::new(),
            ),
            player_position_from_current,
        );
    }

    #[test]
    fn movement_matches_direct_encode() {
        let delta = Vector3::new(4096, -128, 300);
        for on_ground in [true, false] {
            check(
                &CUpdateEntityPos::new(VarInt(9), delta, on_ground),
                pos_from_current,
            );
            check(
                &CUpdateEntityPosRot::new(VarInt(9), delta, 64, 200, on_ground),
                pos_rot_from_current,
            );
            check(
                &CUpdateEntityRot::new(VarInt(9), 64, 200, on_ground),
                rot_from_current,
            );
        }
    }

    #[test]
    fn pos_drops_stepped_delta() {
        let mut payload = Vec::new();
        payload.write_var_int(&VarInt(9)).unwrap();
        payload.write_var_int(&VarInt(2)).unwrap();
        payload.write_i16_be(1).unwrap();
        payload.write_i16_be(2).unwrap();
        payload.write_i16_be(3).unwrap();
        assert_eq!(
            pos_from_current(&payload, JavaMinecraftVersion::V_1_21_11),
            None
        );
    }

    fn known(entity: &EntityType) -> KnownEntities {
        let mut entities = KnownEntities::default();
        entities.insert(9, entity.id);
        entities
    }

    /// The bytes of each translated move without the entity id.
    fn moves(entities: &mut KnownEntities, delta: Vector3<i16>) -> Vec<[i8; 3]> {
        let packet = CUpdateEntityPos::new(VarInt(9), delta, true);
        let current = legacy_bytes(&packet, CURRENT_MC_VERSION).unwrap();
        pos_moves_from_current(&current, JavaMinecraftVersion::V_1_8, entities)
            .unwrap()
            .iter()
            .map(|packet| [packet[1] as i8, packet[2] as i8, packet[3] as i8])
            .collect()
    }

    #[test]
    fn small_moves_add_up_before_1_9() {
        let mut entities = known(&EntityType::PIG);
        let mut sent = [0; 3];
        for _ in 0..100 {
            for step in moves(&mut entities, Vector3::new(200, -100, 0)) {
                sent = [0, 1, 2].map(|axis| sent[axis] + i32::from(step[axis]));
            }
        }
        // 100 times 200 / 128 and -100 / 128
        assert_eq!(sent, [156, -78, 0]);
    }

    #[test]
    fn long_moves_are_several_packets_before_1_9() {
        let mut entities = known(&EntityType::PIG);
        let split = moves(&mut entities, Vector3::new(i16::MIN, 20000, 128));
        assert_eq!(split, [[-85, 52, 0], [-85, 52, 0], [-86, 52, 1]]);
    }

    #[test]
    fn boats_are_turned_before_1_9_and_higher_before_1_8() {
        let sync = CEntityPositionSync::new(
            VarInt(9),
            Vector3::new(0.0, 64.0, 0.0),
            Vector3::new(0.0, 0.0, 0.0),
            90.0,
            0.0,
            0.0,
            true,
        );
        let current = legacy_bytes(&sync, CURRENT_MC_VERSION).unwrap();
        let bytes = |version, entity| {
            let translated = position_sync_from_current(&current, version, &mut known(entity));
            translated.unwrap().1
        };
        // Entity id, x, y, z, yaw, pitch, on ground
        assert_eq!(
            bytes(JavaMinecraftVersion::V_1_8, &EntityType::OAK_BOAT),
            [9, 0, 0, 0, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 1]
        );
        assert_eq!(
            bytes(JavaMinecraftVersion::V_1_7_6, &EntityType::OAK_BOAT),
            [0, 0, 0, 9, 0, 0, 0, 0, 0, 0, 8, 9, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(
            bytes(JavaMinecraftVersion::V_1_8, &EntityType::PIG)[13],
            QUARTER_TURN
        );
    }

    #[test]
    fn a_position_sync_turns_the_head_before_26_4() {
        let zero = Vector3::new(0.0, 0.0, 0.0);
        let sync = CEntityPositionSync::new(VarInt(3), zero, zero, 0.0, 0.0, 90.0, true);
        let current = legacy_bytes(&sync, CURRENT_MC_VERSION).unwrap();
        let version = JavaMinecraftVersion::V_26_3;
        assert_eq!(
            head_rotation_from_sync(&current, version),
            Some((play::ROTATE_HEAD.to_id(version), vec![3, QUARTER_TURN]))
        );
    }

    #[test]
    fn position_sync_drops_path() {
        let zero = Vector3::new(0.0, 0.0, 0.0);
        let packet = CEntityPositionSync::new(
            VarInt(3),
            Vector3::new(1.5, 64.0, -2.25),
            zero,
            90.0,
            10.0,
            45.0,
            true,
        );
        let current = legacy_bytes(&packet, CURRENT_MC_VERSION).unwrap();
        for version in VERSIONS {
            let expected = (
                CEntityPositionSync::legacy_id(version).unwrap(),
                legacy_bytes(&packet, version).unwrap(),
            );
            let mut entities = KnownEntities::default();
            entities.insert(3, EntityType::PIG.id);
            assert_eq!(
                position_sync_from_current(&current, version, &mut entities),
                Some(expected)
            );
        }
    }

    #[test]
    fn entity_motion_uses_shorts_before_1_21_9() {
        for velocity in [Vector3::new(0.5, -0.25, 0.0), Vector3::new(0.0, 0.0, 0.0)] {
            let packet = CEntityVelocity::new(VarInt(7), velocity);
            let mut current = Vec::new();
            packet
                .write_packet_data(&mut current, &puffkin_data::packet::CURRENT_MC_VERSION)
                .unwrap();
            let version = JavaMinecraftVersion::V_1_21_7;
            let mut expected = Vec::new();
            packet.write_legacy(&mut expected, &version).unwrap();
            assert_eq!(
                entity_motion_from_current(&current, version),
                Some(expected)
            );
        }
    }
}
