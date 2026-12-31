//! Changes the texts and items in packets for Java clients, in the current version's format.

use std::{mem, ops::Range};

use puffkin_data::{
    item_stack::ItemStack,
    meta_data_type::MetaDataType,
    packet::{CURRENT_MC_VERSION, PacketId, clientbound::play},
};
use puffkin_java_multiversion::{
    skip_entity_value, skip_item_cost, skip_slot_display, split_network_nbt,
};
use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
use puffkin_protocol::{
    codec::item_stack_seralizer::ItemStackSerializer,
    java::client::play::PlayerInfoFlags,
    ser::{NetworkReadExt, NetworkReadSliceExt, NetworkWriteExt, ReadingError},
};
use puffkin_util::text::TextComponent;
use uuid::Uuid;

/// The modes of `SET_OBJECTIVE`, `SET_PLAYER_TEAM` and `BOSS_EVENT` with texts.
pub(super) const ADD: u8 = 0;
pub(super) const REMOVE: u8 = 1;
pub(super) const UPDATE: u8 = 2;
pub(super) const UPDATE_TITLE: u8 = 3;

/// Ends the fields of `SET_ENTITY_DATA`.
pub(super) const END_OF_FIELDS: u8 = 0xFF;
pub(super) const SIGNATURE_LEN: usize = 256;
/// Whether an offer is out of stock, its uses, their limit, experience, prices and demand.
const OFFER_NUMBERS_LEN: usize = 1 + 6 * 4;
/// The slot display with an item and its components.
const ITEM_STACK_DISPLAY: i32 = 5;

/// Who wrote a text.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Author {
    Server,
    /// The server or a player, like a message in the chat.
    Anyone,
    Player,
}

/// What to change in the packets of a client.
pub(super) trait Change {
    /// Whether to look into a packet, which most don't need.
    fn is_in_packet(&self, id: PacketId, packet: &[u8]) -> bool;

    /// Whether there may be something to change in an encoded text.
    fn is_in_text(&self, text: &[u8]) -> bool;

    /// Returns whether it changed the text.
    fn text(&mut self, text: &mut TextComponent, author: Author) -> bool;

    /// Writes another item instead of the `stack`, which was read from `bytes`. Returns whether it
    /// did. `slot` is the window with its slot, and none on the cursor.
    fn item(
        &mut self,
        stack: ItemStack,
        bytes: &[u8],
        slot: Option<(i32, i32)>,
        written: &mut Vec<u8>,
    ) -> bool;
}

/// Copies a packet and changes it on the way.
pub(super) struct PacketCopy<'a, 'c> {
    pub read: &'a [u8],
    pub written: Vec<u8>,
    change: &'c mut dyn Change,
    pub changed: bool,
}

impl<'a, 'c> PacketCopy<'a, 'c> {
    pub fn new(read: &'a [u8], change: &'c mut dyn Change) -> Self {
        Self {
            read,
            written: Vec::new(),
            change,
            changed: false,
        }
    }

