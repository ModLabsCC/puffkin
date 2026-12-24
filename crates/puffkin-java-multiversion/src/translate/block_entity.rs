//! Data of block entities, in `BLOCK_ENTITY_DATA` and in chunks.

use pumpkin_data::{
    Block, BlockStateId,
    block_properties::{BLOCK_ENTITY_TYPES, Property},
    dye_color::DyeColor,
};
use pumpkin_nbt::{Nbt, compound::NbtCompound, tag::NbtTag};
use pumpkin_protocol::{
    VarInt,
    ser::{NetworkReadExt, NetworkWriteExt},
};
use pumpkin_util::{
    math::position::BlockPos, text::TextComponent, translation::Locale,
    version::JavaMinecraftVersion,
};
use uuid::Uuid;

use super::nbt::{split_network_nbt, write_item_nbt, write_network_nbt};
use crate::legacy::{block_pos_to_version, ids::clientbound::play, text};
use crate::remap::block_entity_type_id_remap::remap_block_entity_type_id_for_version;

eras! {
    pub enum BlockEntityFormat {
        /// Signs have their own packet, chunks have no block entities.
        V1_7 = V_1_7_2,
        /// An action instead of the type. The data has the id and position, and which head,
        /// banner or bed it is.
        V1_9_3 = V_1_9_3,
        /// The block says which head, banner or bed it is.
        V1_13 = V_1_13,
        /// Type id, without id and position in the data.
        V1_18 = V_1_18,
    }
}

pub const BED: &str = "bed";

/// Whether a chunk's block entities depend on this block. Beds are block entities themselves from
/// 1.12 until 26.2, clients don't draw them without one.
#[must_use]
pub fn is_needed_block(state: u32, version: JavaMinecraftVersion) -> bool {
    use JavaMinecraftVersion as V;

    if is_bed(state) {
        return (V::V_1_12..V::V_26_2).contains(&version);
    }
    version < V::V_1_13 && put_state(&mut NbtCompound::new(), state, version).is_some()
}

#[must_use]
pub fn is_bed(state: u32) -> bool {
    let state = u16::try_from(state).ok().and_then(BlockStateId::new);
    state.is_some_and(|state| {
        (Block::WHITE_BED.id..=Block::BLACK_BED.id).contains(&Block::from_state_id(state).id)
    })
}

/// Whether [`is_needed_block`] is false for every block.
#[must_use]
pub fn needs_no_blocks(version: JavaMinecraftVersion) -> bool {
    version >= JavaMinecraftVersion::V_26_2
}

/// The client's id of a type since 1.18, `None` when it lacks the type.
#[must_use]
pub fn client_type(kind: u32, version: JavaMinecraftVersion) -> Option<u32> {
    let client_kind = remap_block_entity_type_id_for_version(kind, version);
    (client_kind != 0 || kind == 0).then_some(client_kind)
}

/// The client's id of beds, which come after shulker boxes.
#[must_use]
pub fn bed_type(version: JavaMinecraftVersion) -> Option<u32> {
    let shulker_box = BLOCK_ENTITY_TYPES
        .iter()
        .position(|kind| *kind == "shulker_box")?;
    Some(client_type(shulker_box as u32, version)? + 1)
}

/// `BLOCK_ENTITY_DATA`: position, type, NBT. Types the client lacks are dropped.
pub fn block_entity_data_from_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<(i32, Vec<u8>)> {
    let position = payload.get_i64_be().ok()?;
    let kind = payload.get_var_int().ok()?.0 as u32;
    let nbt = split_network_nbt(&mut payload)?;

    if BlockEntityFormat::of(version) == BlockEntityFormat::V1_18 {
        let mut out = Vec::new();
        out.write_i64_be(position).ok()?;
        out.write_var_int(&VarInt(client_type(kind, version)? as i32))
            .ok()?;
        write_data(kind, nbt, version, &mut out);
        return Some((play::BLOCK_ENTITY_DATA.to_id(version), out));
    }
    let kind = *BLOCK_ENTITY_TYPES.get(kind as usize)?;
    // BLOCK_UPDATE already told which one it is, see `state_update`
    if BlockEntityFormat::of(version) < BlockEntityFormat::V1_13
        && matches!(kind, "banner" | "skull")
    {
        return None;
    }
    update(kind, BlockPos::from_i64(position), read(nbt)?, version)
}

