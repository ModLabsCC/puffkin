use puffkin_data::sound::{Sound, SoundCategory};
use puffkin_data::{Block, translation};
use puffkin_inventory::{
    generic_container_screen_handler::create_generic_9x3,
    player::{ender_chest_inventory::EnderChestInventory, player_inventory::PlayerInventory},
    screen_handler::{InventoryPlayer, ScreenHandlerFactory, SharedScreenHandler},
};
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::math::position::BlockPos;
use puffkin_util::text::TextComponent;
use std::any::Any;
use std::sync::{Arc, Mutex};

use crate::block::viewer::{ViewerCountListener, ViewerCountTracker, ViewerCountTrackerExt};
use crate::world::World;

use super::BlockEntity;

pub struct EnderChestScreenFactory {
    pub inventory: Arc<EnderChestInventory>,
    pub tracker: Option<Arc<ViewerCountTracker>>,
}

impl ScreenHandlerFactory for EnderChestScreenFactory {
    fn create_screen_handler(
        &self,
        sync_id: u8,
        player_inventory: &Arc<PlayerInventory>,
        player: &dyn InventoryPlayer,
    ) -> Option<SharedScreenHandler> {
        if !player.is_spectator()
            && let Some(tracker) = &self.tracker
        {
            self.inventory.set_tracker(tracker.clone());
        }
        let handler = create_generic_9x3(sync_id, player_inventory, self.inventory.clone(), player);
        let concrete_arc = Arc::new(Mutex::new(handler));

        Some(concrete_arc as SharedScreenHandler)
    }

    fn get_display_name(&self) -> TextComponent {
        puffkin_macros::translate_cross!(
            translation::java::CONTAINER_ENDERCHEST,
            translation::bedrock::CONTAINER_ENDERCHEST
        )
    }
}

pub struct EnderChestBlockEntity {
    pub position: BlockPos,

    // Viewer
    viewers: Arc<ViewerCountTracker>,
}

impl BlockEntity for EnderChestBlockEntity {
    fn resource_location(&self) -> &'static str {
        Self::ID
    }

    fn get_position(&self) -> BlockPos {
        self.position
    }

    fn from_nbt(_nbt: &NbtCompound, position: BlockPos) -> Self
    where
        Self: Sized,
    {
        Self {
            position,
            viewers: Arc::new(ViewerCountTracker::new()),
        }
    }

    fn write_nbt(&self, _nbt: &mut NbtCompound) {}

    fn chunk_data_nbt(&self) -> Option<NbtCompound> {
        Some(NbtCompound::new())
    }

    fn is_ticking(&self) -> bool {
        true
    }

    fn has_work(&self) -> bool {
        self.viewers.has_changed()
    }

    fn tick(&self, world: &Arc<World>) {
        self.update_viewers(world);
    }

    fn update_viewers(&self, world: &Arc<World>) {
        self.viewers
            .update_viewer_count::<Self>(self, world, &self.position);
    }

    fn bedrock_block_actor_data(
        &self,
        _state_id: puffkin_data::BlockStateId,
    ) -> Option<NbtCompound> {
        Some(super::bedrock::build_container_actor(
            "EnderChest",
            self.position,
            None,
        ))
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

impl ViewerCountListener for EnderChestBlockEntity {
    fn on_container_open(&self, world: &Arc<World>, _position: &BlockPos) {
        self.play_sound(world, Sound::BlockEnderChestOpen);
    }

    fn on_container_close(&self, world: &Arc<World>, _position: &BlockPos) {
        self.play_sound(world, Sound::BlockEnderChestClose);
    }

    fn on_viewer_count_update(&self, world: &Arc<World>, position: &BlockPos, _old: u16, new: u16) {
        world.add_synced_block_event(
            *position,
            &Block::ENDER_CHEST,
            Self::LID_ANIMATION_EVENT_TYPE,
            new as u8,
        );
    }
}

impl EnderChestBlockEntity {
    pub const LID_ANIMATION_EVENT_TYPE: u8 = 1;
    pub const ID: &'static str = "minecraft:ender_chest";

    #[must_use]
    pub fn new(position: BlockPos) -> Self {
        Self {
            position,
            viewers: Arc::new(ViewerCountTracker::new()),
        }
    }

    #[must_use]
    pub fn get_tracker(&self) -> Arc<ViewerCountTracker> {
        self.viewers.clone()
    }

    fn play_sound(&self, world: &Arc<World>, sound: Sound) {
        world.play_sound_fine(
            sound,
            SoundCategory::Blocks,
            &self.position.to_centered_f64(),
            0.5,
            world.random().next_f32() * 0.1 + 0.9,
        );
    }
}
