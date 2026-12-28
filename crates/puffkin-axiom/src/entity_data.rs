//! Changes of saved entity data.

use puffkin_datafix::DataFixType;
use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

use crate::protocol::ClientVersion;

/// Replaces a compound as a whole instead of merging it.
const MODIFY: &str = "axiom:modify";

/// `NbtSanitization.ALLOWED_KEYS`: what a client may set.
const ALLOWED_KEYS: [&str; 44] = [
    "id",
    // Every entity
    "Pos",
    "Rotation",
    "Invulnerable",
    "CustomName",
    "CustomNameVisible",
    "Silent",
    "NoGravity",
    "Glowing",
    "Tags",
    "Passengers",
    // Armor stands, with one key for all items since 1.21.5
    "ArmorItems",
    "HandItems",
    "equipment",
    "Small",
    "ShowArms",
    "DisabledSlots",
    "NoBasePlate",
    "Marker",
    "Pose",
    // Markers
    "data",
    // Displays
    "transformation",
    "interpolation_duration",
    "start_interpolation",
    "teleport_duration",
    "billboard",
    "view_range",
    "shadow_radius",
    "shadow_strength",
    "width",
    "height",
    "glow_color_override",
    "brightness",
    "line_width",
    "text_opacity",
    "background",
    "shadow",
    "see_through",
    "default_background",
    "alignment",
    "text",
    "block_state",
    "item",
    "item_display",
];

/// Removes everything that could do harm, such as loot tables or commands.
pub fn sanitize(nbt: &mut NbtCompound) {
    nbt.child_tags
        .retain(|key, _| ALLOWED_KEYS.contains(&&**key));
    if let Some(NbtTag::List(passengers)) = nbt.child_tags.get_mut("Passengers") {
        for passenger in passengers {
            if let NbtTag::Compound(passenger) = passenger {
                sanitize(passenger);
            }
        }
    }
}

/// Merges the changes of a client, which may store entities in another way than the server.
pub fn merge_from(client: ClientVersion, nbt: &mut NbtCompound, changes: NbtCompound) {
    if client.has_current_data() {
        merge(nbt, changes);
        return;
    }
    let mut changed = nbt.clone();
    client.downgrade(DataFixType::Entity, &mut changed);
    let mut unchanged = changed.clone();
    merge(&mut changed, changes);
    for nbt in [&mut unchanged, &mut changed] {
        client.upgrade(DataFixType::Entity, nbt);
    }
    // Not everything survives that, so only what the client changed is taken over.
    for key in unchanged.child_tags.keys() {
        if !changed.has(key) {
            nbt.child_tags.remove(key);
        }
    }
    for (key, value) in changed.child_tags {
        if unchanged.get(&key) != Some(&value) {
            nbt.child_tags.insert(key, value);
        }
    }
}

