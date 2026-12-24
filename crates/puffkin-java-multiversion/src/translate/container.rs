//! Open containers besides their items: data, closing and the screens of mounts.

use puffkin_data::{entity::EntityType, packet::CURRENT_MC_VERSION, screen::WindowType};
use puffkin_protocol::{
    VarInt,
    ser::{NetworkReadExt, NetworkWriteExt},
};
use puffkin_util::{text::TextComponent, translation::Locale, version::JavaMinecraftVersion};

use crate::legacy::{LegacyWriteExt, ids::clientbound::play, text};
use crate::translate::{enchantment, menu};

eras! {
    pub enum MountScreenFormat {
        /// `OPEN_SCREEN` with a byte type and the mount.
        V1_7 = V_1_7_2,
        /// `OPEN_SCREEN` with a named type and the mount.
        V1_8 = V_1_8,
        /// A packet of its own, with the slot count.
        V1_14 = V_1_14,
        /// Columns of a chest instead; same as 26.4.
        V1_21 = V_1_21,
    }
}

/// Rows of a mount's chest.
const MOUNT_CHEST_ROWS: i32 = 3;

const ENCHANTMENTS: usize = 3;
/// First of the enchanting table's enchantment hints, followed by their levels.
const FIRST_ENCHANTMENT: i16 = 4;
const FIRST_ENCHANTMENT_LEVEL: i16 = FIRST_ENCHANTMENT + ENCHANTMENTS as i16;
const LAST_ENCHANTMENT_LEVEL: i16 = FIRST_ENCHANTMENT_LEVEL + ENCHANTMENTS as i16 - 1;
const NO_ENCHANTMENT: i16 = -1;

/// Brewing time and fuel, the data of a brewing stand before 26.3.
const BREWING_STAND_DATA: i16 = 2;

/// The container the client has open, which tells what its data means.
pub struct OpenMenu {
    menu: Option<WindowType>,
    /// Enchantment hints and their levels, which clients before 1.9 get together.
    enchantments: [i16; ENCHANTMENTS],
    levels: [i16; ENCHANTMENTS],
}

impl Default for OpenMenu {
    fn default() -> Self {
        Self {
            menu: None,
            enchantments: [NO_ENCHANTMENT; ENCHANTMENTS],
            levels: [NO_ENCHANTMENT; ENCHANTMENTS],
        }
    }
}

impl OpenMenu {
    /// Remembers the menu of a current `OPEN_SCREEN`.
    pub fn open(&mut self, mut payload: &[u8]) {
        *self = Self {
            menu: payload
                .get_var_int()
                .and_then(|_container_id| payload.get_var_int())
                .ok()
                .and_then(|menu| menu::window_type(menu.0)),
            ..Self::default()
        };
    }
}

/// `CONTAINER_CLOSE`.
pub fn close_from_current(mut payload: &[u8], version: JavaMinecraftVersion) -> Option<Vec<u8>> {
    let container_id = payload.get_container_id(&CURRENT_MC_VERSION).ok()?;
    let mut out = Vec::new();
    out.write_container_id_legacy(&container_id, &version)
        .ok()?;
    Some(out)
}

/// `CONTAINER_SET_DATA`. Clients fail on data their menu doesn't have.
pub fn set_data_from_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
    open: &mut OpenMenu,
) -> Option<Vec<u8>> {
    let container_id = payload.get_container_id(&CURRENT_MC_VERSION).ok()?;
    let property = payload.get_i16_be().ok()?;
    let value = payload.get_i16_be().ok()?;
    let (property, value) = match open.menu {
        Some(WindowType::BrewingStand)
            if version < JavaMinecraftVersion::V_26_3 && property >= BREWING_STAND_DATA =>
        {
            return None;
        }
        Some(WindowType::Smithing) if version < JavaMinecraftVersion::V_1_21_2 => return None,
        Some(WindowType::Enchantment) => enchanting_data(property, value, version, open)?,
        Some(WindowType::Furnace) if version < JavaMinecraftVersion::V_1_8 => {
            // Cooking progress, burn time left and in total, the time to cook being fixed
            let property = match property {
                0 | 1 => property + 1,
                2 => 0,
                _ => return None,
            };
            (property, value)
        }
        _ => (property, value),
    };
    let mut out = Vec::new();
    out.write_container_id_legacy(&container_id, &version)
        .ok()?;
    out.write_i16_be(property).ok()?;
    out.write_i16_be(value).ok()?;
    Some(out)
}

