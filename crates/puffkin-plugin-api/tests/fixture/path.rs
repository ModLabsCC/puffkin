//! A plugin that looks for paths, for the tests of the host

// The component exports only link on wasm, so on native targets this example is empty
#![cfg(target_family = "wasm")]

use puffkin_plugin_api::{
    Context, PathFinder, Plugin, PluginMetadata, Result, common::Position, register_plugin,
};

const START: Position = (2.5, 64.0, 2.5);
const BEHIND_THE_WALL: Position = (2.5, 64.0, 8.5);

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
            description: "Looks for paths for tests".into(),
            dependencies: Vec::new(),
            permissions: Vec::new(),
        }
    }

    /// Fails if it finds anything else than the path around the end of the wall
    async fn on_load(&self, context: Context) -> Result<()> {
        let worlds = context.get_server().get_all_worlds();
        let world = worlds.first().ok_or("no world")?;
        let finder = PathFinder::new().reach(0);
        let path = finder.find(world, START, BEHIND_THE_WALL).await;
        let path = path.ok_or("no path")?;
        let (last, length) = (path.places.last().copied(), path.length(START));
        if !path.arrives || last != Some(BEHIND_THE_WALL) || !(20.0..24.0).contains(&length) {
            return Err(format!("{path:?} is {length} blocks long"));
        }
        // Nobody knows the way through a world that is not there.
        let far = finder.most_blocks(50).find(world, START, (1e12, 64.0, 0.0));
        let few = finder.most_blocks(20).find(world, START, BEHIND_THE_WALL);
        if far.await.is_some() || few.await.is_none_or(|path| path.arrives) {
            return Err("a path that is too long".into());
        }
        Ok(())
    }
}

register_plugin!(Fixture);