/// `ManipulateEntityPacketListener.merge`. An empty compound removes what it stands for.
pub fn merge(nbt: &mut NbtCompound, mut changes: NbtCompound) {
    if changes.child_tags.remove(MODIFY).is_some() {
        *nbt = changes;
        return;
    }
    for (key, change) in changes.child_tags {
        let NbtTag::Compound(mut change) = change else {
            nbt.child_tags.insert(key, change);
            continue;
        };
        if change.is_empty() {
            nbt.child_tags.remove(&key);
        } else if let Some(NbtTag::Compound(current)) = nbt.child_tags.get_mut(&key) {
            merge(current, change);
        } else {
            change.child_tags.remove(MODIFY);
            nbt.child_tags.insert(key, NbtTag::Compound(change));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Protocol;
    use puffkin_util::version::JavaMinecraftVersion;

    fn compound(entries: &[(&str, NbtTag)]) -> NbtCompound {
        let mut nbt = NbtCompound::new();
        for (key, value) in entries {
            nbt.put(key, value.clone());
        }
        nbt
    }

    #[test]
    fn passengers_are_sanitized_too() {
        let passenger = compound(&[
            ("id", "minecraft:pig".into()),
            (
                "DeathLootTable",
                "minecraft:chests/end_city_treasure".into(),
            ),
        ]);
        let mut nbt = compound(&[
            ("Glowing", true.into()),
            ("Command", "op someone".into()),
            (
                "Passengers",
                NbtTag::List(vec![NbtTag::Compound(passenger)]),
            ),
        ]);
        sanitize(&mut nbt);
        let passenger = compound(&[("id", "minecraft:pig".into())]);
        let expected = compound(&[
            ("Glowing", true.into()),
            (
                "Passengers",
                NbtTag::List(vec![NbtTag::Compound(passenger)]),
            ),
        ]);
        assert_eq!(nbt, expected);
    }

    #[test]
    fn changes_merge_replace_and_remove() {
        let brightness = compound(&[("sky", NbtTag::Int(15)), ("block", NbtTag::Int(3))]);
        let saved = compound(&[
            ("brightness", NbtTag::Compound(brightness)),
            ("data", NbtTag::Compound(compound(&[("a", NbtTag::Int(1))]))),
            ("text", "old".into()),
            (
                "item",
                NbtTag::Compound(compound(&[("id", "minecraft:stone".into())])),
            ),
        ]);
        let mut nbt = saved;
        let empty = NbtTag::Compound(NbtCompound::new());
        let modify = (MODIFY, true.into());
        merge(
            &mut nbt,
            compound(&[
                (
                    "brightness",
                    NbtTag::Compound(compound(&[("sky", NbtTag::Int(7))])),
                ),
                (
                    "data",
                    NbtTag::Compound(compound(&[("b", NbtTag::Int(2)), modify.clone()])),
                ),
                ("text", "new".into()),
                ("item", empty.clone()),
                (
                    "transformation",
                    NbtTag::Compound(compound(&[("c", NbtTag::Int(3)), modify])),
                ),
                ("missing", empty),
            ]),
        );
        let brightness = compound(&[("sky", NbtTag::Int(7)), ("block", NbtTag::Int(3))]);
        let expected = compound(&[
            ("brightness", NbtTag::Compound(brightness)),
            ("data", NbtTag::Compound(compound(&[("b", NbtTag::Int(2))]))),
            ("text", "new".into()),
            (
                "transformation",
                NbtTag::Compound(compound(&[("c", NbtTag::Int(3))])),
            ),
        ]);
        assert_eq!(nbt, expected);
    }

    /// The names and items as Minecraft 1.20.1 stores them.
    #[test]
    fn older_clients_only_change_what_they_edit() {
        let item = |id: &str, count: (&str, NbtTag)| {
            NbtTag::Compound(compound(&[("id", id.into()), count]))
        };
        let mut nbt = compound(&[
            ("id", "minecraft:armor_stand".into()),
            ("CustomName", "Guard".into()),
            ("fall_distance", NbtTag::Double(1.5)),
            (
                "equipment",
                NbtTag::Compound(compound(&[
                    ("head", item("minecraft:stone", ("count", NbtTag::Int(1)))),
                    ("feet", item("minecraft:dirt", ("count", NbtTag::Int(1)))),
                ])),
            ),
        ]);
        let mut expected = nbt.clone();
        let nothing = || NbtTag::Compound(NbtCompound::new());
        let changes = compound(&[
            ("CustomName", "{\"text\":\"Knight\"}".into()),
            (
                "ArmorItems",
                NbtTag::List(vec![
                    nothing(),
                    nothing(),
                    nothing(),
                    item("minecraft:grass", ("Count", NbtTag::Byte(2))),
                ]),
            ),
        ]);
        let client = ClientVersion::new(Protocol::V9, JavaMinecraftVersion::V_1_20, None, true);
        merge_from(client, &mut nbt, changes);
        expected.put_compound("CustomName", compound(&[("text", "Knight".into())]));
        expected.put_compound(
            "equipment",
            compound(&[(
                "head",
                item("minecraft:short_grass", ("count", NbtTag::Int(2))),
            )]),
        );
        assert_eq!(nbt, expected);
    }
}
