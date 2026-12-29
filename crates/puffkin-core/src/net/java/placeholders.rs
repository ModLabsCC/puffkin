//! The texts in packets for Java clients, in the current version's format.

use std::{collections::HashSet, mem, ops::Range};

use bytes::Bytes;
use puffkin_data::{
    Block, BlockStateId,
    meta_data_type::MetaDataType,
    packet::{CURRENT_MC_VERSION, PacketId, clientbound::play},
    tag::{self, Taggable},
};
use puffkin_java_multiversion::{
    section_updates, skip_entity_value, skip_item_cost, split_network_nbt,
};
use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
use puffkin_protocol::{
    codec::item_stack_seralizer::ItemStackSerializer,
    java::client::play::PlayerInfoFlags,
    ser::{NetworkReadExt, NetworkReadSliceExt, NetworkWriteExt, ReadingError},
};
use puffkin_util::{
    math::{position::BlockPos, vector2::Vector2},
    text::TextComponent,
};
use uuid::Uuid;

use crate::net::placeholders::{ClientPlayer, ShownPlaceholders};

/// The modes of `SET_OBJECTIVE`, `SET_PLAYER_TEAM` and `BOSS_EVENT` with texts.
const ADD: u8 = 0;
const REMOVE: u8 = 1;
const UPDATE: u8 = 2;
const UPDATE_TITLE: u8 = 3;

/// Ends the fields of `SET_ENTITY_DATA`.
const END_OF_FIELDS: u8 = 0xFF;
const SIGNATURE_LEN: usize = 256;
/// Whether an offer is out of stock, its uses, their limit, experience, prices and demand.
const OFFER_NUMBERS_LEN: usize = 1 + 6 * 4;

/// The id of the player's own inventory, which is always open.
const OWN_INVENTORY: i32 = 0;

/// Where a client shows a text.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Place {
    TabList,
    ListedPlayer(Uuid),
    Objective(Box<str>),
    Score {
        holder: Box<str>,
        objective: Box<str>,
    },
    Team(Box<str>),
    BossBar(Uuid),
    EntityField {
        entity: i32,
        field: u8,
    },
    /// The packed position.
    Sign(i64),
    Offers,
    Slot {
        window: i32,
        slot: i32,
    },
    InventorySlot(i32),
    Cursor,
}

impl Place {
    const fn is_in_world(&self) -> bool {
        matches!(self, Self::EntityField { .. } | Self::Sign(_))
    }

    fn is_sign_in(&self, chunk: Vector2<i32>) -> bool {
        matches!(self, Self::Sign(at) if BlockPos::from_i64(*at).chunk_position() == chunk)
    }

    const fn is_in_container(&self) -> bool {
        match self {
            Self::Offers => true,
            Self::Slot { window, .. } => *window != OWN_INVENTORY,
            _ => false,
        }
    }
}

/// The placeholders that a Java client sees.
pub(super) struct Placeholders(ShownPlaceholders<Place>);

impl Placeholders {
    pub fn new() -> Self {
        Self(ShownPlaceholders::new())
    }

    pub async fn ask(&mut self, player: &ClientPlayer, names: HashSet<String>) {
        self.0.ask(player, names).await;
    }

    pub async fn changed(&mut self, player: &ClientPlayer) -> Vec<Bytes> {
        self.0.changed(player).await
    }

    /// Whether to ask for a placeholder in `packet` before the client gets it.
    pub fn is_unknown(&self, name: &str, packet: &[u8]) -> bool {
        self.0.is_unknown(name, is_fixed(packet))
    }

    /// The packet with values instead of placeholders. None if it has none with a value.
    pub fn fill(&self, packet: &[u8]) -> Option<Bytes> {
        let mut value = |name: &str| self.0.value(name);
        let mut copy = PacketCopy::new(packet, &mut value);
        copy.packet()?;
        copy.changed.then(|| copy.written.into())
    }

    /// Remembers what the client shows after `packet`, and forgets what it no longer shows.
    pub fn track(&mut self, packet: &[u8]) {
        if !self.0.is_empty() || !names_in(packet).is_empty() {
            // Nothing stays of a packet that can't be read.
            let _ = self.try_track(packet);
        }
    }

