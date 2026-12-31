//! `PLAYER_INFO_UPDATE` and `PLAYER_INFO_REMOVE`, both `PLAYER_INFO` before 1.19.3.

use crate::legacy::{LegacyWriteExt, text::to_legacy_string};
use puffkin_protocol::{
    Property, VarInt,
    java::client::play::{CPlayerInfoUpdate, InitChat, Player, PlayerAction, PlayerInfoFlags},
    ser::{NetworkReadExt, NetworkReadSliceExt, NetworkWriteExt, ReadingError},
};
use puffkin_util::{text::TextComponent, translation::Locale, version::JavaMinecraftVersion};
use rustc_hash::FxHashMap;

eras! {
    pub enum PlayerInfoFormat {
        /// Single-entry string + online + i16 ping packet.
        V1_7 = V_1_7_2,
        /// Action `VarInt` (0..=4) + UUID entry list.
        V1_8 = V_1_8,
        /// Action bit set, which core's writer masks per version.
        V1_19_3 = V_1_19_3,
    }
}

/// One player's actions, owned so the borrowed `PlayerAction`s can point into it.
struct Entry {
    uuid: uuid::Uuid,
    add: Option<(Box<str>, Vec<Property>)>,
    chat: Option<Option<InitChat>>,
    game_mode: Option<i32>,
    listed: Option<bool>,
    latency: Option<i32>,
    display_name: Option<Option<TextComponent>>,
    list_order: Option<i32>,
    hat: Option<bool>,
}

fn read_entry(read: &mut &[u8], flags: PlayerInfoFlags) -> Option<Entry> {
    let uuid = read.get_uuid().ok()?;
    let add = if flags.contains(PlayerInfoFlags::ADD_PLAYER) {
        let name = read.get_str().ok()?;
        let properties = read
            .get_list(|read| {
                Ok(Property {
                    name: read.get_str()?,
                    value: read.get_str()?,
                    signature: read.get_option(puffkin_protocol::ser::NetworkReadExt::get_str)?,
                })
            })
            .ok()?;
        Some((name, properties))
    } else {
        None
    };
    let chat = if flags.contains(PlayerInfoFlags::INITIALIZE_CHAT) {
        Some(
            read.get_option(|read| {
                let session_id = read.get_uuid()?;
                let expires_at = read.get_i64_be()?;
                let key_len = read.get_var_int()?.0 as usize;
                let public_key = read.read_slice_borrowed(key_len)?.into();
                let signature_len = read.get_var_int()?.0 as usize;
                let signature = read.read_slice_borrowed(signature_len)?.into();
                Ok(InitChat {
                    session_id,
                    expires_at,
                    public_key,
                    signature,
                })
            })
            .ok()?,
        )
    } else {
        None
    };
    let game_mode = flags
        .contains(PlayerInfoFlags::UPDATE_GAME_MODE)
        .then(|| read.get_var_int().map(|v| v.0))
        .transpose()
        .ok()?;
    let listed = flags
        .contains(PlayerInfoFlags::UPDATE_LISTED)
        .then(|| read.get_bool())
        .transpose()
        .ok()?;
    let latency = flags
        .contains(PlayerInfoFlags::UPDATE_LATENCY)
        .then(|| read.get_var_int().map(|v| v.0))
        .transpose()
        .ok()?;
    let display_name = flags
        .contains(PlayerInfoFlags::UPDATE_DISPLAY_NAME)
        .then(|| {
            read.get_option(|read| read.get_component(&puffkin_data::packet::CURRENT_MC_VERSION))
        })
        .transpose()
        .ok()?;
    let list_order = flags
        .contains(PlayerInfoFlags::UPDATE_LIST_PRIORITY)
        .then(|| read.get_var_int().map(|v| v.0))
        .transpose()
        .ok()?;
    let hat = flags
        .contains(PlayerInfoFlags::UPDATE_HAT)
        .then(|| read.get_bool())
        .transpose()
        .ok()?;
    Some(Entry {
        uuid,
        add,
        chat,
        game_mode,
        listed,
        latency,
        display_name,
        list_order,
        hat,
    })
}

