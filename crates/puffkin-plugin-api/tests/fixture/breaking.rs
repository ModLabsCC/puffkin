//! A plugin that changes how blocks break, for the tests of the host

// The component exports only link on wasm, so on native targets this example is empty
#![cfg(target_family = "wasm")]

use puffkin_plugin_api::{
    BreakingRule, BreakingTool, Context, EventPriority, Item, Plugin, PluginMetadata, Result,
    Server, WithoutTool,
    breaking::{Hardness, level},
    common::{BlockPos, Hand},
    events::{BlockBreakEvent, EventHandler, EventRef},
    register_plugin,
};

const MACHINE: BlockPos = BlockPos { x: 8, y: 65, z: 10 };

/// Whoever has the wrong tool breaks nothing and gets a drill
struct GiveDrill;

impl EventHandler<BlockBreakEvent> for GiveDrill {
    async fn handle(&self, _server: Server, event: EventRef<'_, BlockBreakEvent>) {
        if event.has_right_tool() != Ok(false) {
            return;
        }
        let drill = BreakingTool::new().name("fixture:drill");
        let drill = Item::of("stick").breaking_tool(drill.speed(12.0).level(4));
        if let Ok(mut data) = event.get() {
            if let Some(player) = &data.player {
                let drill = drill.build();
                player.set_item_in_hand(Hand::Right, Some(drill)).await;
            }
            data.cancelled = true;
            let _ = event.set(data);
        }
    }
}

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
            description: "Changes how blocks break for tests".into(),
            dependencies: Vec::new(),
            permissions: Vec::new(),
        }
    }

    async fn on_load(&self, context: Context) -> Result<()> {
        let worlds = context.get_server().get_all_worlds();
        let world = worlds.first().ok_or("no world")?;
        BreakingRule::hardness(12.0)
            .tools(["#minecraft:pickaxes", "fixture:drill"])
            .level(level::IRON)
            .without_tool(WithoutTool::Never)
            .set_at(world, MACHINE)?;
        let rule = BreakingRule::at(world, MACHINE).ok_or("no rule for the machine")?;
        if !matches!(rule.get_hardness(), Hardness::Value(12.0)) {
            return Err("another rule for the machine".into());
        }

        BreakingRule::own_hardness()
            .tools(["fixture:drill"])
            .set_for(world, "stone")?;
        BreakingRule::unbreakable().set_for(world, "dirt")?;
        if !BreakingRule::remove_for(world, "dirt") || BreakingRule::of(world, "dirt").is_some() {
            return Err("the rule for dirt stays".into());
        }

        let air = (MACHINE.x, MACHINE.y + 1, MACHINE.z);
        let rule = BreakingRule::hardness(1.0);
        if rule.set_at(world, air).is_ok()
            || rule.set_for(world, "fixture:nothing").is_ok()
            || BreakingRule::hardness(-1.0).set_for(world, "stone").is_ok()
        {
            return Err("a rule that makes no sense is possible".into());
        }
        context.register_event_handler(GiveDrill, EventPriority::Normal, true);
        Ok(())
    }
}

register_plugin!(Fixture);