/// Before 1.13 the colour of beds and banners and the kind of heads are in the block entity: the
/// update to send after `state` was placed at `position`.
#[must_use]
pub fn state_update(
    position: BlockPos,
    state: u32,
    version: JavaMinecraftVersion,
) -> Option<(i32, Vec<u8>)> {
    if BlockEntityFormat::of(version) >= BlockEntityFormat::V1_13 {
        return None;
    }
    let mut data = NbtCompound::new();
    let kind = put_state(&mut data, state, version)?;
    update(kind, position, data, version)
}

/// The packet for a block entity before 1.18.
#[must_use]
pub fn update(
    kind: &str,
    position: BlockPos,
    mut data: NbtCompound,
    version: JavaMinecraftVersion,
) -> Option<(i32, Vec<u8>)> {
    if version < JavaMinecraftVersion::V_1_9_3 && matches!(kind, "sign" | "hanging_sign") {
        return Some((
            play::SIGN_UPDATE.to_id(version),
            sign_update(position, &data, version)?,
        ));
    }
    let action = action(kind, version)?;
    let mut out = Vec::new();
    write_position(position, version, &mut out)?;
    out.write_u8(action).ok()?;
    convert(kind, &mut data, version);
    put_id_and_position(&mut data, kind, position);
    write_item_nbt(Some(data), version, &mut out).ok()?;
    Some((play::BLOCK_ENTITY_DATA.to_id(version), out))
}

/// `ClientboundBlockEntityDataPacket` before 1.18.
fn action(kind: &str, version: JavaMinecraftVersion) -> Option<u8> {
    use JavaMinecraftVersion as V;

    let (action, since) = match kind {
        "mob_spawner" => (1, V::V_1_7_2),
        "command_block" => (2, V::V_1_7_2),
        "beacon" => (3, V::V_1_7_2),
        "skull" => (4, V::V_1_7_2),
        "conduit" => (5, V::V_1_13),
        "banner" => (6, V::V_1_8),
        "structure_block" => (7, V::V_1_9),
        "end_gateway" => (8, V::V_1_9),
        "sign" | "hanging_sign" => (9, V::V_1_9_3),
        "shulker_box" => (10, V::V_1_11),
        BED => (11, V::V_1_12),
        "jigsaw" => (12, V::V_1_14),
        "campfire" => (13, V::V_1_14),
        "beehive" => (14, V::V_1_15),
        _ => return None,
    };
    (version >= since).then_some(action)
}

fn write_position(
    position: BlockPos,
    version: JavaMinecraftVersion,
    out: &mut Vec<u8>,
) -> Option<()> {
    if version < JavaMinecraftVersion::V_1_8 {
        out.write_i32_be(position.0.x).ok()?;
        out.write_i16_be(position.0.y as i16).ok()?;
        return out.write_i32_be(position.0.z).ok();
    }
    out.write_i64_be(block_pos_to_version(position.as_long(), &version))
        .ok()
}

/// The lines of the front as components, plain text before 1.8.
fn sign_update(
    position: BlockPos,
    data: &NbtCompound,
    version: JavaMinecraftVersion,
) -> Option<Vec<u8>> {
    /// Vanilla disconnects for longer lines before 1.8.
    const MAX_LINE: usize = 15;

    let mut out = Vec::new();
    write_position(position, version, &mut out)?;
    let lines = data.get_compound("front_text")?.get_list("messages")?;
    for line in 0..4 {
        let line = lines
            .get(line)
            .map_or_else(TextComponent::empty, TextComponent::from_nbt);
        let line = if version < JavaMinecraftVersion::V_1_8 {
            let line = text::to_legacy_string(&line, &version, Locale::EnUs);
            line.chars().take(MAX_LINE).collect()
        } else {
            text::to_json(&line, &version)
        };
        out.write_string(&line).ok()?;
    }
    Some(out)
}