    #[expect(clippy::too_many_lines, reason = "one arm for each packet")]
    fn try_track(&mut self, packet: &[u8]) -> Option<()> {
        let mut read = packet;
        let id = PacketId(read.get_var_int().ok()?.0);
        let id_bytes = &packet[..packet.len() - read.len()];
        match id {
            play::LOGIN | play::START_CONFIGURATION => self.0.hide_all(|_| true),
            play::RESPAWN => self.0.hide_all(Place::is_in_world),
            play::TAB_LIST => self.show(Place::TabList, packet),
            play::PLAYER_INFO_UPDATE => {
                let flags = PlayerInfoFlags::from_bits_truncate(read.get_u8().ok()?);
                if !flags.contains(PlayerInfoFlags::UPDATE_DISPLAY_NAME) {
                    return None;
                }
                let count = read.get_var_int().ok()?.0;
                let mut unchanged = |_: &str| None;
                let mut entries = PacketCopy::new(read, &mut unchanged);
                for _ in 0..count {
                    let (player, name) = entries.listed_player(flags)?;
                    let actions = [PlayerInfoFlags::UPDATE_DISPLAY_NAME.bits(), 1];
                    let name = &entries.written[name];
                    let packet = [id_bytes, &actions, player.as_bytes(), name].concat();
                    self.show(Place::ListedPlayer(player), &packet);
                }
            }
            play::PLAYER_INFO_REMOVE => {
                for _ in 0..read.get_var_int().ok()?.0 {
                    self.0.hide(&Place::ListedPlayer(read.get_uuid().ok()?));
                }
            }
            play::SET_OBJECTIVE => {
                let objective = read.get_str().ok()?;
                let mode = read.get_u8().ok()?;
                if mode == REMOVE {
                    self.0.hide_all(|place| {
                        matches!(place, Place::Score { objective: of, .. } if *of == objective)
                    });
                }
                let before = &packet[..packet.len() - read.len() - 1];
                let packet = [before, &[UPDATE], read].concat();
                self.show(Place::Objective(objective), &packet);
            }
            play::SET_SCORE => {
                let holder = read.get_str().ok()?;
                let objective = read.get_str().ok()?;
                self.show(Place::Score { holder, objective }, packet);
            }
            play::RESET_SCORE => {
                let removed = read.get_str().ok()?;
                let of = read.get_option(NetworkReadExt::get_str).ok()?;
                self.0.hide_all(|place| match place {
                    Place::Score { holder, objective } => {
                        *holder == removed && of.as_ref().is_none_or(|of| of == objective)
                    }
                    _ => false,
                });
            }
            play::SET_PLAYER_TEAM => {
                let team = read.get_str().ok()?;
                let mode = read.get_u8().ok()?;
                if mode > UPDATE {
                    return None;
                }
                let before = &packet[..packet.len() - read.len() - 1];
                if mode == ADD {
                    // The members come after the parameters.
                    let mut unchanged = |_: &str| None;
                    let mut parameters = PacketCopy::new(read, &mut unchanged);
                    parameters.team_parameters()?;
                    read = &read[..parameters.written.len()];
                }
                self.show(Place::Team(team), &[before, &[UPDATE], read].concat());
            }
            play::BOSS_EVENT => {
                let bar = Place::BossBar(read.get_uuid().ok()?);
                match read.get_u8().ok()? {
                    REMOVE => self.0.hide(&bar),
                    ADD | UPDATE_TITLE => {
                        let title = split_network_nbt(&mut read)?;
                        let before = &packet[..packet.len() - read.len() - title.len() - 1];
                        self.show(bar, &[before, &[UPDATE_TITLE], title].concat());
                    }
                    _ => {}
                }
            }
            play::SET_ENTITY_DATA => {
                let entity = read.get_var_int().ok()?.0;
                let start = &packet[..packet.len() - read.len()];
                loop {
                    let entry = read;
                    let field = read.get_u8().ok()?;
                    if field == END_OF_FIELDS {
                        break;
                    }
                    let serializer = read.get_var_int().ok()?.0;
                    skip_entity_value(serializer, &mut read)?;
                    let entry = &entry[..entry.len() - read.len()];
                    let packet = [start, entry, &[END_OF_FIELDS]].concat();
                    self.show(Place::EntityField { entity, field }, &packet);
                }
            }
            play::REMOVE_ENTITIES => {
                let removed = read.get_list(NetworkReadExt::get_var_int).ok()?;
                self.0.hide_all(|place| match place {
                    Place::EntityField { entity, .. } => removed.iter().any(|id| id.0 == *entity),
                    _ => false,
                });
            }
            play::BLOCK_ENTITY_DATA => self.show(Place::Sign(read.get_i64_be().ok()?), packet),
            play::BLOCK_UPDATE => {
                let at = read.get_i64_be().ok()?;
                let state = read.get_var_int().ok()?.0;
                if !is_sign(state as u32) {
                    self.0.hide(&Place::Sign(at));
                }
            }
            play::SECTION_BLOCKS_UPDATE => {
                for (at, state) in section_updates(read)? {
                    if !is_sign(state) {
                        self.0.hide(&Place::Sign(at.as_long()));
                    }
                }
            }
            play::LEVEL_CHUNK_WITH_LIGHT => {
                let chunk = Vector2::new(read.get_i32_be().ok()?, read.get_i32_be().ok()?);
                self.0.hide_all(|place| place.is_sign_in(chunk));
            }
            play::FORGET_LEVEL_CHUNK => {
                let (z, x) = (read.get_i32_be().ok()?, read.get_i32_be().ok()?);
                self.0
                    .hide_all(|place| place.is_sign_in(Vector2::new(x, z)));
            }
            play::OPEN_SCREEN | play::MOUNT_SCREEN_OPEN | play::CONTAINER_CLOSE => {
                self.0.hide_all(Place::is_in_container);
            }
            play::MERCHANT_OFFERS => self.show(Place::Offers, packet),
            play::CONTAINER_SET_CONTENT => {
                let window = read.get_var_int().ok()?.0;
                self.0.hide_all(|place| match place {
                    Place::Slot { window: of, .. } => *of == window,
                    Place::InventorySlot(_) | Place::Cursor => true,
                    _ => false,
                });
                read.get_var_int().ok()?;
                for slot in 0..read.get_var_int().ok()?.0 {
                    self.show_item(Place::Slot { window, slot }, &mut read)?;
                }
                self.show_item(Place::Cursor, &mut read)?;
            }
            play::CONTAINER_SET_SLOT => {
                let window = read.get_var_int().ok()?.0;
                read.get_var_int().ok()?;
                let slot = read.get_i16_be().ok()?.into();
                self.show_item(Place::Slot { window, slot }, &mut read)?;
            }
            play::SET_PLAYER_INVENTORY => {
                let slot = read.get_var_int().ok()?.0;
                self.show_item(Place::InventorySlot(slot), &mut read)?;
            }
            play::SET_CURSOR_ITEM => self.show_item(Place::Cursor, &mut read)?,
            _ => {}
        }
        Some(())
    }

    /// `packet` shows the text again.
    fn show(&mut self, place: Place, packet: &[u8]) {
        let packets = vec![Bytes::copy_from_slice(packet)];
        self.0.show(place, names_in(packet), packets);
    }

