//! Hotbars and camera views that Axiom before version 5 keeps on the server. Newer versions save
//! them on the client. The plugin did the same until November 2024.

use puffkin_data::item_stack::ItemStack;
use puffkin_java_multiversion::{read_item_for_version, write_item_for_version};
use puffkin_protocol::{
    java::server::play::SSetCreativeSlot,
    ser::{NetworkReadExt, NetworkWriteExt, ReadingError},
};
use puffkin_util::{GameMode, version::JavaMinecraftVersion};
use std::sync::PoisonError;
use tracing::debug;

use crate::{
    context::Context, lock, permission::Permission, player::MAX_NAME_LENGTH, protocol::Protocol,
    wire::read_list,
};

const HOTBARS: usize = 9;
const HOTBAR_SIZE: usize = 9;
/// Where the hotbar starts in the inventory screen.
const HOTBAR_SCREEN_SLOT: usize = 36;

const MAX_VIEWS: usize = 64;
const MAX_VIEW_NAME_LENGTH: usize = 64;

/// What one player saved.
#[derive(Default)]
pub struct Saved {
    hotbars: Option<Hotbars>,
    /// The last [`set_views`] packet, which looks the same in the other direction.
    views: Option<Box<[u8]>>,
}

struct Hotbars {
    active: usize,
    /// All of them behind each other.
    items: Vec<ItemStack>,
}

impl Default for Hotbars {
    fn default() -> Self {
        Self {
            active: 0,
            items: vec![ItemStack::EMPTY.clone(); HOTBARS * HOTBAR_SIZE],
        }
    }
}

impl Hotbars {
    /// The hotbar that is active in the inventory stays empty.
    fn write(&self, version: JavaMinecraftVersion) -> Vec<u8> {
        let mut data = vec![self.active as u8];
        for (hotbar, items) in self.items.chunks(HOTBAR_SIZE).enumerate() {
            for item in items {
                let start = data.len();
                if hotbar == self.active
                    || write_item_for_version(item, version, &mut data).is_err()
                {
                    data.truncate(start);
                    // An empty stack has nothing that could fail.
                    let _ = write_item_for_version(ItemStack::EMPTY, version, &mut data);
                }
            }
        }
        data
    }

    fn switch(&mut self, old: usize, new: usize, inventory: &[ItemStack], items: &[ItemStack]) {
        if old != new {
            self.items[old * HOTBAR_SIZE..][..HOTBAR_SIZE].clone_from_slice(inventory);
        }
        self.items[new * HOTBAR_SIZE..][..HOTBAR_SIZE].clone_from_slice(items);
        self.active = new;
    }
}

impl Context<'_> {
    fn change_saved<T>(self, change: impl FnOnce(&mut Saved) -> T) -> T {
        let mut saved = lock(&self.axiom.saved);
        change(saved.entry(self.player.gameprofile.id).or_default())
    }
}

fn read_index(reader: &mut &[u8], limit: usize) -> Result<Option<usize>, ReadingError> {
    let index = usize::try_from(reader.get_i8()?).ok();
    Ok(index.filter(|index| *index < limit))
}

/// `SetHotbarSlotPacketListener`.
pub fn set_slot(context: Context, reader: &mut &[u8]) -> Result<(), ReadingError> {
    let Some(blocks) = context.blocks() else {
        return Ok(());
    };
    let slot = read_index(reader, HOTBARS * HOTBAR_SIZE)?;
    let item = read_item_for_version(reader, blocks.version());
    if let (Some(slot), Some(item)) = (slot, item)
        && context.may(Permission::PlayerHotbar)
    {
        context.change_saved(|saved| saved.hotbars.get_or_insert_default().items[slot] = item);
    }
    Ok(())
}

/// `SwitchActiveHotbarPacketListener`.
pub fn switch(context: Context, reader: &mut &[u8]) -> Result<(), ReadingError> {
    let Some(blocks) = context.blocks() else {
        return Ok(());
    };
    let old = read_index(reader, HOTBARS)?;
    let new = read_index(reader, HOTBARS)?;
    let items: Option<Vec<_>> = (0..HOTBAR_SIZE)
        .map(|_| read_item_for_version(reader, blocks.version()))
        .collect();
    let (Some(old), Some(new), Some(items)) = (old, new, items) else {
        debug!("Ignored a hotbar of Axiom that can't be translated");
        return Ok(());
    };
    if !context.may(Permission::PlayerHotbar) {
        return Ok(());
    }

    let player = context.player;
    let inventory = player
        .inventory()
        .main_inventory
        .read()
        .unwrap_or_else(PoisonError::into_inner)[..HOTBAR_SIZE]
        .to_vec();
    context.change_saved(|saved| {
        let hotbars = saved.hotbars.get_or_insert_default();
        hotbars.switch(old, new, &inventory, &items);
    });
    if player.gamemode.load() == GameMode::Creative
        && let Some(client) = player.client.java()
    {
        for (slot, item) in items.into_iter().enumerate() {
            let slot = (HOTBAR_SCREEN_SLOT + slot) as i16;
            let packet = SSetCreativeSlot::new(slot, item.into());
            if let Err(error) = client.handle_set_creative_slot(player, packet) {
                debug!("Failed to put an item of an Axiom hotbar into slot {slot}: {error}");
            }
        }
    }
    Ok(())
}

