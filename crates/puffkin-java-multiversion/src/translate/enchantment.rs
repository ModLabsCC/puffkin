//! Enchantment ids.

use pumpkin_util::version::JavaMinecraftVersion;

use crate::translate::registry::{current_names, entry_names};

eras! {
    enum EnchantmentIds {
        /// Fixed numbers with gaps.
        V1_7 = V_1_7_2,
        /// Ids in a built-in registry.
        V1_13 = V_1_13,
        /// A registry the server sends.
        V1_21 = V_1_21,
    }
}

/// The built-in registry of 1.20.6, with the version that added each entry. Older registries
/// have the same order.
const REGISTRY: [(&str, JavaMinecraftVersion); 42] = {
    use JavaMinecraftVersion as V;
    [
        ("protection", V::V_1_13),
        ("fire_protection", V::V_1_13),
        ("feather_falling", V::V_1_13),
        ("blast_protection", V::V_1_13),
        ("projectile_protection", V::V_1_13),
        ("respiration", V::V_1_13),
        ("aqua_affinity", V::V_1_13),
        ("thorns", V::V_1_13),
        ("depth_strider", V::V_1_13),
        ("frost_walker", V::V_1_13),
        ("binding_curse", V::V_1_13),
        ("soul_speed", V::V_1_16),
        ("swift_sneak", V::V_1_19),
        ("sharpness", V::V_1_13),
        ("smite", V::V_1_13),
        ("bane_of_arthropods", V::V_1_13),
        ("knockback", V::V_1_13),
        ("fire_aspect", V::V_1_13),
        ("looting", V::V_1_13),
        ("sweeping_edge", V::V_1_13),
        ("efficiency", V::V_1_13),
        ("silk_touch", V::V_1_13),
        ("unbreaking", V::V_1_13),
        ("fortune", V::V_1_13),
        ("power", V::V_1_13),
        ("punch", V::V_1_13),
        ("flame", V::V_1_13),
        ("infinity", V::V_1_13),
        ("luck_of_the_sea", V::V_1_13),
        ("lure", V::V_1_13),
        ("loyalty", V::V_1_13),
        ("impaling", V::V_1_13),
        ("riptide", V::V_1_13),
        ("channeling", V::V_1_13),
        ("multishot", V::V_1_14),
        ("quick_charge", V::V_1_14),
        ("piercing", V::V_1_14),
        ("density", V::V_1_20_5),
        ("breach", V::V_1_20_5),
        ("wind_burst", V::V_1_20_5),
        ("mending", V::V_1_13),
        ("vanishing_curse", V::V_1_13),
    ]
};

/// The numbers from before 1.13, with the version that added each.
fn number(name: &str, version: JavaMinecraftVersion) -> Option<i16> {
    use JavaMinecraftVersion as V;
    let (id, since) = match name {
        "protection" => (0, V::V_1_7_2),
        "fire_protection" => (1, V::V_1_7_2),
        "feather_falling" => (2, V::V_1_7_2),
        "blast_protection" => (3, V::V_1_7_2),
        "projectile_protection" => (4, V::V_1_7_2),
        "respiration" => (5, V::V_1_7_2),
        "aqua_affinity" => (6, V::V_1_7_2),
        "thorns" => (7, V::V_1_7_2),
        "depth_strider" => (8, V::V_1_8),
        "frost_walker" => (9, V::V_1_9),
        "binding_curse" => (10, V::V_1_11),
        "sharpness" => (16, V::V_1_7_2),
        "smite" => (17, V::V_1_7_2),
        "bane_of_arthropods" => (18, V::V_1_7_2),
        "knockback" => (19, V::V_1_7_2),
        "fire_aspect" => (20, V::V_1_7_2),
        "looting" => (21, V::V_1_7_2),
        "sweeping_edge" => (22, V::V_1_11_1),
        "efficiency" => (32, V::V_1_7_2),
        "silk_touch" => (33, V::V_1_7_2),
        "unbreaking" => (34, V::V_1_7_2),
        "fortune" => (35, V::V_1_7_2),
        "power" => (48, V::V_1_7_2),
        "punch" => (49, V::V_1_7_2),
        "flame" => (50, V::V_1_7_2),
        "infinity" => (51, V::V_1_7_2),
        "luck_of_the_sea" => (61, V::V_1_7_2),
        "lure" => (62, V::V_1_7_2),
        "mending" => (70, V::V_1_9),
        "vanishing_curse" => (71, V::V_1_11),
        _ => return None,
    };
    (version >= since).then_some(id)
}

/// The client's id of a current enchantment, `None` if it has no such enchantment.
#[must_use]
pub fn client_id(id: i16, version: JavaMinecraftVersion) -> Option<i16> {
    let current = usize::try_from(id).ok()?;
    let name = *current_names("enchantment")?.get(current)?;
    let id = match EnchantmentIds::of(version) {
        EnchantmentIds::V1_7 => return number(name, version),
        EnchantmentIds::V1_13 => built_in(version).position(|entry| entry == name),
        EnchantmentIds::V1_21 => entry_names("enchantment", version)?
            .iter()
            .position(|entry| *entry == name),
    };
    i16::try_from(id?).ok()
}

/// The 26.4 id of an enchantment of a client since 1.13.
#[must_use]
pub fn current_id(id: usize, version: JavaMinecraftVersion) -> Option<usize> {
    let name = match EnchantmentIds::of(version) {
        EnchantmentIds::V1_7 => return None,
        EnchantmentIds::V1_13 => built_in(version).nth(id)?,
        EnchantmentIds::V1_21 => *entry_names("enchantment", version)?.get(id)?,
    };
    current_names("enchantment")?
        .iter()
        .position(|entry| *entry == name)
}

/// The client's built-in registry, in id order.
fn built_in(version: JavaMinecraftVersion) -> impl Iterator<Item = &'static str> {
    REGISTRY
        .iter()
        .filter(move |(_, since)| version >= *since)
        .map(|(name, _)| *name)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ids counted in `ViaVersion`'s enchantment list, not read from the servers.
    #[test]
    fn ids_follow_the_clients_registry() {
        use JavaMinecraftVersion as V;
        let id = |name| {
            let names = current_names("enchantment").unwrap();
            names.iter().position(|entry| *entry == name).unwrap() as i16
        };
        for (version, name, expected) in [
            (V::V_1_8, "unbreaking", Some(34)),
            (V::V_1_8, "mending", None),
            (V::V_1_12_2, "mending", Some(70)),
            (V::V_1_13, "mending", Some(32)),
            (V::V_1_14, "mending", Some(35)),
            (V::V_1_16_4, "mending", Some(36)),
            (V::V_1_16_4, "swift_sneak", None),
            (V::V_1_20_5, "mending", Some(40)),
            (V::V_1_20_5, "protection", Some(0)),
        ] {
            assert_eq!(client_id(id(name), version), expected, "{version} {name}");
        }
    }
}