/// Writes the data of a block entity for clients since 1.18.
pub fn write_data(kind: u32, nbt: &[u8], version: JavaMinecraftVersion, out: &mut Vec<u8>) {
    use JavaMinecraftVersion as V;

    let kind = BLOCK_ENTITY_TYPES.get(kind as usize).copied();
    let changed_in = match kind {
        Some("decorated_pot") => V::V_26_3,
        Some("sign" | "hanging_sign" | "banner") => V::V_1_21_5,
        Some("skull" | "campfire") => V::V_1_20_5,
        _ => V::V_1_18,
    };
    if version < changed_in
        && let Some(kind) = kind
        && let Some(mut data) = read(nbt)
    {
        convert(kind, &mut data, version);
        return write_network_nbt(&Nbt::from(data).write_unnamed(), version, out);
    }
    write_network_nbt(nbt, version, out);
}

/// The data of a block entity in a chunk before 1.18, still to [`convert`]. `state` is its block.
#[must_use]
pub fn chunk_data(
    kind: &str,
    position: BlockPos,
    nbt: &[u8],
    state: u32,
    version: JavaMinecraftVersion,
) -> NbtCompound {
    let mut data = read(nbt).unwrap_or_default();
    if BlockEntityFormat::of(version) < BlockEntityFormat::V1_13 {
        put_state(&mut data, state, version);
    }
    put_id_and_position(&mut data, kind, position);
    data
}

fn put_id_and_position(data: &mut NbtCompound, kind: &str, position: BlockPos) {
    let id = if kind == "hanging_sign" { "sign" } else { kind };
    data.put_string("id", format!("minecraft:{id}"));
    data.put_int("x", position.0.x);
    data.put_int("y", position.0.y);
    data.put_int("z", position.0.z);
}

fn read(mut nbt: &[u8]) -> Option<NbtCompound> {
    match nbt.get_nbt_with_version(&pumpkin_data::packet::CURRENT_MC_VERSION) {
        Ok(Some(NbtTag::Compound(data))) => Some(data),
        _ => None,
    }
}

/// Rewrites the current data of a block entity for the client.
pub fn convert(kind: &str, data: &mut NbtCompound, version: JavaMinecraftVersion) {
    use JavaMinecraftVersion as V;

    match kind {
        "decorated_pot" if version < V::V_26_3 => sherds(data),
        "sign" | "hanging_sign" if version < V::V_1_21_5 => {
            for face in ["front_text", "back_text"] {
                sign_messages(data, face, version);
            }
            if version < V::V_1_20 {
                front_text(data);
            }
        }
        "banner" => {
            if version < V::V_1_21_5
                && let Some(name) = data.get("CustomName")
            {
                let name = text::to_json(&TextComponent::from_nbt(name), &version);
                data.put_string("CustomName", name);
            }
            if version < V::V_1_20_5 {
                patterns(data, version);
            }
        }
        "skull" if version < V::V_1_16 => skull_owner(data, "Owner", version),
        "skull" if version < V::V_1_20_5 => skull_owner(data, "SkullOwner", version),
        "campfire" if version < V::V_1_20_5 => {
            for item in compounds(data, "Items") {
                let count = item.get_numeric_int("count").unwrap_or(1);
                item.put_byte("Count", count as i8);
            }
        }
        _ => {}
    }
}

fn compounds<'a>(
    data: &'a mut NbtCompound,
    name: &str,
) -> impl Iterator<Item = &'a mut NbtCompound> {
    let list = match data.child_tags.get_mut(name) {
        Some(NbtTag::List(list)) => list.as_mut_slice(),
        _ => &mut [],
    };
    list.iter_mut().filter_map(|tag| match tag {
        NbtTag::Compound(compound) => Some(compound),
        _ => None,
    })
}