fn enchanting_data(
    property: i16,
    value: i16,
    version: JavaMinecraftVersion,
    open: &mut OpenMenu,
) -> Option<(i16, i16)> {
    let option = match property {
        FIRST_ENCHANTMENT..FIRST_ENCHANTMENT_LEVEL => {
            let option = property - FIRST_ENCHANTMENT;
            let hint = enchantment::client_id(value, version).unwrap_or(NO_ENCHANTMENT);
            open.enchantments[option as usize] = hint;
            option
        }
        FIRST_ENCHANTMENT_LEVEL..=LAST_ENCHANTMENT_LEVEL => {
            let option = property - FIRST_ENCHANTMENT_LEVEL;
            open.levels[option as usize] = value;
            option
        }
        _ => return Some((property, value)),
    };
    let hint = open.enchantments[option as usize];
    let level = open.levels[option as usize];
    if version >= JavaMinecraftVersion::V_1_9 {
        let value = if property < FIRST_ENCHANTMENT_LEVEL {
            hint
        } else {
            value
        };
        return Some((property, value));
    }
    if version < JavaMinecraftVersion::V_1_8 {
        return None;
    }
    let packed = if hint == NO_ENCHANTMENT || level == NO_ENCHANTMENT {
        NO_ENCHANTMENT
    } else {
        level << 8 | hint
    };
    Some((FIRST_ENCHANTMENT + option, packed))
}

/// `MOUNT_SCREEN_OPEN`. `mount` gives the type of an entity by its id.
pub fn mount_screen_from_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
    mount: impl FnOnce(i32) -> Option<&'static EntityType>,
) -> Option<(i32, Vec<u8>)> {
    let format = MountScreenFormat::of(version);
    let container_id = payload.get_container_id(&CURRENT_MC_VERSION).ok()?;
    let columns = payload.get_var_int().ok()?.0;
    let entity_id = payload.get_i32_be().ok()?;
    let chest = columns.checked_mul(MOUNT_CHEST_ROWS)?;

    let mut out = Vec::new();
    out.write_container_id_legacy(&container_id, &version)
        .ok()?;
    if format >= MountScreenFormat::V1_14 {
        let slots = if format == MountScreenFormat::V1_21 {
            columns
        } else {
            // With the saddle
            chest.checked_add(1)?
        };
        out.write_var_int(&VarInt(slots)).ok()?;
        out.write_i32_be(entity_id).ok()?;
        return Some((play::MOUNT_SCREEN_OPEN.to_id(version), out));
    }

    let name = format!("entity.minecraft.{}", mount(entity_id)?.resource_name);
    #[expect(deprecated, reason = "the macro needs a fixed key")]
    let title = TextComponent::translate(name, []);
    // With saddle and armor
    let slots = u8::try_from(chest.checked_add(2)?).ok()?;
    if format == MountScreenFormat::V1_7 {
        const HORSE: u8 = 11;
        out.write_u8(HORSE).ok()?;
        out.write_string(&text::to_legacy_string(&title, &version, Locale::EnUs))
            .ok()?;
        out.write_u8(slots).ok()?;
        out.write_bool(true).ok()?;
    } else {
        out.write_string("EntityHorse").ok()?;
        out.write_component_legacy(&title, &version).ok()?;
        out.write_u8(slots).ok()?;
    }
    out.write_i32_be(entity_id).ok()?;
    Some((play::OPEN_SCREEN.to_id(version), out))
}
