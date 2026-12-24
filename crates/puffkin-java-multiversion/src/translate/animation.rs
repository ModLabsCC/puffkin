//! Entity animations: ANIMATE, `SWING_ANIMATION`, `DAMAGE_EVENT` and `HURT_ANIMATION`.

use super::registry::id_remap;
use crate::legacy::{LegacyPacket, ids};
use puffkin_protocol::{
    VarInt,
    java::client::play::CSwingArm,
    ser::{NetworkReadExt, NetworkWriteExt},
};
use puffkin_util::version::JavaMinecraftVersion;

/// ANIMATE: 26.3 renumbered the animations left after moving the swings out.
pub fn animate_from_current(mut payload: &[u8], version: JavaMinecraftVersion) -> Option<Vec<u8>> {
    if version >= JavaMinecraftVersion::V_26_3 {
        return Some(payload.to_vec());
    }
    let entity_id = payload.get_var_int().ok()?;
    let animation = match payload.get_u8().ok()? {
        0 => 2, // Leave bed
        1 => 4, // Critical effect
        2 => 5, // Magic critical effect
        other => other,
    };
    let mut out = Vec::new();
    out.write_var_int(&entity_id).ok()?;
    out.write_u8(animation).ok()?;
    Some(out)
}

/// `SWING_ANIMATION` (26.3), as `(client packet id, payload)`: an ANIMATE swing for older clients.
pub fn swing_from_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<(i32, Vec<u8>)> {
    let swing = ids::clientbound::play::SWING_ANIMATION.to_id(version);
    if swing != -1 {
        return Some((swing, payload.to_vec()));
    }
    let entity_id = payload.get_var_int().ok()?;
    let off_hand = payload.get_var_int().ok()? != VarInt(0);
    Some((
        CSwingArm::legacy_id(version)?,
        super::legacy_bytes(&CSwingArm::new(entity_id, off_hand), version)?,
    ))
}

/// `DAMAGE_EVENT` (1.19.4), as `(client packet id, payload)`: the entity event of a hurt entity
/// for older clients.
pub fn damage_from_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<(i32, Vec<u8>)> {
    /// `EntityEvent.HURT` until 1.19.3
    const HURT: i8 = 2;

    let entity_id = payload.get_var_int().ok()?;
    let mut out = Vec::new();
    let damage = ids::clientbound::play::DAMAGE_EVENT.to_id(version);
    if damage == -1 {
        out.write_i32_be(entity_id.0).ok()?;
        out.write_i8(HURT).ok()?;
        return Some((ids::clientbound::play::ENTITY_EVENT.to_id(version), out));
    }
    let mut damage_type = payload.get_var_int().ok()?;
    if let Some(remap) = id_remap("damage_type", version, "generic") {
        damage_type = VarInt(remap.get(u32::try_from(damage_type.0).ok()?) as i32);
    }
    out.write_var_int(&entity_id).ok()?;
    out.write_var_int(&damage_type).ok()?;
    out.extend_from_slice(payload); // Causing and direct entity, position
    Some((damage, out))
}

/// `HURT_ANIMATION` (1.19.4), as `(client packet id, payload)`: an ANIMATE without the direction
/// for older clients.
pub fn hurt_from_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<(i32, Vec<u8>)> {
    /// `ClientboundAnimatePacket.HURT` until 1.19.3
    const HURT: u8 = 1;

    let hurt = ids::clientbound::play::HURT_ANIMATION.to_id(version);
    if hurt != -1 {
        return Some((hurt, payload.to_vec()));
    }
    let mut out = Vec::new();
    out.write_var_int(&payload.get_var_int().ok()?).ok()?;
    out.write_u8(HURT).ok()?;
    Some((ids::clientbound::play::ANIMATE.to_id(version), out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::translate::registry::{current_names, entry_names};
    use ids::clientbound::play;

    #[test]
    fn damage_keeps_its_type_or_becomes_an_entity_event() {
        let arrow = |names: &[&str]| names.iter().position(|name| *name == "arrow").unwrap() as u8;
        // Entity 5 hit by an arrow; shooter 8, arrow 7, no position
        let damage = [5, arrow(current_names("damage_type").unwrap()), 9, 8, 0];
        for version in [
            JavaMinecraftVersion::V_1_19_4,
            JavaMinecraftVersion::V_1_20_2,
        ] {
            let client = arrow(entry_names("damage_type", version).unwrap());
            assert_eq!(
                damage_from_current(&damage, version),
                Some((play::DAMAGE_EVENT.to_id(version), vec![5, client, 9, 8, 0]))
            );
        }
        for version in [
            JavaMinecraftVersion::V_1_7_2,
            JavaMinecraftVersion::V_1_19_3,
        ] {
            assert_eq!(
                damage_from_current(&damage, version),
                Some((play::ENTITY_EVENT.to_id(version), vec![0, 0, 0, 5, 2]))
            );
            assert_eq!(
                hurt_from_current(&[5, 0, 0, 0, 0], version),
                Some((play::ANIMATE.to_id(version), vec![5, 1]))
            );
        }
    }

    #[test]
    fn version_26_3_keeps_its_animations_and_swing() {
        let version = JavaMinecraftVersion::V_26_3;
        // Entity 5, critical effect
        assert_eq!(animate_from_current(&[5, 1], version), Some(vec![5, 1]));
        assert_eq!(
            animate_from_current(&[5, 1], JavaMinecraftVersion::V_1_21_11),
            Some(vec![5, 4])
        );
        let swing = [5, 1];
        assert_eq!(
            swing_from_current(&swing, version),
            Some((
                ids::clientbound::play::SWING_ANIMATION.to_id(version),
                swing.to_vec()
            ))
        );
    }
}
