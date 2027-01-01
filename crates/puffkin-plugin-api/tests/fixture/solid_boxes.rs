//! A plugin with a machine that is solid, for the tests of the host

// The component exports only link on wasm, so on native targets this example is empty
#![cfg(target_family = "wasm")]

use puffkin_plugin_api::{
    Context, Plugin, PluginMetadata, Result, SolidBoxes, common::Position, register_plugin,
};

const BODY: (Position, Position) = ((-0.5, 0.0, -0.5), (0.5, 1.5, 0.5));
const BUTTON: (Position, Position) = ((0.5, 1.0, -0.1), (0.6, 1.2, 0.1));
const DOOR: (Position, Position) = ((0.5, 0.0, -0.5), (0.7, 0.9, -0.3));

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
            description: "Makes a machine solid for tests".into(),
            dependencies: Vec::new(),
            permissions: Vec::new(),
        }
    }

    async fn on_load(&self, context: Context) -> Result<()> {
        let worlds = context.get_server().get_all_worlds();
        let world = worlds.first().ok_or("no world")?;
        let machine = SolidBoxes::new((8.5, 64.0, 8.5))
            .with_box(BODY.0, BODY.1)
            .with_box(BUTTON.0, BUTTON.1);
        // The door opens, the machine moves up and another click removes it
        let machine = machine.on_click(async |_, click| {
            let boxes = &click.boxes;
            let place = boxes.place();
            let _ = match (click.index, click.is_attack) {
                (1, false) => boxes.set_boxes([BODY, DOOR]),
                (1, true) => boxes.move_to((place.0, place.1 + 10.0, place.2)),
                _ => {
                    boxes.remove();
                    Ok(())
                }
            };
        });
        machine.pause(std::time::Duration::ZERO).spawn(world)?;

        let thin = SolidBoxes::new((8.5, 80.0, 8.5))
            .with_box(BODY.0, BODY.1)
            .with_box((0.0, 0.0, 0.0), (4.0, 0.1, 4.0));
        let Err(error) = thin.spawn(world) else {
            return Err("a thin plate is possible".into());
        };
        if !error.contains("box 1") {
            return Err(error);
        }
        // It stays without the handle
        SolidBoxes::new((8.5, 90.0, 8.5))
            .with_box(BODY.0, BODY.1)
            .spawn(world)?;
        Ok(())
    }
}

register_plugin!(Fixture);