/// The actions present in `entry` ->  the writer orders them by flag.
fn actions(entry: &Entry) -> Vec<PlayerAction<'_>> {
    let mut actions = Vec::new();
    if let Some((name, properties)) = &entry.add {
        actions.push(PlayerAction::AddPlayer { name, properties });
    }
    if let Some(chat) = &entry.chat {
        actions.push(PlayerAction::InitializeChat(chat.as_ref().map(|chat| {
            InitChat {
                session_id: chat.session_id,
                expires_at: chat.expires_at,
                public_key: chat.public_key.clone(),
                signature: chat.signature.clone(),
            }
        })));
    }
    if let Some(game_mode) = entry.game_mode {
        actions.push(PlayerAction::UpdateGameMode(game_mode.into()));
    }
    if let Some(listed) = entry.listed {
        actions.push(PlayerAction::UpdateListed(listed));
    }
    if let Some(latency) = entry.latency {
        actions.push(PlayerAction::UpdateLatency(latency.into()));
    }
    if let Some(display_name) = &entry.display_name {
        actions.push(PlayerAction::UpdateDisplayName(display_name.as_ref()));
    }
    if let Some(order) = entry.list_order {
        actions.push(PlayerAction::UpdateListOrder(order.into()));
    }
    if let Some(hat) = entry.hat {
        actions.push(PlayerAction::UpdateHat(hat));
    }
    actions
}

fn read_update(mut payload: &[u8]) -> Option<(PlayerInfoFlags, Vec<Entry>)> {
    let flags = PlayerInfoFlags::from_bits_retain(payload.get_u8().ok()?);
    let entries = payload
        .get_list(|read| {
            read_entry(read, flags).ok_or_else(|| ReadingError::Message("player".into()))
        })
        .ok()?;
    Some((flags, entries))
}

/// The UUIDs in a `PLAYER_INFO_UPDATE`.
#[must_use]
pub fn listed_players(payload: &[u8]) -> Option<Vec<uuid::Uuid>> {
    let (_, entries) = read_update(payload)?;
    Some(entries.into_iter().map(|entry| entry.uuid).collect())
}

/// `PLAYER_INFO_UPDATE` since 1.19.3: drops the list order before 1.21.2 and the hat before 1.21.4,
/// display names as JSON before 1.20.3.
pub fn player_info_update_from_current(
    payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<Vec<u8>> {
    let (flags, entries) = read_update(payload)?;
    let actions: Vec<_> = entries.iter().map(actions).collect();
    let players: Vec<_> = entries
        .iter()
        .zip(&actions)
        .map(|(entry, actions)| Player {
            uuid: entry.uuid,
            actions,
        })
        .collect();
    super::legacy_bytes(&CPlayerInfoUpdate::new(flags.bits(), &players), version)
}

/// `PLAYER_INFO_UPDATE` as the `PLAYER_INFO` packets of a client before 1.19.3.
pub fn player_infos_from_current(
    payload: &[u8],
    version: JavaMinecraftVersion,
    profiles: &mut Profiles,
) -> Option<Vec<Vec<u8>>> {
    let (flags, entries) = read_update(payload)?;
    if PlayerInfoFormat::of(version) == PlayerInfoFormat::V1_7 {
        return Some(profiles.update(entries));
    }
    // A new player's packet has all of it
    if flags.contains(PlayerInfoFlags::ADD_PLAYER) {
        return Some(vec![write_added_players(&entries, version)?]);
    }
    let mut packets = Vec::new();
    if flags.contains(PlayerInfoFlags::UPDATE_GAME_MODE) {
        packets.push(write_action(ACTION_GAME_MODE, &entries, |entry, out| {
            out.write_var_int(&VarInt(entry.game_mode?)).ok()
        })?);
    }
    if flags.contains(PlayerInfoFlags::UPDATE_LATENCY) {
        packets.push(write_action(ACTION_LATENCY, &entries, |entry, out| {
            out.write_var_int(&VarInt(entry.latency?)).ok()
        })?);
    }
    if flags.contains(PlayerInfoFlags::UPDATE_DISPLAY_NAME) {
        packets.push(write_action(
            ACTION_DISPLAY_NAME,
            &entries,
            |entry, out| write_display_name(entry, version, out),
        )?);
    }
    Some(packets)
}

/// `PLAYER_INFO_REMOVE` as the `PLAYER_INFO` packets of a client before 1.19.3.
pub fn removed_player_infos_from_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
    profiles: &mut Profiles,
) -> Option<Vec<Vec<u8>>> {
    if PlayerInfoFormat::of(version) == PlayerInfoFormat::V1_7 {
        let removed = payload.get_list(NetworkReadExt::get_uuid).ok()?;
        return Some(profiles.remove(&removed));
    }
    let mut out = Vec::with_capacity(1 + payload.len());
    out.write_var_int(&VarInt(ACTION_REMOVE)).ok()?;
    out.extend_from_slice(payload);
    Some(vec![out])
}