    fn show_item(&mut self, place: Place, read: &mut &[u8]) -> Option<()> {
        let mut names = HashSet::new();
        let mut value = |name: &str| {
            names.insert(name.to_owned());
            None
        };
        let mut copy = PacketCopy::new(read, &mut value);
        copy.item()?;
        *read = copy.read;
        self.0.show(place, names, Vec::new());
        Some(())
    }
}

fn is_sign(state: u32) -> bool {
    let state = u16::try_from(state).ok().and_then(BlockStateId::new);
    state.is_some_and(|state| Block::from_state_id(state).has_tag(&tag::Block::MINECRAFT_ALL_SIGNS))
}

/// Whether the client keeps the text of a packet as it is, until it gets another one.
fn is_fixed(mut packet: &[u8]) -> bool {
    let overlay = packet.last() == Some(&1);
    packet.get_var_int().is_ok_and(|id| match PacketId(id.0) {
        play::SET_TITLE_TEXT
        | play::SET_SUBTITLE_TEXT
        | play::SET_ACTION_BAR_TEXT
        | play::OPEN_SCREEN
        | play::DISCONNECT => true,
        play::SYSTEM_CHAT => overlay,
        _ => false,
    })
}

/// The names of the placeholders to fill in, whether they exist or not.
pub(super) fn names_in(packet: &[u8]) -> HashSet<String> {
    let mut names = HashSet::new();
    let mut value = |name: &str| {
        names.insert(name.to_owned());
        None
    };
    let _ = PacketCopy::new(packet, &mut value).packet();
    names
}

/// The signs with placeholders in a chunk, as packets of their own. So other clients can still
/// get the same chunk.
pub(super) fn signs_in(mut packet: &[u8]) -> Vec<Bytes> {
    if packet
        .get_var_int()
        .is_ok_and(|id| id.0 == play::LEVEL_CHUNK_WITH_LIGHT)
    {
        read_signs(packet).unwrap_or_default()
    } else {
        Vec::new()
    }
}

fn read_signs(mut read: &[u8]) -> Option<Vec<Bytes>> {
    let (chunk_x, chunk_z) = (read.get_i32_be().ok()?, read.get_i32_be().ok()?);
    for _ in 0..read.get_var_int().ok()?.0 {
        read.get_var_int().ok()?;
        let longs = read.get_var_int().ok()?.0 as usize;
        read = read.get(longs.checked_mul(size_of::<i64>())?..)?;
    }
    let sections = read.get_var_int().ok()?.0 as usize;
    read = read.get(sections..)?;
    let mut signs = Vec::new();
    for _ in 0..read.get_var_int().ok()?.0 {
        let xz = i32::from(read.get_u8().ok()?);
        let y = read.get_i16_be().ok()?.into();
        let kind = read.get_var_int().ok()?;
        let data = split_network_nbt(&mut read)?;
        if !data.contains(&b'%') {
            continue;
        }
        let at = BlockPos::new(chunk_x * 16 + (xz >> 4), y, chunk_z * 16 + (xz & 0xF));
        let mut packet = Vec::new();
        packet
            .write_var_int(&play::BLOCK_ENTITY_DATA.0.into())
            .ok()?;
        packet.write_i64_be(at.as_long()).ok()?;
        packet.write_var_int(&kind).ok()?;
        packet.extend_from_slice(data);
        if !names_in(&packet).is_empty() {
            signs.push(packet.into());
        }
    }
    Some(signs)
}

type Values<'a> = dyn FnMut(&str) -> Option<TextComponent> + 'a;

/// Copies a packet and fills in the placeholders on the way.
struct PacketCopy<'a, 'v> {
    read: &'a [u8],
    written: Vec<u8>,
    value: &'v mut Values<'v>,
    /// Whether a text got a value.
    changed: bool,
}

impl<'a, 'v> PacketCopy<'a, 'v> {
    fn new(read: &'a [u8], value: &'v mut Values<'v>) -> Self {
        Self {
            read,
            written: Vec::new(),
            value,
            changed: false,
        }
    }

