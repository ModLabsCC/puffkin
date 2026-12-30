//! A plugin that changes containers, for the tests of the host

// The component exports only link on wasm, so on native targets this example is empty
#![cfg(target_family = "wasm")]

use std::sync::OnceLock;

use puffkin_plugin_api::{
    Context, IpcMessage, Plugin, PluginId, PluginMetadata, Result, Server,
    block_entity::BlockEntityType, common::BlockPos, register_plugin,
};

const POS: BlockPos = BlockPos { x: 1, y: 64, z: 1 };

static SERVER: OnceLock<Server> = OnceLock::new();

struct Fixture;

impl Plugin for Fixture {
    fn new() -> Self {
        Self
    }

    fn metadata(&self) -> PluginMetadata {
        PluginMetadata {
            name: "Fixture".into(),
            version: "0.0.0".into(),
            authors: Vec::new(),
            description: "Changes containers for tests".into(),
            dependencies: Vec::new(),
            permissions: Vec::new(),
        }
    }

    async fn on_load(&self, context: Context) -> Result<()> {
        SERVER.get_or_init(|| context.get_server());
        Ok(())
    }

    /// Changes the container at `POS` and answers with what it read there
    async fn handle_ipc_message(&self, _from: PluginId, step: IpcMessage) -> Result<IpcMessage> {
        let server = SERVER.get().ok_or("the plugin was not loaded")?;
        let world = server.get_all_worlds().remove(0);
        let block_entity = world.get_block_entity(POS).ok_or("there is no container")?;
        let read = match (block_entity, &*step) {
            (BlockEntityType::FurnaceBlockEntity(furnace), b"light") => {
                let before = (furnace.get_recipe(), furnace.get_stored_experience());
                furnace.set_lit_time_remaining(300);
                furnace.set_lit_total_time(600);
                furnace.set_cooking_time_spent(80);
                furnace.set_cooking_total_time(81);
                furnace.set_stored_experience(7.5);
                format!("{before:?}")
            }
            (BlockEntityType::FurnaceBlockEntity(furnace), b"put out") => {
                furnace.set_lit_time_remaining(0);
                format!("{} {}", furnace.is_burning(), furnace.get_lit_total_time())
            }
            (BlockEntityType::BrewingStandBlockEntity(stand), _) => {
                stand.set_brew_time(1);
                stand.set_total_brew_time(800);
                stand.set_fuel(-1);
                stand.set_total_fuel(50);
                format!("{} {}", stand.get_brew_time(), stand.get_fuel())
            }
            (BlockEntityType::CrafterBlockEntity(crafter), _) => {
                crafter.set_crafting_ticks_remaining(2);
                crafter.get_crafting_ticks_remaining().to_string()
            }
            _ => return Err("there is another container".into()),
        };
        Ok(read.into())
    }
}

register_plugin!(Fixture);