const ACTION_ADD: i32 = 0;
const ACTION_GAME_MODE: i32 = 1;
const ACTION_LATENCY: i32 = 2;
const ACTION_DISPLAY_NAME: i32 = 3;
const ACTION_REMOVE: i32 = 4;

/// The longest name clients before 1.19.3 read, and the longest list entry in 1.7.
const MAX_NAME_LENGTH: usize = 16;

fn truncate_chars(s: &str, max_chars: usize) -> &str {
    match s.char_indices().nth(max_chars) {
        Some((idx, _)) => &s[..idx],
        None => s,
    }
}

fn write_action(
    action: i32,
    entries: &[Entry],
    write: impl Fn(&Entry, &mut Vec<u8>) -> Option<()>,
) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    out.write_var_int(&VarInt(action)).ok()?;
    out.write_var_int(&VarInt(entries.len() as i32)).ok()?;
    for entry in entries {
        out.write_uuid(&entry.uuid).ok()?;
        write(entry, &mut out)?;
    }
    Some(out)
}

fn write_display_name(
    entry: &Entry,
    version: JavaMinecraftVersion,
    out: &mut Vec<u8>,
) -> Option<()> {
    let name = entry.display_name.as_ref().and_then(Option::as_ref);
    out.write_option(&name, |w, name| w.write_component_legacy(name, &version))
        .ok()
}

fn write_added_players(entries: &[Entry], version: JavaMinecraftVersion) -> Option<Vec<u8>> {
    write_action(ACTION_ADD, entries, |entry, out| {
        let (name, properties) = entry.add.as_ref()?;
        out.write_string(truncate_chars(name, MAX_NAME_LENGTH))
            .ok()?;
        out.write_list(properties, |w, prop| {
            w.write_string(&prop.name)?;
            w.write_string(&prop.value)?;
            w.write_option(&prop.signature, |w, sig| w.write_string(sig))
        })
        .ok()?;
        out.write_var_int(&VarInt(entry.game_mode.unwrap_or(0)))
            .ok()?;
        out.write_var_int(&VarInt(entry.latency.unwrap_or(0)))
            .ok()?;
        write_display_name(entry, version, out)?;
        if version >= JavaMinecraftVersion::V_1_19 {
            out.write_bool(false).ok()?; // no public key
        }
        Some(())
    })
}

/// A player in the list of a 1.7 client.
struct Profile {
    name: Box<str>,
    properties: Vec<Property>,
    display_name: Option<TextComponent>,
    listed: bool,
    latency: i32,
}

impl Profile {
    /// 1.7 knows list entries by their text.
    fn list_entry(&self) -> Option<String> {
        if !self.listed {
            return None;
        }
        let version = JavaMinecraftVersion::V_1_7_6;
        let display_name = self
            .display_name
            .as_ref()
            .map(|name| to_legacy_string(name, &version, Locale::EnUs));
        let entry = display_name.as_deref().unwrap_or(&self.name);
        Some(truncate_chars(entry, MAX_NAME_LENGTH).to_string())
    }
}

