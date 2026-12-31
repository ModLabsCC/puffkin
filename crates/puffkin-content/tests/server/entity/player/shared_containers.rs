use crate::test_support::{self, java_sound_recipient};
use puffkin_core::block::entities::chest::ChestBlockEntity;
use puffkin_core::entity::EntityBase;
use puffkin_data::Block;
use puffkin_data::dimension::Dimension;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_inventory::generic_container_screen_handler::create_generic_9x3;
use puffkin_inventory::player::player_inventory::PlayerInventory;
use puffkin_inventory::screen_handler::{
    InventoryPlayer, ScreenHandlerFactory, SharedScreenHandler,
};
use puffkin_inventory::{Clearable, Inventory};
use puffkin_protocol::java::server::play::SClickSlot;
use puffkin_protocol::{MultiVersionJavaPacket, RawPacket};
use puffkin_util::math::position::BlockPos;
use puffkin_util::text::TextComponent;
use puffkin_world::chunk::ChunkData;
use puffkin_world::world::BlockFlags;
use std::sync::{Arc, Mutex, PoisonError};

pub(super) struct ChestFactory(pub(super) Arc<ChestBlockEntity>);

impl ScreenHandlerFactory for ChestFactory {
    fn create_screen_handler(
        &self,
        sync_id: u8,
        player_inventory: &Arc<PlayerInventory>,
        player: &dyn InventoryPlayer,
    ) -> Option<SharedScreenHandler> {
        let menu = create_generic_9x3(sync_id, player_inventory, self.0.clone(), player);
        Some(Arc::new(Mutex::new(menu)))
    }

    fn get_display_name(&self) -> TextComponent {
        TextComponent::empty()
    }
}

/// Both click in the same tick, and only one of them can get the stack.
#[tokio::test(flavor = "multi_thread")]
async fn two_players_cannot_take_the_same_stack() -> Result<(), Box<dyn std::error::Error>> {
    const ROUNDS: usize = 2000;
    const SHIFT_CLICK: u8 = 1;

    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let pos = BlockPos::new(8, 64, 8);
    let chunks = &world.level.loaded_chunks;
    chunks.insert(pos.chunk_position(), ChunkData::empty_sync(0, 0));
    let state = Block::CHEST.default_state.id;
    world.set_block_state(&pos, state, BlockFlags::empty());
    let chest = Arc::new(ChestBlockEntity::new(pos));
    world.add_block_entity(chest.clone());

    let (first, _first_peer) = java_sound_recipient(&server, &world, "First")?;
    let (second, _second_peer) = java_sound_recipient(&server, &world, "Second")?;
    let players = [first, second];
    for player in &players {
        player.get_entity().set_pos(pos.up().to_f64());
        player.open_handled_screen(&ChestFactory(chest.clone()), Some(pos));
    }

    for round in 0..ROUNDS {
        chest.set_stack(0, ItemStack::new(1, &Item::DIAMOND));
        for player in &players {
            player.inventory().clear();
            let menu = player.current_screen_handler.lock();
            let menu = menu.unwrap_or_else(PoisonError::into_inner).clone();
            let sync_id = menu
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .sync_id();
            // Slot 0, no changes predicted and nothing in the hand.
            let payload = vec![sync_id, 0, 0, 0, 0, SHIFT_CLICK, 0, 0];
            player.inbound_packets.push(RawPacket {
                id: SClickSlot::to_id(CURRENT_MC_VERSION),
                payload: payload.into(),
            });
        }
        server.tick_players_and_network();

        let taken: u32 = players
            .iter()
            .map(|player| player.inventory().count_item(&Item::DIAMOND))
            .sum();
        assert_eq!(taken, 1, "round {round}");
        assert!(chest.is_empty());
    }
    Ok(())
}