/// Item names before 26.3, bricks for the sides without a sherd.
fn sherds(data: &mut NbtCompound) {
    let Some(sherds) = data.get_compound("sherds") else {
        return;
    };
    let sides = ["back", "left", "right", "front"].map(|side| {
        let item = sherds
            .get_compound(side)
            .and_then(|item| item.get_string("id"));
        NbtTag::String(item.unwrap_or("minecraft:brick").into())
    });
    data.put_list("sherds", sides.into());
}

/// JSON strings before 1.21.5.
fn sign_messages(data: &mut NbtCompound, face: &str, version: JavaMinecraftVersion) {
    let Some(NbtTag::Compound(face)) = data.child_tags.get_mut(face) else {
        return;
    };
    for messages in ["messages", "filtered_messages"] {
        if let Some(NbtTag::List(lines)) = face.child_tags.get_mut(messages) {
            for line in lines {
                let json = text::to_json(&TextComponent::from_nbt(line), &version);
                *line = NbtTag::String(json.into());
            }
        }
    }
}

/// Signs have one side before 1.20.
fn front_text(data: &mut NbtCompound) {
    data.child_tags.remove("back_text");
    let Some(NbtTag::Compound(front)) = data.child_tags.remove("front_text") else {
        return;
    };
    for (messages, text) in [("messages", "Text"), ("filtered_messages", "FilteredText")] {
        for (line, message) in (1..).zip(front.get_list(messages).unwrap_or_default()) {
            data.put(&format!("{text}{line}"), message.clone());
        }
    }
    for (current, old) in [("color", "Color"), ("has_glowing_text", "GlowingText")] {
        if let Some(value) = front.get(current) {
            data.put(old, value.clone());
        }
    }
}

/// `ViaVersion`'s `BannerPatterns1_20_5`.
const PATTERNS: [(&str, &str); 41] = [
    ("base", "b"),
    ("square_bottom_left", "bl"),
    ("square_bottom_right", "br"),
    ("square_top_left", "tl"),
    ("square_top_right", "tr"),
    ("stripe_bottom", "bs"),
    ("stripe_top", "ts"),
    ("stripe_left", "ls"),
    ("stripe_right", "rs"),
    ("stripe_center", "cs"),
    ("stripe_middle", "ms"),
    ("stripe_downright", "drs"),
    ("stripe_downleft", "dls"),
    ("small_stripes", "ss"),
    ("cross", "cr"),
    ("straight_cross", "sc"),
    ("triangle_bottom", "bt"),
    ("triangle_top", "tt"),
    ("triangles_bottom", "bts"),
    ("triangles_top", "tts"),
    ("diagonal_left", "ld"),
    ("diagonal_up_right", "rd"),
    ("diagonal_up_left", "lud"),
    ("diagonal_right", "rud"),
    ("circle", "mc"),
    ("rhombus", "mr"),
    ("half_vertical", "vh"),
    ("half_horizontal", "hh"),
    ("half_vertical_right", "vhr"),
    ("half_horizontal_bottom", "hhb"),
    ("border", "bo"),
    ("curly_border", "cbo"),
    ("gradient", "gra"),
    ("gradient_up", "gru"),
    ("bricks", "bri"),
    ("globe", "glb"),
    ("creeper", "cre"),
    ("skull", "sku"),
    ("flower", "flo"),
    ("mojang", "moj"),
    ("piglin", "pig"),
];

/// Short names and colour ids before 1.20.5; patterns without one are left out.
pub fn patterns(data: &mut NbtCompound, version: JavaMinecraftVersion) {
    let Some(NbtTag::List(patterns)) = data.child_tags.remove("patterns") else {
        return;
    };
    let patterns = patterns.iter().filter_map(|layer| {
        let NbtTag::Compound(layer) = layer else {
            return None;
        };
        let pattern = layer.get_string("pattern")?;
        let pattern = pattern.strip_prefix("minecraft:").unwrap_or(pattern);
        let (_, short) = PATTERNS.iter().find(|(name, _)| *name == pattern)?;
        let color = layer.get_string("color")?;
        let color = DyeColor::ALL.iter().find(|dye| dye.name() == color)?;
        let mut old = NbtCompound::new();
        old.put_string("Pattern", (*short).to_owned());
        old.put_int("Color", color_id(color.id(), version));
        Some(NbtTag::Compound(old))
    });
    let patterns = patterns.collect();
    data.put_list("Patterns", patterns);
}