    /// None if there is nothing to change in the packet, or it can't be read.
    #[expect(clippy::too_many_lines)]
    pub fn packet(&mut self) -> Option<()> {
        let packet = self.read;
        let id = PacketId(self.copy(NetworkReadExt::get_var_int)?.0);
        if !self.change.is_in_packet(id, packet) {
            return None;
        }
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
                self.text_of(Author::Player)?;
                self.chat_names()?;
            }
            play::PLAYER_CHAT => {
                self.signed_message()?;
                self.chat_names()?;
            }
            play::CONTAINER_SET_CONTENT => {
                let window = self.copy(NetworkReadExt::get_var_int)?.0;
                self.copy(NetworkReadExt::get_var_int)?;
                for slot in 0..self.copy(NetworkReadExt::get_var_int)?.0 {
                    self.item(Some((window, slot)))?;
                }
                self.item(None)?;
            }
            play::CONTAINER_SET_SLOT => {
                let window = self.copy(NetworkReadExt::get_var_int)?.0;
                self.copy(NetworkReadExt::get_var_int)?;
                let slot = self.copy(NetworkReadExt::get_i16_be)?;
                self.item(Some((window, slot.into())))?;
            }
            play::SET_PLAYER_INVENTORY => {
                self.copy(NetworkReadExt::get_var_int)?;
                self.item(None)?;
            }
            play::SET_CURSOR_ITEM => self.item(None)?,
            play::MERCHANT_OFFERS => {
                self.copy(NetworkReadExt::get_var_int)?;
                for _ in 0..self.copy(NetworkReadExt::get_var_int)?.0 {
                    self.copy_with(skip_item_cost)?;
                    self.item(None)?;
                    self.option(|offer| offer.copy_with(skip_item_cost))?;
                    self.copy(|read| read.read_slice_borrowed(OFFER_NUMBERS_LEN))?;
                }
            }
            play::RECIPE_BOOK_ADD => {
                for _ in 0..self.copy(NetworkReadExt::get_var_int)?.0 {
                    self.recipe()?;
                }
            }
            play::UPDATE_RECIPES => {
                for _set in 0..self.copy(NetworkReadExt::get_var_int)?.0 {
                    self.copy(NetworkReadSliceExt::get_str_borrowed)?;
                    self.numbers()?;
                }
                for _stonecutting in 0..self.copy(NetworkReadExt::get_var_int)?.0 {
                    self.items_or_tag()?;
                    self.result()?;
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
        self.text_of(Author::Server)
    }

    /// A chat message, in which players may have written something.
    fn message(&mut self) -> Option<()> {
        self.text_of(Author::Anyone)
    }

    fn text_of(&mut self, author: Author) -> Option<()> {
        let text = split_network_nbt(&mut self.read)?;
        if self.change.is_in_text(text)
            && let Ok(mut component) = { text }.get_component(&CURRENT_MC_VERSION)
            && self.change.text(&mut component, author)
        {
            self.changed = true;
            let written = &mut self.written;
            return written
                .write_component(&component, &CURRENT_MC_VERSION)
                .ok();
        }
        self.written.extend_from_slice(text);
        Some(())
    }

    /// Returns the player and where their name in the list was written.
    pub fn listed_player(&mut self, flags: PlayerInfoFlags) -> Option<(Uuid, Range<usize>)> {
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

    pub fn team_parameters(&mut self) -> Option<()> {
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
            return self.item(None);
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
                if self.change.text(&mut text, Author::Server) {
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

    pub fn item(&mut self, slot: Option<(i32, i32)>) -> Option<()> {
        let before = self.read;
        let stack = ItemStackSerializer::read(&mut self.read).ok()?.to_stack();
        let item = &before[..before.len() - self.read.len()];
        if self.change.item(stack, item, slot, &mut self.written) {
            self.changed = true;
        } else {
            self.written.extend_from_slice(item);
        }
        Some(())
    }

    /// A signed message with its header, up to the type of chat.
    fn signed_message(&mut self) -> Option<()> {
        const PARTIALLY_FILTERED: i32 = 2;

        self.copy(NetworkReadExt::get_var_int)?;
        self.copy(NetworkReadExt::get_uuid)?;
        self.copy(NetworkReadExt::get_var_int)?;
        let skip_signature = |read: &mut &'a [u8]| read.read_slice_borrowed(SIGNATURE_LEN);
        self.option(|message| message.copy(skip_signature).map(|_| ()))?;
        self.copy(NetworkReadSliceExt::get_str_borrowed)?;
        self.copy(NetworkReadExt::get_i64_be)?;
        self.copy(NetworkReadExt::get_i64_be)?;
        for _last_seen in 0..self.copy(NetworkReadExt::get_var_int)?.0 {
            // The signature itself comes only without an id.
            if self.copy(NetworkReadExt::get_var_int)?.0 == 0 {
                self.copy(skip_signature)?;
            }
        }
        self.option(|message| message.text_of(Author::Player))?;
        if self.copy(NetworkReadExt::get_var_int)?.0 == PARTIALLY_FILTERED {
            for _ in 0..self.copy(NetworkReadExt::get_var_int)?.0 {
                self.copy(NetworkReadExt::get_i64_be)?;
            }
        }
        Some(())
    }

    /// A recipe of the recipe book. Players only read about what it makes.
    fn recipe(&mut self) -> Option<()> {
        const SHAPELESS: i32 = 0;
        const SHAPED: i32 = 1;
        const FURNACE: i32 = 2;

        self.copy(NetworkReadExt::get_var_int)?;
        let kind = self.copy(NetworkReadExt::get_var_int)?.0;
        match kind {
            SHAPELESS => {
                self.displays()?;
                self.result()?;
            }
            SHAPED => {
                self.copy(NetworkReadExt::get_var_int)?;
                self.copy(NetworkReadExt::get_var_int)?;
                self.displays()?;
                self.result()?;
            }
            FURNACE => {
                self.copy_with(skip_slot_display)?;
                self.copy_with(skip_slot_display)?;
                self.result()?;
            }
            _ => return None,
        }
        self.copy_with(skip_slot_display)?;
        if kind == FURNACE {
            self.copy(NetworkReadExt::get_var_int)?;
            self.copy(NetworkReadExt::get_f32_be)?;
        }
        for _group_and_category in 0..2 {
            self.copy(NetworkReadExt::get_var_int)?;
        }
        self.option(|recipe| {
            for _ingredient in 0..recipe.copy(NetworkReadExt::get_var_int)?.0 {
                recipe.items_or_tag()?;
            }
            Some(())
        })?;
        self.copy(NetworkReadExt::get_u8).map(|_| ())
    }

    fn displays(&mut self) -> Option<()> {
        for _ in 0..self.copy(NetworkReadExt::get_var_int)?.0 {
            self.copy_with(skip_slot_display)?;
        }
        Some(())
    }

    /// The server shows every result as a stack.
    fn result(&mut self) -> Option<()> {
        if { self.read }.get_var_int().ok()?.0 != ITEM_STACK_DISPLAY {
            return self.copy_with(skip_slot_display);
        }
        self.copy(NetworkReadExt::get_var_int)?;
        let before = self.read;
        let stack =
            ItemStackSerializer::read_template0(&mut self.read, &CURRENT_MC_VERSION).ok()?;
        let template = &before[..before.len() - self.read.len()];
        let mut item = Vec::new();
        let written = &mut item;
        if self.change.item(
            stack.to_stack(),
            &swap_id_and_count(template)?,
            None,
            written,
        ) {
            self.changed = true;
            self.written.extend(swap_id_and_count(&item)?);
        } else {
            self.written.extend_from_slice(template);
        }
        Some(())
    }

    fn numbers(&mut self) -> Option<()> {
        for _ in 0..self.copy(NetworkReadExt::get_var_int)?.0 {
            self.copy(NetworkReadExt::get_var_int)?;
        }
        Some(())
    }

    /// The name of a tag, or one item less than the number says.
    fn items_or_tag(&mut self) -> Option<()> {
        let number = self.copy(NetworkReadExt::get_var_int)?.0;
        if number == 0 {
            self.copy(NetworkReadSliceExt::get_str_borrowed)?;
        }
        for _ in 1..number {
            self.copy(NetworkReadExt::get_var_int)?;
        }
        Some(())
    }
}

/// A stack starts with its count, but the same as a template with its item.
fn swap_id_and_count(item: &[u8]) -> Option<Vec<u8>> {
    let mut read = item;
    read.get_var_int().ok()?;
    let first = item.len() - read.len();
    read.get_var_int().ok()?;
    let both = item.len() - read.len();
    Some([&item[first..both], &item[..first], read].concat())
}