/// The players a 1.7 client was told about. It gets their name and skin with the spawn, and one
/// packet for each entry of the player list.
#[derive(Default)]
pub struct Profiles(FxHashMap<uuid::Uuid, Profile>);

impl Profiles {
    fn update(&mut self, entries: Vec<Entry>) -> Vec<Vec<u8>> {
        let mut packets = Vec::new();
        for entry in entries {
            let before = self.0.get(&entry.uuid).and_then(Profile::list_entry);
            if let Some((name, properties)) = entry.add {
                let profile = Profile {
                    name: truncate_chars(&name, MAX_NAME_LENGTH).into(),
                    properties,
                    display_name: None,
                    listed: false,
                    latency: 0,
                };
                self.0.insert(entry.uuid, profile);
            }
            let Some(profile) = self.0.get_mut(&entry.uuid) else {
                continue;
            };
            let latency = entry.latency.unwrap_or(profile.latency);
            let latency_changed = latency != profile.latency;
            profile.latency = latency;
            if let Some(display_name) = entry.display_name {
                profile.display_name = display_name;
            }
            if let Some(listed) = entry.listed {
                profile.listed = listed;
            }

            let after = profile.list_entry();
            if before == after && !latency_changed {
                continue;
            }
            if before != after {
                packets.extend(before.and_then(|entry| write_list_entry(&entry, false, 0)));
            }
            packets.extend(after.and_then(|entry| write_list_entry(&entry, true, latency)));
        }
        packets
    }

    fn remove(&mut self, players: &[uuid::Uuid]) -> Vec<Vec<u8>> {
        players
            .iter()
            .filter_map(|uuid| self.0.remove(uuid)?.list_entry())
            .filter_map(|entry| write_list_entry(&entry, false, 0))
            .collect()
    }

    /// Writes what the spawn of a player begins with: UUID, name, and the skin since 1.7.6.
    pub fn write_spawned(
        &self,
        uuid: uuid::Uuid,
        version: JavaMinecraftVersion,
        out: &mut Vec<u8>,
    ) -> Option<()> {
        let profile = self.0.get(&uuid);
        let name = profile.map_or("", |profile| &*profile.name);
        if version < JavaMinecraftVersion::V_1_7_6 {
            out.write_string(&uuid.simple().to_string()).ok()?;
            return out.write_string(name).ok();
        }
        out.write_string(&uuid.hyphenated().to_string()).ok()?;
        out.write_string(name).ok()?;
        let properties = profile.map_or(&[][..], |profile| &profile.properties);
        out.write_list(properties, |out, property| {
            out.write_string(&property.name)?;
            out.write_string(&property.value)?;
            out.write_string(property.signature.as_deref().unwrap_or_default())
        })
        .ok()
    }
}

