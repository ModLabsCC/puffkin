//! Changes of saved entity data.

use puffkin_data::{BlockDirection, entity::EntityType};
use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
use puffkin_util::math::vector3::Vector3;

/// Replaces a compound as a whole instead of merging it.
const MODIFY: &str = "axiom:modify";

/// `NbtSanitization.ALLOWED_KEYS`: what a client may set.
const ALLOWED_KEYS: [&str; 43] = [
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
    // Armor stands
    "ArmorItems",
    "HandItems",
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

pub fn set_placement(nbt: &mut NbtCompound, position: Vector3<f64>, yaw: f32, pitch: f32) {
    let position = vec![position.x.into(), position.y.into(), position.z.into()];
    nbt.put_list("Pos", position);
    nbt.put_list("Rotation", vec![yaw.into(), pitch.into()]);
}

/// What an entity on a wall saves about where it faces.
#[derive(Clone, Copy)]
enum Facing {
    /// An item frame, which can also lie on the ground.
    Frame(BlockDirection),
    /// A painting: 0 is south, then clockwise.
    Painting(u8),
}

impl Facing {
    fn read(entity_type: &EntityType, nbt: &NbtCompound) -> Option<Self> {
        if entity_type == &EntityType::ITEM_FRAME || entity_type == &EntityType::GLOW_ITEM_FRAME {
            let facing = nbt.get_byte("Facing").unwrap_or(0) as u8 % 6;
            BlockDirection::from_index(facing).map(Self::Frame)
        } else if entity_type == &EntityType::PAINTING {
            Some(Self::Painting(
                nbt.get_byte("facing").unwrap_or(0) as u8 % 4,
            ))
        } else {
            None
        }
    }
}

/// The yaw a painting or item frame has when it loads. `None` for every other entity.
pub fn hanging_yaw(entity_type: &EntityType, nbt: &NbtCompound) -> Option<f32> {
    let quarters = match Facing::read(entity_type, nbt)? {
        Facing::Painting(quarters) => quarters,
        Facing::Frame(BlockDirection::West) => 1,
        Facing::Frame(BlockDirection::North) => 2,
        Facing::Frame(BlockDirection::East) => 3,
        Facing::Frame(_) => 0,
    };
    Some(f32::from(quarters) * 90.0)
}

/// Turns a painting or item frame by steps of 90 degrees. The item turns instead if the frame
/// lies on the ground or ceiling. Returns whether it faces somewhere else now.
pub fn turn_hanging(entity_type: &EntityType, nbt: &mut NbtCompound, yaw: f32) -> bool {
    // Java's `Math.round`
    let steps = |size: f32| (yaw / size + 0.5).floor() as i32;
    let quarters = steps(90.0).rem_euclid(4) as u8;
    match Facing::read(entity_type, nbt) {
        Some(Facing::Painting(facing)) => {
            nbt.put_byte("facing", ((facing + quarters) % 4) as i8);
            quarters != 0
        }
        Some(Facing::Frame(facing)) if facing.is_horizontal() => {
            let facing = (0..quarters).fold(facing, |facing, _| facing.rotate_clockwise());
            nbt.put_byte("Facing", facing.to_index() as i8);
            quarters != 0
        }
        Some(Facing::Frame(_)) => {
            let rotation = i32::from(nbt.get_byte("ItemRotation").unwrap_or(0));
            let rotation = (rotation - steps(45.0)).rem_euclid(8);
            nbt.put_byte("ItemRotation", rotation as i8);
            false
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// The directions and their yaw are those of vanilla's `Direction`.
    #[test]
    fn frames_and_paintings_turn_with_their_yaw() {
        let wall = [
            (BlockDirection::South, 0.0),
            (BlockDirection::West, 90.0),
            (BlockDirection::North, 180.0),
            (BlockDirection::East, 270.0),
        ];
        for (index, (facing, yaw)) in wall.into_iter().enumerate() {
            let (next, _) = wall[(index + 1) % 4];
            let mut frame = compound(&[("Facing", NbtTag::Byte(facing.to_index() as i8))]);
            assert_eq!(hanging_yaw(&EntityType::ITEM_FRAME, &frame), Some(yaw));
            assert!(turn_hanging(&EntityType::ITEM_FRAME, &mut frame, 80.0));
            assert_eq!(frame.get_byte("Facing"), Some(next.to_index() as i8));
            assert!(!turn_hanging(&EntityType::ITEM_FRAME, &mut frame, 30.0));

            let mut painting = compound(&[("facing", NbtTag::Byte(index as i8))]);
            assert_eq!(hanging_yaw(&EntityType::PAINTING, &painting), Some(yaw));
            assert!(turn_hanging(&EntityType::PAINTING, &mut painting, -90.0));
            let previous = (index as i8 + 3) % 4;
            assert_eq!(painting.get_byte("facing"), Some(previous));
        }
        assert_eq!(hanging_yaw(&EntityType::PIG, &NbtCompound::new()), None);
    }

    #[test]
    fn items_turn_in_frames_on_the_ground() {
        let mut frame = compound(&[
            ("Facing", NbtTag::Byte(1)),
            ("ItemRotation", NbtTag::Byte(1)),
        ]);
        assert!(!turn_hanging(&EntityType::ITEM_FRAME, &mut frame, 90.0));
        assert_eq!(frame.get_byte("Facing"), Some(1));
        assert_eq!(frame.get_byte("ItemRotation"), Some(7));
    }
}
