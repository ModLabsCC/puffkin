//! `MAP_ITEM_DATA`.

use std::sync::LazyLock;

use puffkin_data::{
    map_color::MapColor, map_decoration::MapDecorationType, packet::CURRENT_MC_VERSION,
};
use puffkin_protocol::{
    VarInt,
    ser::{NetworkReadExt, NetworkReadSliceExt, NetworkWriteExt},
};
use puffkin_util::{text::TextComponent, version::JavaMinecraftVersion};

use crate::legacy::LegacyWriteExt;

eras! {
    pub enum MapFormat {
        /// A packet for each column, the icons and the scale.
        V1_7 = V_1_7_2,
        /// Everything in one packet, type and direction of an icon in one byte.
        V1_8 = V_1_8,
        /// Whether players are tracked.
        V1_9 = V_1_9,
        /// Var int icon types, icon names.
        V1_13 = V_1_13,
        /// Whether the map is locked.
        V1_14 = V_1_14,
        /// Optional icons instead of the tracking flag; same as 26.4.
        V1_17 = V_1_17,
    }
}

/// Last icon type of clients before 1.13.
const LAST_PACKED_ICON: u32 = MapDecorationType::MONUMENT.id;

/// Shades of each map color, as `multiplier / 255` of vanilla's `MapColor.Brightness`.
const SHADES: [u32; 4] = [180, 220, 255, 135];

/// Map colors the client has, without their shades.
fn color_count(version: JavaMinecraftVersion) -> u8 {
    use JavaMinecraftVersion as V;
    if version < V::V_1_12 {
        MapColor::TERRACOTTA_WHITE.id
    } else if version < V::V_1_16 {
        MapColor::CRIMSON_NYLIUM.id
    } else if version < V::V_1_17 {
        MapColor::DEEPSLATE.id
    } else {
        MapColor::GLOW_LICHEN.id + 1
    }
}

fn shaded(color: u8) -> [i32; 3] {
    let shade = SHADES[usize::from(color % 4)];
    let rgb = MapColor::from_id(color / 4).map_or((0, 0, 0), |color| color.rgb);
    <[u8; 3]>::from(rgb).map(|channel| (u32::from(channel) * shade / 255) as i32)
}

/// Every shaded color as the nearest one of a client with `count` colors.
fn nearest_colors(count: u8) -> [u8; 256] {
    let first_new = usize::from(count) * 4;
    // The first color is transparent
    let known: Vec<(u8, [i32; 3])> = (4..=u8::MAX)
        .take_while(|&color| usize::from(color) < first_new)
        .map(|color| (color, shaded(color)))
        .collect();
    std::array::from_fn(|color| {
        let color = color as u8;
        if usize::from(color) < first_new {
            return color;
        }
        let wanted = shaded(color);
        known
            .iter()
            .min_by_key(|(_, rgb)| {
                rgb.iter()
                    .zip(wanted)
                    .map(|(a, b)| (a - b).pow(2))
                    .sum::<i32>()
            })
            .map_or(0, |(color, _)| *color)
    })
}

/// The client's colors by the current ones, `None` if it knows them all.
fn colors(version: JavaMinecraftVersion) -> Option<&'static [u8; 256]> {
    static BEFORE_1_12: LazyLock<[u8; 256]> =
        LazyLock::new(|| nearest_colors(color_count(JavaMinecraftVersion::V_1_11)));
    static BEFORE_1_16: LazyLock<[u8; 256]> =
        LazyLock::new(|| nearest_colors(color_count(JavaMinecraftVersion::V_1_15)));
    static BEFORE_1_17: LazyLock<[u8; 256]> =
        LazyLock::new(|| nearest_colors(color_count(JavaMinecraftVersion::V_1_16)));

    use JavaMinecraftVersion as V;
    if version < V::V_1_12 {
        Some(&BEFORE_1_12)
    } else if version < V::V_1_16 {
        Some(&BEFORE_1_16)
    } else if version < V::V_1_17 {
        Some(&BEFORE_1_17)
    } else {
        None
    }
}

/// The nearest icon the client has, as `ViaBackwards` maps them.
fn icon_type(icon: u32, version: JavaMinecraftVersion) -> u32 {
    use JavaMinecraftVersion as V;
    let mut icon = icon;
    if version < V::V_26_3 && icon > MapDecorationType::TRIAL_CHAMBERS.id {
        icon = MapDecorationType::TARGET_X.id;
    }
    if version < V::V_1_20_5 && icon == MapDecorationType::TRIAL_CHAMBERS.id {
        icon = MapDecorationType::JUNGLE_TEMPLE.id;
    }
    if version < V::V_1_20_2 && icon > MapDecorationType::RED_X.id {
        icon = MapDecorationType::TARGET_X.id;
    }
    icon
}

struct Icon {
    kind: u32,
    x: i8,
    z: i8,
    direction: i8,
    name: Option<TextComponent>,
}

fn read_icon(read: &mut &[u8]) -> Option<Icon> {
    Some(Icon {
        kind: u32::try_from(read.get_var_int().ok()?.0).ok()?,
        x: read.get_i8().ok()?,
        z: read.get_i8().ok()?,
        direction: read.get_i8().ok()?,
        name: read
            .get_option(|read| read.get_component(&CURRENT_MC_VERSION))
            .ok()?,
    })
}