    /// None if the packet has no texts to fill in, or can't be read.
    #[expect(clippy::too_many_lines)]
    fn packet(&mut self) -> Option<()> {
        if !self.read.contains(&b'%') {
            return None;
        }
        let id = PacketId(self.copy(NetworkReadExt::get_var_int)?.0);
        match id {
            play::TAB_LIST => {
                self.text()?;
                self.text()?;
            }
            play::PLAYER_INFO_UPDATE => {
                let flags = self.copy(NetworkReadExt::get_u8)?;
                for _ in 0..self.copy(NetworkReadExt::get_var_int)?.0 {
                    self.listed_player(PlayerInfoFlags::from_bits_truncate(flags))?;
                }
            }
            play::SET_OBJECTIVE => {
                self.copy(NetworkReadSliceExt::get_str_borrowed)?;
                if self.copy(NetworkReadExt::get_u8)? != REMOVE {
                    self.text()?;
                    self.copy(NetworkReadExt::get_var_int)?;
                    self.option(Self::number_format)?;
                }
            }
            play::SET_SCORE => {
                self.copy(NetworkReadSliceExt::get_str_borrowed)?;
                self.copy(NetworkReadSliceExt::get_str_borrowed)?;
                self.copy(NetworkReadExt::get_var_int)?;
                self.option(Self::text)?;
                self.option(Self::number_format)?;
            }
            play::SET_PLAYER_TEAM => {
                self.copy(NetworkReadSliceExt::get_str_borrowed)?;
                if matches!(self.copy(NetworkReadExt::get_u8)?, ADD | UPDATE) {
                    self.team_parameters()?;
                }
            }
            play::BOSS_EVENT => {
                self.copy(NetworkReadExt::get_uuid)?;
                if matches!(self.copy(NetworkReadExt::get_u8)?, ADD | UPDATE_TITLE) {
                    self.text()?;
                }
            }
            play::SET_ENTITY_DATA => {
                self.copy(NetworkReadExt::get_var_int)?;
                // The rest stays as it is after a field that can't be read.
                while self.entity_field().is_some() {}
            }
            play::BLOCK_ENTITY_DATA => {
                self.copy(NetworkReadExt::get_i64_be)?;
                self.copy(NetworkReadExt::get_var_int)?;
                self.sign()?;
            }
            play::SET_TITLE_TEXT
            | play::SET_SUBTITLE_TEXT
            | play::SET_ACTION_BAR_TEXT
            | play::DISCONNECT => self.text()?,
            play::OPEN_SCREEN => {
                self.copy(NetworkReadExt::get_var_int)?;
                self.copy(NetworkReadExt::get_var_int)?;
                self.text()?;
            }
            play::PLAYER_COMBAT_KILL => {
                self.copy(NetworkReadExt::get_var_int)?;
                self.message()?;
            }
            play::SYSTEM_CHAT if self.read.last() == Some(&1) => self.text()?,
            play::SYSTEM_CHAT => self.message()?,
            play::DISGUISED_CHAT => {
                self.copy_with(split_network_nbt)?;
                self.chat_names()?;
            }
            play::PLAYER_CHAT => {
                self.copy_with(skip_signed_message)?;
                self.chat_names()?;
            }
            play::CONTAINER_SET_CONTENT => {
                self.copy(NetworkReadExt::get_var_int)?;
                self.copy(NetworkReadExt::get_var_int)?;
                for _ in 0..self.copy(NetworkReadExt::get_var_int)?.0 {
                    self.item()?;
                }
                self.item()?;
            }
            play::CONTAINER_SET_SLOT => {
                self.copy(NetworkReadExt::get_var_int)?;
                self.copy(NetworkReadExt::get_var_int)?;
                self.copy(NetworkReadExt::get_i16_be)?;
                self.item()?;
            }
            play::SET_PLAYER_INVENTORY => {
                self.copy(NetworkReadExt::get_var_int)?;
                self.item()?;
            }
            play::SET_CURSOR_ITEM => self.item()?,
            play::MERCHANT_OFFERS => {
                self.copy(NetworkReadExt::get_var_int)?;
                for _ in 0..self.copy(NetworkReadExt::get_var_int)?.0 {
                    self.copy_with(skip_item_cost)?;
                    self.item()?;
                    self.option(|offer| offer.copy_with(skip_item_cost))?;
                    self.copy(|read| read.read_slice_borrowed(OFFER_NUMBERS_LEN))?;
                }
            }
            _ => return None,
        }
        self.written.extend_from_slice(mem::take(&mut self.read));
        Some(())
    }

