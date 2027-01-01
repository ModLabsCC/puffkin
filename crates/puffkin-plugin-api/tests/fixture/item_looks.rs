//! A plugin that changes how items look, for the tests of the host

// The component exports only link on wasm, so on native targets this example is empty
#![cfg(target_family = "wasm")]

use puffkin_plugin_api::{
    Context, EventPriority, ItemStackExt, Plugin, PluginMetadata, Result,
    common::NamedColor,
    data_components::DataComponent,
    events,
    item_looks::{self, ItemLook},
    register_plugin,
};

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
            description: "Changes how items look for tests".into(),
            dependencies: Vec::new(),
            permissions: Vec::new(),
        }
    }

    async fn on_load(&self, _context: Context) -> Result<()> {
        item_looks::register(async |request| {
            request.item.matches_item("diamond_sword").await.then(|| {
                ItemLook::new()
                    .line(format!("Seen by {}", request.player.get_name()))
                    .name("Blade")
                    .name_color(NamedColor::Gold)
                    .hide([DataComponent::AttributeModifiers])
                    .frame("test:rare")
                    .replace_lore()
            })
        });
        for (priority, line) in [
            (EventPriority::Low, "Second"),
            (EventPriority::High, "First"),
        ] {
            item_looks::register_with(priority, true, async move |request| {
                item_looks::refresh(&request.player);
                let look = ItemLook::new().line(line);
                request.is_button.then(|| look.name(line))
            });
        }
        // Clients can't read such a frame
        item_looks::register(async |_| Some(ItemLook::new().line("Lost").frame("Not a name")));
        let removed = item_looks::register(async |_| Some(ItemLook::new().line("Still here")));
        events::unregister_event_handler(removed);
        Ok(())
    }
}

register_plugin!(Fixture);
