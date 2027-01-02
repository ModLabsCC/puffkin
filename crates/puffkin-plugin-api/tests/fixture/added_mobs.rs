//! A plugin that spawns a mob of a data pack, for the tests of the host

// The component exports only link on wasm, so on native targets this example is empty
#![cfg(target_family = "wasm")]

use puffkin_plugin_api::{
    Context, EntityType, Plugin, PluginMetadata, Result, common::Position, host::world::EntityData,
    register_plugin,
};

const PLACE: Position = (8.5, 64.0, 8.5);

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
            description: "Spawns an added mob for tests".into(),
            dependencies: Vec::new(),
            permissions: Vec::new(),
        }
    }

    async fn on_load(&self, context: Context) -> Result<()> {
        let worlds = context.get_server().get_all_worlds();
        let world = worlds.first().ok_or("no world")?;
        let spawn = async |name: &str, data| {
            let name = name.to_owned();
            world.spawn_entity_by_name(name, PLACE, data).await
        };
        let named = EntityData::new([]).text("CustomName", "Rocky");
        for data in [None, Some(named)] {
            let golem = spawn("fixture:golem", data).await.ok_or("no golem")?;
            let (base, name) = (golem.get_type(), golem.get_type_name());
            if base != EntityType::IronGolem || name != "fixture:golem" {
                return Err(format!("{name} is a {base:?}"));
            }
        }
        for name in ["fixture:missing", "player"] {
            if spawn(name, None).await.is_some() {
                return Err(format!("there is a {name}"));
            }
        }
        Ok(())
    }
}

register_plugin!(Fixture);