    /// Copies what `read` reads.
    fn copy<T>(
        &mut self,
        read: impl FnOnce(&mut &'a [u8]) -> Result<T, ReadingError>,
    ) -> Option<T> {
        self.copy_with(|from| read(from).ok())
    }

    fn copy_with<T>(&mut self, read: impl FnOnce(&mut &'a [u8]) -> Option<T>) -> Option<T> {
        let before = self.read;
        let value = read(&mut self.read)?;
        let len = before.len() - self.read.len();
        self.written.extend_from_slice(&before[..len]);
        Some(value)
    }

    fn option(&mut self, copy: impl FnOnce(&mut Self) -> Option<()>) -> Option<()> {
        if self.copy(NetworkReadExt::get_bool)? {
            copy(self)?;
        }
        Some(())
    }

    fn text(&mut self) -> Option<()> {
        self.text_or_message(false)
    }

    /// A chat message, in which players may have written something.
    fn message(&mut self) -> Option<()> {
        self.text_or_message(true)
    }

    fn text_or_message(&mut self, is_message: bool) -> Option<()> {
        let text = split_network_nbt(&mut self.read)?;
        if text.contains(&b'%') {
            let mut component = { text }.get_component(&CURRENT_MC_VERSION).ok()?;
            let filled = if is_message {
                component.fill_inserted_placeholders(self.value)
            } else {
                component.fill_placeholders(self.value)
            };
            if filled {
                self.changed = true;
                let written = &mut self.written;
                return written
                    .write_component(&component, &CURRENT_MC_VERSION)
                    .ok();
            }
        }
        self.written.extend_from_slice(text);
        Some(())
    }

    /// Returns the player and where their name in the list was written.
    fn listed_player(&mut self, flags: PlayerInfoFlags) -> Option<(Uuid, Range<usize>)> {
        let player = self.copy(NetworkReadExt::get_uuid)?;
        if flags.contains(PlayerInfoFlags::ADD_PLAYER) {
            self.copy(NetworkReadSliceExt::get_str_borrowed)?;
            for _ in 0..self.copy(NetworkReadExt::get_var_int)?.0 {
                self.copy(NetworkReadSliceExt::get_str_borrowed)?;
                self.copy(NetworkReadSliceExt::get_str_borrowed)?;
                self.option(|property| {
                    property.copy(NetworkReadSliceExt::get_str_borrowed)?;
                    Some(())
                })?;
            }
        }
        if flags.contains(PlayerInfoFlags::INITIALIZE_CHAT) {
            self.option(|session| {
                session.copy(NetworkReadExt::get_uuid)?;
                session.copy(NetworkReadExt::get_i64_be)?;
                for _key_and_signature in 0..2 {
                    let len = session.copy(NetworkReadExt::get_var_int)?.0 as usize;
                    session.copy(|read| read.read_slice_borrowed(len))?;
                }
                Some(())
            })?;
        }
        if flags.contains(PlayerInfoFlags::UPDATE_GAME_MODE) {
            self.copy(NetworkReadExt::get_var_int)?;
        }
        if flags.contains(PlayerInfoFlags::UPDATE_LISTED) {
            self.copy(NetworkReadExt::get_bool)?;
        }
        if flags.contains(PlayerInfoFlags::UPDATE_LATENCY) {
            self.copy(NetworkReadExt::get_var_int)?;
        }
        let start = self.written.len();
        if flags.contains(PlayerInfoFlags::UPDATE_DISPLAY_NAME) {
            self.option(Self::text)?;
        }
        let name = start..self.written.len();
        if flags.contains(PlayerInfoFlags::UPDATE_LIST_PRIORITY) {
            self.copy(NetworkReadExt::get_var_int)?;
        }
        if flags.contains(PlayerInfoFlags::UPDATE_HAT) {
            self.copy(NetworkReadExt::get_bool)?;
        }
        Some((player, name))
    }

    fn number_format(&mut self) -> Option<()> {
        const STYLED: i32 = 1;
        const FIXED: i32 = 2;

        match self.copy(NetworkReadExt::get_var_int)?.0 {
            STYLED => self.copy_with(split_network_nbt).map(|_| ()),
            FIXED => self.text(),
            _ => Some(()),
        }
    }

    fn team_parameters(&mut self) -> Option<()> {
        for _name_prefix_and_suffix in 0..3 {
            self.text()?;
        }
        for _visibility_and_collision in 0..2 {
            self.copy(NetworkReadExt::get_var_int)?;
        }
        self.option(|color| color.copy(NetworkReadExt::get_var_int).map(|_| ()))?;
        self.copy(NetworkReadExt::get_u8).map(|_| ())
    }

    /// None after the last field, or one that can't be read.
    fn entity_field(&mut self) -> Option<()> {
        let mut read = self.read;
        if read.get_u8().ok()? == END_OF_FIELDS {
            return None;
        }
        let serializer = read.get_var_int().ok()?.0;
        let value = read;
        skip_entity_value(serializer, &mut read)?;
        self.copy(NetworkReadExt::get_u8)?;
        self.copy(NetworkReadExt::get_var_int)?;
        if serializer == MetaDataType::COMPONENT.id {
            return self.text();
        }
        if serializer == MetaDataType::OPTIONAL_COMPONENT.id {
            return self.option(Self::text);
        }
        if serializer == MetaDataType::ITEM_STACK.id {
            return self.item();
        }
        let len = value.len() - read.len();
        self.copy(|read| read.read_slice_borrowed(len)).map(|_| ())
    }

    /// The data of a block entity. Only those of signs have texts that players see.
    fn sign(&mut self) -> Option<()> {
        let data = split_network_nbt(&mut self.read)?;
        let nbt = { data }.get_nbt_with_version(&CURRENT_MC_VERSION).ok()?;
        let mut changed = false;
        if let Some(NbtTag::Compound(mut nbt)) = nbt {
            for side in ["front_text", "back_text"] {
                if let Some(NbtTag::Compound(side)) = nbt.child_tags.get_mut(side) {
                    changed |= self.side_of_sign(side);
                }
            }
            if changed {
                self.changed = true;
                let written = &mut self.written;
                return written
                    .write_compound_nbt_with_version(Some(&nbt), &CURRENT_MC_VERSION)
                    .ok();
            }
        }
        self.written.extend_from_slice(data);
        Some(())
    }

    fn side_of_sign(&mut self, side: &mut NbtCompound) -> bool {
        let mut changed = false;
        for lines in ["messages", "filtered_messages"] {
            let Some(NbtTag::List(lines)) = side.child_tags.get_mut(lines) else {
                continue;
            };
            for line in lines {
                let mut text = TextComponent::from_nbt(line);
                if text.fill_placeholders(self.value) {
                    *line = NbtTag::Compound(text.to_nbt_compound_for_version(&CURRENT_MC_VERSION));
                    changed = true;
                }
            }
        }
        changed
    }

    /// The names in a chat message, after the message itself.
    fn chat_names(&mut self) -> Option<()> {
        self.copy(NetworkReadExt::get_var_int)?;
        self.text()?;
        self.option(Self::text)
    }

    fn item(&mut self) -> Option<()> {
        let before = self.read;
        let mut stack = ItemStackSerializer::read(&mut self.read).ok()?.to_stack();
        let item = &before[..before.len() - self.read.len()];
        if item.contains(&b'%')
            && stack.change_shown_texts(&mut |text| text.fill_placeholders(self.value))
        {
            self.changed = true;
            return ItemStackSerializer::from(stack)
                .write(&mut self.written)
                .ok();
        }
        self.written.extend_from_slice(item);
        Some(())
    }
}

/// Skips a `PLAYER_CHAT` up to the type of chat.
fn skip_signed_message(read: &mut &[u8]) -> Option<()> {
    const PARTIALLY_FILTERED: i32 = 2;

    read.get_var_int().ok()?;
    read.get_uuid().ok()?;
    read.get_var_int().ok()?;
    if read.get_bool().ok()? {
        read.read_slice_borrowed(SIGNATURE_LEN).ok()?;
    }
    read.get_str_borrowed().ok()?;
    read.get_i64_be().ok()?;
    read.get_i64_be().ok()?;
    for _ in 0..read.get_var_int().ok()?.0 {
        // The signature itself comes only without an id.
        if read.get_var_int().ok()?.0 == 0 {
            read.read_slice_borrowed(SIGNATURE_LEN).ok()?;
        }
    }
    if read.get_bool().ok()? {
        split_network_nbt(read)?;
    }
    if read.get_var_int().ok()?.0 == PARTIALLY_FILTERED {
        for _ in 0..read.get_var_int().ok()?.0 {
            read.get_i64_be().ok()?;
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use puffkin_data::{
        data_component::DataComponent,
        data_component_impl::{DataComponentImpl, LoreImpl},
        dimension::Dimension,
        item::Item,
        item_stack::ItemStack,
        tracked_data::{TrackedData, entity, item_entity, text_display},
    };
    use puffkin_protocol::{
        ClientPacket, NumberFormat, Property,
        java::{
            client::play::{
                BosseventAction, CActionBar, CBlockEntityData, CBlockUpdate, CBossEvent,
                CCombatDeath, CDisguisedChatMessage, CMerchantOffers, COpenScreen,
                CPlayerChatMessage, CPlayerInfoUpdate, CRemoveEntities, CRemovePlayerInfo,
                CResetScore, CRespawn, CSetContainerContent, CSetContainerSlot, CSetCursorItem,
                CSetEntityMetadata, CSetPlayerInventory, CSetPlayerTeam, CSystemChatMessage,
                CTabList, CTitleText, CUnloadChunk, CUpdateObjectives, CUpdateScore, FilterType,
                MerchantOffer, Metadata, MetadataSerializer, Mode, Player, PlayerAction,
                PlayerSpawnData, PreviousMessage, RenderType, TeamMethod, TeamParameters,
            },
            packet_encoder::serialize_packet,
        },
    };

    use super::*;

    const PLAYER: Uuid = Uuid::from_u128(7);

    fn value(name: &str) -> Option<TextComponent> {
        (name == "test_name").then(|| TextComponent::text("Alex"))
    }

    fn template() -> TextComponent {
        TextComponent::text("50% of %test_name%")
    }

    fn bytes(packet: &impl ClientPacket) -> Bytes {
        serialize_packet(packet, &CURRENT_MC_VERSION).unwrap()
    }

    fn named_item() -> ItemStack {
        let mut stack = ItemStack::new(1, &Item::DIAMOND_SWORD);
        let lore = LoreImpl {
            lines: vec![TextComponent::text("Level"), template()],
        };
        stack.patch.push((DataComponent::Lore, Some(lore.to_dyn())));
        stack
    }

    fn sign(text: &TextComponent) -> Bytes {
        let line = NbtTag::Compound(text.to_nbt_compound_for_version(&CURRENT_MC_VERSION));
        let mut side = NbtCompound::new();
        side.put_list("messages", vec![NbtTag::String("%".into()), line]);
        let mut nbt = NbtCompound::new();
        nbt.put_compound("front_text", side);
        let nbt = puffkin_nbt::Nbt::from(nbt).write_unnamed();
        let at = BlockPos::new(-3, 70, 21);
        bytes(&CBlockEntityData::new(at, 7.into(), nbt.to_vec().into()))
    }

    fn entity_data<T: MetadataSerializer>(field: TrackedData, value: T) -> Vec<u8> {
        let mut data = Vec::new();
        let field = Metadata::new(field, value);
        field.write(&mut data, &CURRENT_MC_VERSION).unwrap();
        data
    }

    fn entity(fields: &[Vec<u8>]) -> Bytes {
        let data = [fields.concat(), vec![END_OF_FIELDS]].concat();
        bytes(&CSetEntityMetadata::new(300.into(), data.into()))
    }

    fn list_entry(actions: PlayerInfoFlags, entry: &[PlayerAction]) -> Bytes {
        let players = [Player {
            uuid: PLAYER,
            actions: entry,
        }];
        bytes(&CPlayerInfoUpdate::new(actions.bits(), &players))
    }

    fn objective(mode: Mode, text: &TextComponent) -> Bytes {
        let format = Some(NumberFormat::Fixed(text.clone()));
        let hearts = RenderType::Hearts;
        bytes(&CUpdateObjectives::new(
            "kills".into(),
            mode,
            text.clone(),
            hearts,
            format,
        ))
    }

    fn score(text: &TextComponent) -> Bytes {
        let format = Some(NumberFormat::Blank);
        let (holder, objective) = ("Alex".into(), "kills".into());
        bytes(&CUpdateScore::new(
            holder,
            objective,
            37.into(),
            Some(text.clone()),
            format,
        ))
    }

    fn team(method: TeamMethod, text: &TextComponent) -> Bytes {
        bytes(&CSetPlayerTeam {
            team_name: "red".into(),
            method,
            parameters: Some(TeamParameters {
                display_name: &TextComponent::text("%"),
                options: 3,
                nametag_visibility: "never",
                collision_rule: "always",
                color: 12,
                player_prefix: text,
                player_suffix: text,
            }),
            players: ["%no_name%".to_owned()].into(),
        })
    }

    fn new_bar(title: &TextComponent) -> Bytes {
        let action = BosseventAction::Add {
            title: title.clone(),
            health: 0.5,
            color: 1.into(),
            division: 2.into(),
            flags: 3,
        };
        bytes(&CBossEvent::new(&PLAYER, action))
    }

    fn listed_player(name: &TextComponent) -> Bytes {
        let properties = [Property {
            name: "textures".into(),
            value: "%no_name%".into(),
            signature: Some("a".into()),
        }];
        list_entry(
            PlayerInfoFlags::ADD_PLAYER
                | PlayerInfoFlags::INITIALIZE_CHAT
                | PlayerInfoFlags::UPDATE_LISTED
                | PlayerInfoFlags::UPDATE_DISPLAY_NAME
                | PlayerInfoFlags::UPDATE_HAT,
            &[
                PlayerAction::AddPlayer {
                    name: "Alex",
                    properties: &properties,
                },
                PlayerAction::InitializeChat(None),
                PlayerAction::UpdateListed(true),
                PlayerAction::UpdateDisplayName(Some(name)),
                PlayerAction::UpdateHat(true),
            ],
        )
    }

    /// One of each packet with texts.
    fn packets(text: &TextComponent, item: &ItemStack) -> Vec<Bytes> {
        let item = ItemStackSerializer::from(item.clone());
        let empty = ItemStackSerializer::from(ItemStack::EMPTY.clone());
        let written = TextComponent::text("%test_name%");
        let death =
            TextComponent::translate("death.attack.mob", [text.clone()]).add_child(written.clone());
        let signed = CPlayerChatMessage::new(
            1.into(),
            PLAYER,
            2.into(),
            Some(vec![37; SIGNATURE_LEN].into()),
            "%test_name%".into(),
            3,
            4,
            [
                PreviousMessage {
                    id: 5.into(),
                    signature: None,
                },
                PreviousMessage {
                    id: 0.into(),
                    signature: Some(vec![37; SIGNATURE_LEN].into()),
                },
            ]
            .into(),
            Some(written.clone()),
            FilterType::PassThrough,
            1.into(),
            text.clone(),
            Some(text.clone()),
        );
        let offer = MerchantOffer {
            base_cost_a: ItemStack::new(37, &Item::EMERALD).into(),
            output: item.clone(),
            cost_b: Some(ItemStack::new(37, &Item::EMERALD).into()),
            reward_exp: true,
            uses: 1,
            max_uses: 2,
            xp: 3,
            special_price: 4,
            price_multiplier: 0.5,
            demand: 6,
        };
        vec![
            bytes(&CTabList::new(text, text)),
            listed_player(text),
            objective(Mode::Add, text),
            score(text),
            team(TeamMethod::Create, text),
            new_bar(text),
            bytes(&CBossEvent::new(
                &PLAYER,
                BosseventAction::UpdateTile(text.clone()),
            )),
            entity(&[
                entity_data(entity::DATA_CUSTOM_NAME, Some(text.clone())),
                entity_data(entity::DATA_CUSTOM_NAME_VISIBLE, true),
                entity_data(item_entity::DATA_ITEM, item.clone()),
                entity_data(text_display::DATA_TEXT_ID, text.clone()),
            ]),
            sign(text),
            bytes(&CTitleText::new(text)),
            bytes(&CActionBar::new(text)),
            bytes(&COpenScreen::new(1.into(), 2.into(), text)),
            bytes(&CSystemChatMessage::new(text, true)),
            bytes(&CSystemChatMessage::new(&death, false)),
            bytes(&CCombatDeath::new(3.into(), &death)),
            bytes(&CDisguisedChatMessage::new(
                &written,
                1.into(),
                text,
                Some(text),
            )),
            bytes(&signed),
            bytes(&CSetContainerContent::new(
                0.into(),
                1.into(),
                &[empty.clone(), item.clone()],
                &item,
            )),
            bytes(&CSetContainerSlot::new(1, 2, 3, &item)),
            bytes(&CSetPlayerInventory::new(3.into(), &item)),
            bytes(&CSetCursorItem::new(&item)),
            bytes(&CMerchantOffers::new(
                1.into(),
                vec![offer.clone(), offer],
                2.into(),
                3.into(),
                true,
                true,
            )),
        ]
    }

    fn filled(packet: &[u8]) -> Option<Vec<u8>> {
        let mut value = value;
        let mut copy = PacketCopy::new(packet, &mut value);
        copy.packet()?;
        copy.changed.then_some(copy.written)
    }

    /// NBT has no order, so the bytes of the same packet can be in another one.
    fn sorted(packet: &[u8]) -> Vec<u8> {
        let mut bytes = packet.to_vec();
        bytes.sort_unstable();
        bytes
    }

    #[test]
    fn every_text_that_is_shown_gets_its_values() {
        let mut text = template();
        text.fill_placeholders(&mut value);
        let mut item = named_item();
        assert!(item.change_shown_texts(&mut |text| text.fill_placeholders(&mut value)));

        let templates = packets(&template(), &named_item());
        for (index, (before, after)) in templates.iter().zip(packets(&text, &item)).enumerate() {
            let filled = filled(before).map(|packet| sorted(&packet));
            assert_eq!(filled, Some(sorted(&after)), "packet {index}");
            assert_eq!(names_in(before), HashSet::from(["test_name".to_owned()]));
        }
        let written = bytes(&CSystemChatMessage::new(&template(), false));
        assert_eq!(filled(&written), None);
    }

    /// What `packets` leave on the screen, each as the packets that show it again.
    fn shown_after(packets: &[Bytes]) -> Vec<Vec<Bytes>> {
        let mut placeholders = Placeholders::new();
        for packet in packets {
            placeholders.track(packet);
        }
        let names = HashSet::from(["test_name".to_owned()]);
        let shown = placeholders.0.with_one_of(&names);
        shown.map(<[Bytes]>::to_vec).collect()
    }

    #[test]
    fn what_stays_on_the_screen_is_sent_as_an_update() {
        let text = template();
        let name = entity_data(entity::DATA_CUSTOM_NAME, Some(text.clone()));
        let visible = entity_data(entity::DATA_CUSTOM_NAME_VISIBLE, true);
        let update = PlayerInfoFlags::UPDATE_DISPLAY_NAME;
        for (shows, update) in [
            (
                listed_player(&text),
                list_entry(update, &[PlayerAction::UpdateDisplayName(Some(&text))]),
            ),
            (objective(Mode::Add, &text), objective(Mode::Update, &text)),
            (score(&text), score(&text)),
            (
                team(TeamMethod::Create, &text),
                team(TeamMethod::Update, &text),
            ),
            (
                new_bar(&text),
                bytes(&CBossEvent::new(
                    &PLAYER,
                    BosseventAction::UpdateTile(text.clone()),
                )),
            ),
            (entity(&[visible, name.clone()]), entity(&[name])),
            (sign(&text), sign(&text)),
        ] {
            let shown = shown_after(&[shows]);
            let shown: Vec<_> = shown
                .iter()
                .flatten()
                .map(|packet| sorted(packet))
                .collect();
            assert_eq!(shown, [sorted(&update)]);
        }
    }

    #[test]
    fn what_is_gone_is_not_sent_again() {
        let text = template();
        let plain = TextComponent::text("a");
        let name = |text: &TextComponent| {
            entity(&[entity_data(entity::DATA_CUSTOM_NAME, Some(text.clone()))])
        };
        let no_items = [ItemStackSerializer::from(ItemStack::EMPTY.clone())];
        let item = ItemStackSerializer::from(named_item());
        let in_chest = bytes(&CSetContainerSlot::new(1, 2, 3, &item));
        let at = BlockPos::new(-3, 70, 21);
        let respawn = CRespawn::new(
            PlayerSpawnData::new(
                Dimension::OVERWORLD,
                0,
                0,
                0,
                false,
                false,
                None,
                0.into(),
                63.into(),
            ),
            CRespawn::KEEP_NOTHING,
        );
        for (shows, removes) in [
            (listed_player(&text), listed_player(&plain)),
            (
                listed_player(&text),
                bytes(&CRemovePlayerInfo::new(&[PLAYER])),
            ),
            (objective(Mode::Add, &text), objective(Mode::Remove, &text)),
            (score(&text), objective(Mode::Remove, &text)),
            (score(&text), bytes(&CResetScore::new("Alex".into(), None))),
            (
                team(TeamMethod::Create, &text),
                team(TeamMethod::Remove, &text),
            ),
            (
                new_bar(&text),
                bytes(&CBossEvent::new(&PLAYER, BosseventAction::Remove)),
            ),
            (name(&text), name(&plain)),
            (
                name(&text),
                bytes(&CRemoveEntities::new(&[1.into(), 300.into()])),
            ),
            (name(&text), bytes(&respawn)),
            (sign(&text), sign(&plain)),
            (sign(&text), bytes(&respawn)),
            (sign(&text), bytes(&CBlockUpdate::new(at, 0.into()))),
            (sign(&text), bytes(&CUnloadChunk::new(-1, 1))),
            (
                in_chest.clone(),
                bytes(&CSetContainerContent::new(
                    1.into(),
                    3.into(),
                    &no_items,
                    &no_items[0],
                )),
            ),
            (
                in_chest,
                bytes(&COpenScreen::new(2.into(), 2.into(), &plain)),
            ),
        ] {
            assert_eq!(shown_after(std::slice::from_ref(&shows)).len(), 1);
            assert_eq!(shown_after(&[shows, removes]).len(), 0);
        }

        let still_a_sign = Block::OAK_SIGN.default_state.id.as_u16();
        let still_there = [
            bytes(&CBlockUpdate::new(at, i32::from(still_a_sign).into())),
            bytes(&CUnloadChunk::new(1, -1)),
            bytes(&CRemoveEntities::new(&[1.into()])),
        ];
        let shown = [vec![sign(&text), name(&text)], still_there.into()].concat();
        assert_eq!(shown_after(&shown).len(), 2);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn new_values_reach_the_screen() -> Result<(), Box<dyn std::error::Error>> {
        use puffkin_protocol::java::packet_decoder::TCPNetworkDecoder;
        use tokio::{io::BufReader, time};

        use crate::{net::placeholders::test_value, test_support};

        let folder = tempfile::tempdir()?;
        let server = test_support::server(&folder).await?;
        let value = test_value::register(&server)?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, peer) = test_support::java_sound_recipient(&server, &world, "Alex")?;
        player.inventory().set_held_item(named_item());
        let sync_handler = &player.screen_handler_sync_handler;
        sync_handler.store_player(player.clone());
        player.on_screen_handler_opened(&player.player_screen_handler);
        player.set_tab_list_header_footer(&template(), &TextComponent::empty());

        let ticks = tokio::spawn(async move {
            loop {
                player.tick();
                time::sleep(time::Duration::from_millis(50)).await;
            }
        });
        let mut packets = TCPNetworkDecoder::new(BufReader::new(peer));
        for (text, item) in [
            ("first", play::CONTAINER_SET_CONTENT),
            ("second", play::CONTAINER_SET_SLOT),
            ("third", play::CONTAINER_SET_SLOT),
        ] {
            value.store(text.into());
            let mut missing = HashSet::from([play::TAB_LIST.0, item.0]);
            while !missing.is_empty() {
                let packet = packets.get_raw_packet();
                let packet = time::timeout(test_support::HANG_TIMEOUT, packet).await??;
                let mut parts = packet.payload.windows(text.len());
                if parts.any(|part| part == text.as_bytes()) {
                    missing.remove(&packet.id);
                }
            }
        }
        ticks.abort();
        Ok(())
    }

    #[tokio::test]
    async fn anvils_keep_the_placeholders_of_a_name() -> Result<(), Box<dyn std::error::Error>> {
        use std::sync::{Arc, Mutex};

        use puffkin_inventory::{Inventory, SimpleInventory, anvil::AnvilScreenHandler};

        use crate::test_support;

        let folder = tempfile::tempdir()?;
        let server = test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Alex")?;
        let mut stack = ItemStack::new(1, &Item::STONE);
        stack.set_custom_name("Of %player_name%".to_owned());
        let slots = Arc::new(SimpleInventory::new(3));
        slots.set_stack(0, stack);
        let anvil = AnvilScreenHandler::new(1, player.inventory(), slots);
        *(player.current_screen_handler.lock()).map_err(|_| "poisoned")? =
            Arc::new(Mutex::new(anvil));

        for (typed, name) in [
            ("Of Alex", "Of %player_name%"),
            ("§7Of §cAlex§r", "Of %player_name%"),
            ("Of Steve", "Of Steve"),
        ] {
            assert_eq!(player.typed_item_name(typed), name);
        }
        Ok(())
    }
}
