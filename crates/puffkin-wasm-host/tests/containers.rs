//! Runs `container_fixture` of `puffkin-plugin-api` on the real host.
//!
//! The fixture is compiled for `wasm32-wasip3`, so the first run needs
//! `rustup target add wasm32-wasip3`

// The Android emulator job has no cargo to build the fixture with
#![cfg(not(target_os = "android"))]

mod fixture;

use std::{error::Error, sync::Arc};

use puffkin_core::{
    block::entities::{
        BlockEntity, brewing_stand::BrewingStandBlockEntity, crafter::CrafterBlockEntity,
        furnace::FurnaceBlockEntity, furnace_like_block_entity::CookingBlockEntityBase,
    },
    content::Content,
    plugin::PluginManager,
    server::Server,
};
use puffkin_data::{
    Block,
    block_properties::{CrafterLikeProperties, FurnaceLikeProperties},
    data_component_impl::PotionContentsImpl,
    dimension::Dimension,
    item::Item,
    item_stack::ItemStack,
    potion::Potion,
};
use puffkin_inventory::Inventory;
use puffkin_nbt::compound::NbtCompound;
use puffkin_test_support::server_with;
use puffkin_util::math::position::BlockPos;
use puffkin_wasm_host::WasmPluginLoader;
use puffkin_world::{chunk::ChunkData, world::BlockFlags};

const POS: BlockPos = BlockPos::new(1, 64, 1);

struct Plugin {
    server: Arc<Server>,
    name: String,
    _folder: tempfile::TempDir,
}

impl Plugin {
    async fn load() -> Result<Self, Box<dyn Error>> {
        let folder = tempfile::tempdir()?;
        // The host caches compiled plugins next to them, and other tests run at the same time.
        let path = folder.path().join("fixture.wasm");
        std::fs::copy(fixture::build("container_fixture")?, &path)?;
        let server = server_with(&folder, Content::EMPTY, |_| ()).await?;
        let manager: &Arc<PluginManager> = &server.plugin_manager;
        let loader = Arc::new(WasmPluginLoader::new(fixture::LINKS));
        manager.add_loader(&server, loader).await;
        let name = manager.try_load_plugin(&server, &path).await?.name;
        server
            .get_world_from_dimension(&Dimension::OVERWORLD)
            .level
            .loaded_chunks
            .insert(POS.chunk_position(), ChunkData::empty_sync(0, 0));
        Ok(Self {
            server,
            name,
            _folder: folder,
        })
    }

    async fn tell(&self, step: &str) -> Result<String, Box<dyn Error>> {
        let manager = &self.server.plugin_manager;
        let answer = manager.send_message("test", &self.name, step.as_bytes());
        let answer = answer.await.map_err(|()| "the plugin is gone")??;
        Ok(String::from_utf8(answer)?)
    }
}

fn saved(block_entity: &impl BlockEntity) -> NbtCompound {
    let mut nbt = NbtCompound::new();
    block_entity.write_nbt(&mut nbt);
    nbt
}

#[tokio::test(flavor = "multi_thread")]
async fn plugins_change_the_values_of_containers() -> Result<(), Box<dyn Error>> {
    let plugin = Plugin::load().await?;
    let world = plugin
        .server
        .get_world_from_dimension(&Dimension::OVERWORLD);
    let place = |block: &Block, block_entity: Arc<dyn BlockEntity>| {
        world.set_block_state(&POS, block.default_state.id, BlockFlags::empty());
        world.add_block_entity(block_entity);
    };
    let is_lit = || FurnaceLikeProperties::from_state_id(world.get_block_state_id(&POS)).lit;
    let is_crafting =
        || CrafterLikeProperties::from_state_id(world.get_block_state_id(&POS)).crafting;

    // Without fuel, so everything that happens comes from the plugin.
    let furnace = Arc::new(FurnaceBlockEntity::new(POS));
    place(&Block::FURNACE, furnace.clone());
    furnace.set_stack(0, ItemStack::new(2, &Item::POTATO));
    assert_eq!(
        plugin.tell("light").await?,
        r#"(Some("minecraft:baked_potato"), 0.0)"#
    );
    assert!(is_lit());
    furnace.tick(&world);
    assert_eq!(furnace.get_output_item().item, &Item::BAKED_POTATO);
    assert_eq!(furnace.get_lit_time_remaining(), 299);
    // The next potato takes as long as always.
    assert_eq!(furnace.get_cooking_total_time(), 200);
    let restarted = FurnaceBlockEntity::from_nbt(&saved(&*furnace), POS);
    assert!((restarted.stored_experience() - 7.85).abs() < 0.001);
    assert_eq!(plugin.tell("put out").await?, "false 600");
    assert!(!is_lit());
    furnace.tick(&world);
    assert_eq!(furnace.get_lit_time_remaining(), 0);

    let stand = Arc::new(BrewingStandBlockEntity::new(POS));
    place(&Block::BREWING_STAND, stand.clone());
    let potion = |potion: &Potion| {
        let mut stack = ItemStack::new(1, &Item::POTION);
        stack.set_data_component(PotionContentsImpl {
            potion_id: Some(potion.id.into()),
            custom_color: None,
            custom_effects: Vec::new(),
            custom_name: None,
        });
        stack
    };
    stand.set_stack(0, potion(&Potion::WATER));
    stand.set_stack(3, ItemStack::new(1, &Item::NETHER_WART));
    assert_eq!(plugin.tell("brew").await?, "1 0");
    let restarted = BrewingStandBlockEntity::from_nbt(&saved(&*stand), POS);
    let total =
        |value: &std::sync::atomic::AtomicI32| value.load(std::sync::atomic::Ordering::Relaxed);
    assert_eq!(total(&restarted.total_brew_time), 800);
    assert_eq!(total(&restarted.total_fuel), 50);
    stand.tick(&world);
    assert!(stand.get_stack(0).are_equal(&potion(&Potion::AWKWARD)));

    let crafter = Arc::new(CrafterBlockEntity::new(POS));
    place(&Block::CRAFTER, crafter.clone());
    assert_eq!(plugin.tell("craft").await?, "2");
    assert!(is_crafting());
    crafter.tick(&world);
    assert!(is_crafting());
    crafter.tick(&world);
    assert!(!is_crafting());

    plugin.server.stop();
    plugin.server.shutdown().await;
    Ok(())
}