fn write_list_entry(entry: &str, online: bool, latency: i32) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    out.write_string(entry).ok()?;
    out.write_bool(online).ok()?;
    out.write_i16_be(latency.clamp(0, i32::from(i16::MAX)) as i16)
        .ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::legacy::LegacyWrite;
    use puffkin_data::packet::CURRENT_MC_VERSION;

    fn packet(version: JavaMinecraftVersion) -> Vec<u8> {
        let properties = [Property {
            name: "textures".into(),
            value: "abc".into(),
            signature: None,
        }];
        let display_name = TextComponent::text("Steve");
        let actions = [
            PlayerAction::AddPlayer {
                name: "Steve",
                properties: &properties,
            },
            PlayerAction::UpdateGameMode(1.into()),
            PlayerAction::UpdateListed(true),
            PlayerAction::UpdateLatency(20.into()),
            PlayerAction::UpdateDisplayName(Some(&display_name)),
            PlayerAction::UpdateListOrder(3.into()),
            PlayerAction::UpdateHat(true),
        ];
        let players = [Player {
            uuid: uuid::Uuid::from_u128(7),
            actions: &actions,
        }];
        let bits = (PlayerInfoFlags::all() - PlayerInfoFlags::INITIALIZE_CHAT).bits();
        let mut out = Vec::new();
        CPlayerInfoUpdate::new(bits, &players)
            .write_legacy(&mut out, &version)
            .unwrap();
        out
    }

    #[test]
    fn older_clients_get_their_own_layout() {
        let current = packet(CURRENT_MC_VERSION);
        for version in [
            JavaMinecraftVersion::V_1_19_3,
            JavaMinecraftVersion::V_1_20_3,
            JavaMinecraftVersion::V_1_21_2,
            JavaMinecraftVersion::V_1_21_4,
        ] {
            assert_eq!(
                player_info_update_from_current(&current, version),
                Some(packet(version)),
                "{version}"
            );
        }
        assert_ne!(
            packet(JavaMinecraftVersion::V_1_21_2),
            current,
            "hat is dropped"
        );
    }

    /// One player with only the given actions.
    fn update(uuid: u128, flags: PlayerInfoFlags, actions: &[PlayerAction]) -> Vec<u8> {
        let players = [Player {
            uuid: uuid::Uuid::from_u128(uuid),
            actions,
        }];
        let mut out = Vec::new();
        CPlayerInfoUpdate::new(flags.bits(), &players)
            .write_legacy(&mut out, &CURRENT_MC_VERSION)
            .unwrap();
        out
    }

    #[test]
    fn each_action_is_a_packet_before_1_19_3() {
        let current = update(
            7,
            PlayerInfoFlags::UPDATE_GAME_MODE
                | PlayerInfoFlags::UPDATE_LISTED
                | PlayerInfoFlags::UPDATE_LATENCY,
            &[
                PlayerAction::UpdateGameMode(1.into()),
                PlayerAction::UpdateListed(true),
                PlayerAction::UpdateLatency(20.into()),
            ],
        );
        let packets = player_infos_from_current(
            &current,
            JavaMinecraftVersion::V_1_12_2,
            &mut Profiles::default(),
        )
        .unwrap();

        let mut game_mode = vec![1, 1];
        game_mode.extend([0; 15]);
        game_mode.extend([7, 1]);
        let mut latency = vec![2, 1];
        latency.extend([0; 15]);
        latency.extend([7, 20]);
        assert_eq!(packets, [game_mode, latency]);
    }

    #[test]
    fn the_1_7_list_follows_names_and_players_that_leave() {
        let v1_7 = JavaMinecraftVersion::V_1_7_6;
        let mut profiles = Profiles::default();
        let entry = |name: &str, online: u8, latency: u8| {
            let mut entry = vec![name.len() as u8];
            entry.extend(name.as_bytes());
            entry.extend([online, 0, latency]);
            entry
        };

        let joined = player_infos_from_current(&packet(CURRENT_MC_VERSION), v1_7, &mut profiles);
        assert_eq!(joined, Some(vec![entry("Steve", 1, 20)]));

        // The spawn has the name and the skin
        let mut spawned = Vec::new();
        profiles
            .write_spawned(uuid::Uuid::from_u128(7), v1_7, &mut spawned)
            .unwrap();
        let mut expected = b"\x2400000000-0000-0000-0000-000000000007\x05Steve".to_vec();
        expected.extend(b"\x01\x08textures\x03abc\x00");
        assert_eq!(spawned, expected);

        let name = TextComponent::text("Alex");
        let renamed = update(
            7,
            PlayerInfoFlags::UPDATE_DISPLAY_NAME,
            &[PlayerAction::UpdateDisplayName(Some(&name))],
        );
        assert_eq!(
            player_infos_from_current(&renamed, v1_7, &mut profiles),
            Some(vec![entry("Steve", 0, 0), entry("Alex", 1, 20)])
        );

        let mut removed = vec![1];
        removed.extend(uuid::Uuid::from_u128(7).as_bytes());
        assert_eq!(
            removed_player_infos_from_current(&removed, v1_7, &mut profiles),
            Some(vec![entry("Alex", 0, 0)])
        );
        assert_eq!(
            removed_player_infos_from_current(&removed, v1_7, &mut profiles),
            Some(Vec::new())
        );
    }
}