/// Banner colours count from black before 1.13.
#[must_use]
pub fn color_id(color: u8, version: JavaMinecraftVersion) -> i32 {
    let color = i32::from(color);
    if version < JavaMinecraftVersion::V_1_13 {
        15 - color
    } else {
        color
    }
}

/// Moves the profile of a head to `key`, in the form from before 1.20.5.
pub fn skull_owner(data: &mut NbtCompound, key: &str, version: JavaMinecraftVersion) {
    let Some(NbtTag::Compound(profile)) = data.child_tags.remove("profile") else {
        return;
    };
    let mut owner = NbtCompound::new();
    if let Some(name) = profile.get_string("name") {
        owner.put_string("Name", name.to_owned());
    }
    if let Some(id) = profile.get("id") {
        if version >= JavaMinecraftVersion::V_1_16 {
            owner.put("Id", id.clone());
        } else if let Some(id) = profile.get_uuid("id") {
            owner.put_string("Id", Uuid::to_string(&id));
        }
    }
    let mut properties = NbtCompound::new();
    for property in profile.get_list("properties").unwrap_or_default() {
        let NbtTag::Compound(property) = property else {
            continue;
        };
        let Some(name) = property.get_string("name") else {
            continue;
        };
        let mut old = NbtCompound::new();
        for (current, before) in [("value", "Value"), ("signature", "Signature")] {
            if let Some(value) = property.get(current) {
                old.put(before, value.clone());
            }
        }
        let mut values = properties.get_list(name).unwrap_or_default().to_vec();
        values.push(NbtTag::Compound(old));
        properties.put_list(name, values);
    }
    if !properties.is_empty() {
        owner.put_compound("Properties", properties);
    }
    data.put_compound(key, owner);
}

/// Puts what only the data tells before 1.13, and returns the type. `None` for other blocks.
fn put_state(
    data: &mut NbtCompound,
    state: u32,
    version: JavaMinecraftVersion,
) -> Option<&'static str> {
    let state = BlockStateId::new(u16::try_from(state).ok()?)?;
    let block = Block::from_state_id(state);
    let color = |suffix| {
        let color = block.name.strip_suffix(suffix)?;
        DyeColor::ALL.iter().find(|dye| dye.name() == color)
    };
    if let Some(color) = color("_bed") {
        data.put_int("color", i32::from(color.id()));
        return Some(BED);
    }
    if let Some(color) = color("_wall_banner").or_else(|| color("_banner")) {
        data.put_int("Base", color_id(color.id(), version));
        return Some("banner");
    }
    let kind = match block.name.replace("_wall", "").as_str() {
        "wither_skeleton_skull" => 1,
        "zombie_head" | "piglin_head" => 2,
        "player_head" => 3,
        "creeper_head" => 4,
        "dragon_head" if version >= JavaMinecraftVersion::V_1_9 => 5,
        "skeleton_skull" | "dragon_head" => 0,
        _ => return None,
    };
    data.put_byte("SkullType", kind);
    let rotation = block.properties(state).and_then(|properties| {
        properties
            .to_props()
            .into_iter()
            .find_map(|property| match property {
                Property::Rotation(rotation) => Some(rotation),
                _ => None,
            })
    });
    data.put_byte("Rot", rotation.unwrap_or(0) as i8);
    Some("skull")
}

#[cfg(test)]
mod tests {
    use JavaMinecraftVersion as V;

    use super::*;

    fn converted(kind: &str, data: &NbtCompound, version: V) -> NbtCompound {
        let mut data = data.clone();
        convert(kind, &mut data, version);
        data
    }

    fn text(data: &NbtCompound, name: &str) -> serde_json::Value {
        serde_json::from_str(data.get_string(name).unwrap()).unwrap()
    }