/// `SetEditorViewsPacketListener`.
pub fn set_views(context: Context, reader: &mut &[u8]) -> Result<(), ReadingError> {
    let start = *reader;
    skip_views(reader)?;
    if context.may(Permission::EditorViews) {
        let views = start[..start.len() - reader.len()].into();
        context.change_saved(|saved| saved.views = Some(views));
    }
    Ok(())
}

fn skip_views(reader: &mut &[u8]) -> Result<(), ReadingError> {
    reader.get_uuid()?; // The active view
    read_list(reader, MAX_VIEWS, |reader| {
        reader.get_str_bounded(MAX_VIEW_NAME_LENGTH)?;
        reader.get_uuid()?;
        reader.get_bool()?; // Whether it belongs to a world
        reader.get_option(|reader| reader.get_str_bounded(MAX_NAME_LENGTH))?;
        reader.get_bool()?; // Whether it belongs to a place
        reader.get_option(|reader| {
            for _ in 0..3 {
                reader.get_f64_be()?;
            }
            reader.get_f32_be()?; // Yaw
            reader.get_f32_be() // Pitch
        })
    })?;
    Ok(())
}

/// Gives a player back what they saved.
pub fn send_all(context: Context) {
    let Some(blocks) = context.blocks() else {
        return;
    };
    if blocks.protocol() >= Protocol::V9 {
        return;
    }
    let (hotbars, views) = {
        let saved = lock(&context.axiom.saved);
        let Some(saved) = saved.get(&context.player.gameprofile.id) else {
            return;
        };
        let hotbars = saved.hotbars.as_ref();
        (
            hotbars.map(|hotbars| hotbars.write(blocks.version())),
            saved.views.clone(),
        )
    };
    if let Some(hotbars) = hotbars {
        context.send("axiom:initialize_hotbars", |data| {
            data.write_slice(&hotbars)
        });
    }
    if let Some(views) = views {
        context.send("axiom:set_editor_views", |data| data.write_slice(&views));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use puffkin_data::item::Item;

    fn items(count: u8) -> Vec<ItemStack> {
        vec![ItemStack::new(count, &Item::STONE); HOTBAR_SIZE]
    }

    /// The items of the new hotbar are in the inventory, so they aren't sent.
    #[test]
    fn switching_keeps_the_old_hotbar() {
        let version = JavaMinecraftVersion::V_1_21;
        let mut hotbars = Hotbars::default();
        hotbars.switch(0, 2, &items(1), &items(2));
        hotbars.switch(2, 2, &items(9), &items(3));
        hotbars.switch(2, 1, &items(4), &items(5));

        let data = hotbars.write(version);
        let mut reader = &data[1..];
        let mut counts = Vec::new();
        while !reader.is_empty() {
            let item = read_item_for_version(&mut reader, version).unwrap();
            counts.push(item.item_count);
        }
        assert_eq!(data[0], 1);
        assert_eq!(counts.len(), HOTBARS * HOTBAR_SIZE);
        for (hotbar, count) in [(0, 1), (1, 0), (2, 4), (3, 0), (8, 0)] {
            assert_eq!(counts[hotbar * HOTBAR_SIZE..][..HOTBAR_SIZE], [count; 9]);
        }
    }

    #[test]
    fn views_are_read_to_their_end() {
        let mut data = vec![0; 16];
        data.push(2);
        // One without a world and a place, and one with both.
        data.extend_from_slice(&[1, b'a']);
        data.extend_from_slice(&[0; 16 + 4]);
        data.extend_from_slice(&[1, b'b']);
        data.extend_from_slice(&[0; 16]);
        data.extend_from_slice(&[1, 1, 3, b'a', b':', b'b', 1, 1]);
        data.extend_from_slice(&[0; 3 * 8 + 2 * 4]);
        let mut reader = data.as_slice();
        skip_views(&mut reader).unwrap();
        assert!(reader.is_empty());
        assert!(skip_views(&mut &data[..data.len() - 1]).is_err());
        data[16] = 65;
        assert!(skip_views(&mut data.as_slice()).is_err());
    }
}