fn write_icon(icon: &Icon, version: JavaMinecraftVersion, out: &mut Vec<u8>) -> Option<()> {
    if MapFormat::of(version) < MapFormat::V1_13 {
        let direction = (icon.direction & 0xF) as u8;
        out.write_u8((icon.kind as u8) << 4 | direction).ok()?;
        out.write_i8(icon.x).ok()?;
        return out.write_i8(icon.z).ok();
    }
    out.write_var_int(&VarInt(icon.kind as i32)).ok()?;
    out.write_i8(icon.x).ok()?;
    out.write_i8(icon.z).ok()?;
    out.write_i8(icon.direction).ok()?;
    out.write_bool(icon.name.is_some()).ok()?;
    if let Some(name) = &icon.name {
        out.write_component_legacy(name, &version).ok()?;
    }
    Some(())
}

/// `MAP_ITEM_DATA`.
// TODO: 1.7
pub fn map_from_current(mut payload: &[u8], version: JavaMinecraftVersion) -> Option<Vec<u8>> {
    let format = MapFormat::of(version);
    if format == MapFormat::V1_7 {
        return None;
    }
    let map_id = payload.get_var_int().ok()?;
    let scale = payload.get_i8().ok()?;
    let locked = payload.get_bool().ok()?;
    let icons = if payload.get_bool().ok()? {
        let count = payload.get_var_int().ok()?.0;
        let mut icons = (0..count)
            .map(|_| read_icon(&mut payload))
            .collect::<Option<Vec<_>>>()?;
        for icon in &mut icons {
            icon.kind = icon_type(icon.kind, version);
        }
        if format < MapFormat::V1_13 {
            icons.retain(|icon| icon.kind <= LAST_PACKED_ICON);
        }
        Some(icons)
    } else {
        None
    };

    let mut out = Vec::with_capacity(payload.len() + VarInt::MAX_SIZE.get());
    out.write_var_int(&map_id).ok()?;
    out.write_i8(scale).ok()?;
    if (MapFormat::V1_9..MapFormat::V1_17).contains(&format) {
        out.write_bool(icons.is_some()).ok()?;
    }
    if format >= MapFormat::V1_14 {
        out.write_bool(locked).ok()?;
    }
    if format >= MapFormat::V1_17 {
        out.write_bool(icons.is_some()).ok()?;
    }
    if icons.is_some() || format < MapFormat::V1_17 {
        let icons = icons.unwrap_or_default();
        out.write_var_int(&VarInt(icons.len() as i32)).ok()?;
        for icon in &icons {
            write_icon(icon, version, &mut out)?;
        }
    }

    let columns = payload.get_u8().ok()?;
    out.write_u8(columns).ok()?;
    if columns > 0 {
        // Rows and position
        let (area, mut rest) = payload.split_at_checked(3)?;
        out.extend_from_slice(area);
        let len = rest.get_var_int().ok()?;
        out.write_var_int(&len).ok()?;
        let pixels = rest.get(..usize::try_from(len.0).ok()?)?;
        match colors(version) {
            Some(colors) => out.extend(pixels.iter().map(|&color| colors[usize::from(color)])),
            None => out.extend_from_slice(pixels),
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use puffkin_protocol::{
        ClientPacket,
        java::client::play::{CMapItemData, MapIcon, MapPatch},
    };

    use super::*;

    fn map(icons: &[MapIcon], colors: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let patch = MapPatch::new(colors.len() as u8, 1, 4, 5, colors);
        CMapItemData::new(VarInt(9), 2, true, true, Some(icons), Some(patch))
            .write_packet_data(&mut out, &CURRENT_MC_VERSION)
            .unwrap();
        out
    }

    #[test]
    fn icons_are_packed_before_1_13() {
        let icon = |icon_type: &MapDecorationType, name| {
            MapIcon::new(VarInt(icon_type.id as i32), 1, 2, 3, name)
        };
        let icons = [
            icon(&MapDecorationType::FRAME, None),
            icon(&MapDecorationType::RED_X, Some(TextComponent::text("Hi"))),
        ];
        let current = map(&icons, &[7]);
        let translate = |version| map_from_current(&current, version).unwrap();
        // One icon of type 1 with direction 3, then one pixel
        let icon_and_pixel = [1, 0x13, 1, 2, 1, 1, 4, 5, 1, 7];
        assert_eq!(
            translate(JavaMinecraftVersion::V_1_8),
            [&[9, 2], &icon_and_pixel[..]].concat()
        );
        assert_eq!(
            translate(JavaMinecraftVersion::V_1_12_2),
            [&[9, 2, 1], &icon_and_pixel[..]].concat()
        );
        assert_eq!(
            translate(JavaMinecraftVersion::V_1_16_4),
            [
                &[9, 2, 1, 1, 2, 1, 1, 2, 3, 0, 26, 1, 2, 3, 1][..],
                b"\x04\"Hi\"",
                &[1, 1, 4, 5, 1, 7],
            ]
            .concat()
        );
        assert_eq!(translate(JavaMinecraftVersion::V_1_21), current);
    }

    #[test]
    fn missing_colors_become_similar_ones() {
        let white_terracotta = MapColor::TERRACOTTA_WHITE.id * 4 + 2;
        let color = |version| {
            let map = map_from_current(&map(&[], &[white_terracotta]), version).unwrap();
            *map.last().unwrap()
        };
        assert_eq!(color(JavaMinecraftVersion::V_1_12), white_terracotta);
        // What ViaBackwards uses too
        assert_eq!(color(JavaMinecraftVersion::V_1_11), 56);
    }
}