    fn compound(entries: &[(&str, NbtTag)]) -> NbtCompound {
        let mut compound = NbtCompound::new();
        for (name, value) in entries {
            compound.put(name, value.clone());
        }
        compound
    }

    fn string(value: &str) -> NbtTag {
        NbtTag::String(value.into())
    }

    fn sign() -> NbtCompound {
        let line = |text| {
            NbtTag::Compound(compound(&[
                ("text", string(text)),
                ("color", string("red")),
            ]))
        };
        let face = |text| {
            NbtTag::Compound(compound(&[
                (
                    "messages",
                    NbtTag::List(vec![line(text), string("b"), string(""), string("")]),
                ),
                ("color", string("blue")),
                ("has_glowing_text", NbtTag::Byte(1)),
            ]))
        };
        compound(&[
            ("front_text", face("a")),
            ("back_text", face("c")),
            ("is_waxed", NbtTag::Byte(0)),
        ])
    }

    #[test]
    fn signs_have_json_lines_before_1_21_5_and_one_side_before_1_20() {
        assert_eq!(converted("sign", &sign(), V::V_1_21_5), sign());

        let both_sides = converted("hanging_sign", &sign(), V::V_1_21_4);
        for (face, line) in [("front_text", "a"), ("back_text", "c")] {
            let lines = both_sides.get_compound(face).unwrap();
            let lines = lines.get_list("messages").unwrap();
            let NbtTag::String(first) = &lines[0] else {
                panic!("{lines:?}");
            };
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(first).unwrap(),
                serde_json::json!({"text": line, "color": "red"})
            );
        }

        let one_side = converted("sign", &sign(), V::V_1_19_4);
        assert_eq!(
            text(&one_side, "Text1"),
            serde_json::json!({"text": "a", "color": "red"})
        );
        assert!(one_side.get_string("Text4").is_some());
        assert_eq!(one_side.get_string("Color"), Some("blue"));
        assert_eq!(one_side.get_bool("GlowingText"), Some(true));
        assert!(!one_side.has("front_text") && !one_side.has("back_text"));
    }

    #[test]
    fn signs_have_their_own_packet_before_1_9_3() {
        let position = BlockPos::new(1, 64, -2);
        let (id, payload) = update("sign", position, sign(), V::V_1_7_6).unwrap();
        assert_eq!(id, 0x33);
        let expected = [
            &[0, 0, 0, 1, 0, 64, 0xFF, 0xFF, 0xFF, 0xFE][..],
            "\u{4}§ca\u{1}b\0\0".as_bytes(),
        ];
        // `§` takes two bytes, the colour code counts three with it
        assert_eq!(payload, expected.concat());

        // From a chunk
        let nbt = Nbt::from(sign()).write_unnamed();
        let data = chunk_data("sign", position, &nbt, 0, V::V_1_7_6);
        let from_chunk = update("sign", position, data, V::V_1_7_6);
        assert_eq!(from_chunk, Some((id, payload)));

        let (id, _) = update("sign", position, sign(), V::V_1_9).unwrap();
        assert_eq!(id, 0x46);
        let (id, payload) = update("sign", position, sign(), V::V_1_9_3).unwrap();
        assert_eq!((id, payload[8]), (0x09, 9));
    }

    #[test]
    fn banners_have_short_patterns_before_1_20_5() {
        let layer = |pattern, color| {
            NbtTag::Compound(compound(&[
                ("pattern", string(pattern)),
                ("color", string(color)),
            ]))
        };
        let patterns = vec![
            layer("minecraft:creeper", "white"),
            layer("minecraft:not_a_pattern", "white"),
            layer("minecraft:border", "red"),
        ];
        let banner = compound(&[("patterns", NbtTag::List(patterns))]);
        let old = |name, color| {
            NbtTag::Compound(compound(&[
                ("Pattern", string(name)),
                ("Color", NbtTag::Int(color)),
            ]))
        };
        for (version, white, red) in [(V::V_1_20_3, 0, 14), (V::V_1_12_2, 15, 1)] {
            assert_eq!(
                converted("banner", &banner, version),
                compound(&[(
                    "Patterns",
                    NbtTag::List(vec![old("cre", white), old("bo", red)])
                )])
            );
        }
        assert_eq!(converted("banner", &banner, V::V_1_20_5), banner);
    }

    #[test]
    fn heads_have_an_owner_before_1_20_5() {
        let property = compound(&[("name", string("textures")), ("value", string("abc"))]);
        let id = NbtTag::IntArray(vec![0x0692_0a5a, 0x1234_4567, -0x7654_3211, 1]);
        let profile = compound(&[
            ("name", string("Steve")),
            ("id", id.clone()),
            ("properties", NbtTag::List(vec![NbtTag::Compound(property)])),
        ]);
        let head = compound(&[("profile", NbtTag::Compound(profile))]);
        let owner = |id: NbtTag| {
            let textures = compound(&[("Value", string("abc"))]);
            let properties =
                compound(&[("textures", NbtTag::List(vec![NbtTag::Compound(textures)]))]);
            NbtTag::Compound(compound(&[
                ("Name", string("Steve")),
                ("Id", id),
                ("Properties", NbtTag::Compound(properties)),
            ]))
        };
        assert_eq!(
            converted("skull", &head, V::V_1_16),
            compound(&[("SkullOwner", owner(id))])
        );
        assert_eq!(
            converted("skull", &head, V::V_1_15_2),
            compound(&[(
                "Owner",
                owner(string("06920a5a-1234-4567-89ab-cdef00000001"))
            )])
        );
    }

    #[test]
    fn pots_have_item_names_before_26_3() {
        let sherd = compound(&[("id", string("minecraft:angler_pottery_sherd"))]);
        let sherds = compound(&[("left", NbtTag::Compound(sherd))]);
        let pot = compound(&[("sherds", NbtTag::Compound(sherds))]);
        assert_eq!(
            converted("decorated_pot", &pot, V::V_26_2),
            compound(&[(
                "sherds",
                NbtTag::List(vec![
                    string("minecraft:brick"),
                    string("minecraft:angler_pottery_sherd"),
                    string("minecraft:brick"),
                    string("minecraft:brick"),
                ])
            )])
        );
    }

    #[test]
    fn blocks_say_what_they_are_in_their_data_before_1_13() {
        let data = |block: &Block, state: usize, version| {
            let mut data = NbtCompound::new();
            let state = u32::from(block.states[state].id.as_u16());
            put_state(&mut data, state, version).map(|kind| (kind, data))
        };
        let banner = |base| compound(&[("Base", NbtTag::Int(base))]);
        let skull = |kind, rotation| {
            compound(&[
                ("SkullType", NbtTag::Byte(kind)),
                ("Rot", NbtTag::Byte(rotation)),
            ])
        };
        let version = V::V_1_12_2;
        assert_eq!(
            data(&Block::RED_BED, 3, version),
            Some((BED, compound(&[("color", NbtTag::Int(14))])))
        );
        assert_eq!(
            data(&Block::WHITE_WALL_BANNER, 0, version),
            Some(("banner", banner(15)))
        );
        assert_eq!(
            data(&Block::LIGHT_BLUE_BANNER, 5, version),
            Some(("banner", banner(12)))
        );
        assert_eq!(
            data(&Block::CREEPER_WALL_HEAD, 0, version),
            Some(("skull", skull(4, 0)))
        );
        assert_eq!(data(&Block::PISTON_HEAD, 0, version), None);
        // 1.8 has no dragon heads
        assert_eq!(
            data(&Block::DRAGON_HEAD, 0, V::V_1_8),
            Some(("skull", skull(0, 0)))
        );

        let bed = u32::from(Block::RED_BED.states[0].id.as_u16());
        assert!(state_update(BlockPos::new(0, 0, 0), bed, V::V_1_12_2).is_some());
        assert_eq!(state_update(BlockPos::new(0, 0, 0), bed, V::V_1_11), None);
        assert_eq!(state_update(BlockPos::new(0, 0, 0), bed, V::V_1_13), None);
    }
}
