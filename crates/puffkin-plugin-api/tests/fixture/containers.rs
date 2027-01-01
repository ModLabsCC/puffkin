//! A plugin that changes containers, for the tests of the host

// The component exports only link on wasm, so on native targets this example is empty
#![cfg(target_family = "wasm")]

mod kinds;
mod recipes;

use std::sync::{Mutex, OnceLock};

use puffkin_plugin_api::{
    Context, IpcMessage, Plugin, PluginId, PluginMetadata, Result, Server, Sides, SlotAccess,
    SlotRule,
    block_entity::BlockEntityType,
    common::BlockPos,
    events::{
        AnvilDamageCause, AnvilDamageEvent, BrewEvent, ContainerEvent, EventHandler, EventPriority,
        EventRef, FurnaceBurnEvent, FurnaceSmeltEvent, GeneratorDelayEvent, InventoryCloseEvent,
        InventoryDragEvent, InventoryMoveItemEvent, PlayerDropItemEvent,
    },
    item_stack::ItemStack,
    register_plugin,
    text::TextComponent,
};

const POS: BlockPos = BlockPos { x: 1, y: 64, z: 1 };

static SERVER: OnceLock<Server> = OnceLock::new();
static CONTEXT: OnceLock<Context> = OnceLock::new();
static EVENTS: Mutex<Vec<String>> = Mutex::new(Vec::new());

async fn describe(stacks: &[Option<ItemStack>]) -> String {
    let mut described = Vec::new();
    for stack in stacks {
        described.push(match stack {
            Some(stack) => {
                let name = stack.get_custom_name().await;
                let name = name.map(|name| format!(" called {}", name.get_text()));
                let (count, item) = (stack.get_count().await, stack.get_registry_key().await);
                format!("{count} {item}{}", name.unwrap_or_default())
            }
            None => "nothing".to_owned(),
        });
    }
    described.join(", ")
}

async fn named(item: &str, count: u8) -> ItemStack {
    let stack = ItemStack::new(item, count);
    stack
        .set_custom_name(Some(TextComponent::text("Made here")))
        .await;
    stack
}

/// Remembers what an event says about itself
struct Observer;

impl<E: ContainerEvent> EventHandler<E> for Observer {
    async fn handle(&self, _server: Server, event: EventRef<'_, E>) {
        let Ok(details) = event.container_details() else {
            return;
        };
        let described = format!(
            "{} in {}: {} -> {}",
            E::NAME,
            details.target_world.get_dimension(),
            describe(&details.items).await,
            describe(&details.results).await
        );
        remember(described);
    }
}

fn remember(event: String) {
    if let Ok(mut events) = EVENTS.lock() {
        events.push(event);
    }
}

/// Remembers what players do in windows
struct MenuObserver;

impl EventHandler<InventoryDragEvent> for MenuObserver {
    async fn handle(&self, _server: Server, event: EventRef<'_, InventoryDragEvent>) {
        let Ok(details) = event.details() else {
            return;
        };
        let Some(details) = details else {
            remember("nothing yet".to_owned());
            return;
        };
        let mut described = format!("{:?}:", details.kind);
        for dragged in details.slots {
            let stack = describe(&[Some(dragged.item)]).await;
            described.push_str(&format!(" {} has {stack},", dragged.slot));
        }
        let cursor = describe(&[details.cursor]).await;
        remember(format!("{described} {cursor} left"));
    }
}

impl EventHandler<InventoryCloseEvent> for MenuObserver {
    async fn handle(&self, _server: Server, event: EventRef<'_, InventoryCloseEvent>) {
        let Ok(block) = event.block() else {
            return;
        };
        remember(block.map_or("closed no block".to_owned(), |block| {
            let BlockPos { x, y, z } = block.block_pos;
            let dimension = block.target_world.get_dimension();
            format!("closed {x} {y} {z} in {dimension}")
        }));
    }
}

/// Keeps players from dropping items with a name
struct Keeper;

impl EventHandler<PlayerDropItemEvent> for Keeper {
    async fn handle(&self, _server: Server, event: EventRef<'_, PlayerDropItemEvent>) {
        let Ok(item) = event.item() else {
            return;
        };
        let stack = item.get_item_stack();
        remember(format!(
            "{} drops {}",
            item.get_id(),
            describe(std::slice::from_ref(&stack)).await
        ));
        if let Some(stack) = stack {
            let has_name = stack.get_custom_name().await.is_some();
            let _ = event.update(|event| event.cancelled = has_name);
        }
    }
}

/// Makes something else of some items
struct Changer;

impl EventHandler<FurnaceSmeltEvent> for Changer {
    async fn handle(&self, _server: Server, event: EventRef<'_, FurnaceSmeltEvent>) {
        let (Ok(details), Ok(mut record)) = (event.container_details(), event.get()) else {
            return;
        };
        let changed = match &*record.source_item {
            "potato" => event.set_result(Some(named("minecraft:gold_ingot", 2).await)),
            "kelp" => event.set_result(Some(ItemStack::new("minecraft:gold_ingot", 65))),
            "sand" => event.set_result(None),
            // Like a plugin from before there was a way to set the whole stack.
            "raw_copper" => {
                record.result_item = "minecraft:emerald".to_owned();
                event.set(record).map_err(|error| error.to_string())
            }
            "raw_iron" => {
                let world = details.target_world;
                if let Some(BlockEntityType::FurnaceBlockEntity(furnace)) =
                    world.get_block_entity(POS)
                {
                    furnace.get_container().set_stack(0, None).await;
                }
                Ok(())
            }
            _ => Ok(()),
        };
        if let Err(error) = changed {
            remember(error);
        }
    }
}

impl EventHandler<BrewEvent> for Changer {
    async fn handle(&self, _server: Server, event: EventRef<'_, BrewEvent>) {
        let Ok(details) = event.container_details() else {
            return;
        };
        if let Ok([_, second, _]) = <[_; 3]>::try_from(details.results) {
            let first = Some(named("minecraft:honey_bottle", 1).await);
            let _ = event.set_results([first, second, None]);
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
            description: "Changes containers for tests".into(),
            dependencies: Vec::new(),
            permissions: Vec::new(),
        }
    }

    async fn on_load(&self, context: Context) -> Result<()> {
        SERVER.get_or_init(|| context.get_server());
        CONTEXT.get_or_init(|| context);
        Ok(())
    }

    /// Changes the container at `POS` and answers with what it read there
    async fn handle_ipc_message(&self, _from: PluginId, step: IpcMessage) -> Result<IpcMessage> {
        let context = CONTEXT.get().ok_or("the plugin was not loaded")?;
        if &*step == b"listen" {
            context.register_event_handler::<FurnaceSmeltEvent, _>(
                Changer,
                EventPriority::Normal,
                true,
            );
            context.register_event_handler::<BrewEvent, _>(Changer, EventPriority::Normal, true);
            let last = EventPriority::Highest;
            context.register_event_handler::<FurnaceBurnEvent, _>(Observer, last, true);
            context.register_event_handler::<FurnaceSmeltEvent, _>(Observer, last, true);
            context.register_event_handler::<BrewEvent, _>(Observer, last, true);
            context.register_event_handler::<InventoryMoveItemEvent, _>(Observer, last, true);
            context.register_event_handler::<InventoryDragEvent, _>(MenuObserver, last, true);
            context.register_event_handler::<InventoryCloseEvent, _>(MenuObserver, last, true);
            context.register_event_handler::<PlayerDropItemEvent, _>(Keeper, last, true);
            return Ok(IpcMessage::default());
        }
        if &*step == b"look after anvils" {
            context.listen_mut::<AnvilDamageEvent>(async |_server, damage| match damage.cause {
                AnvilDamageCause::Used => {
                    damage.cancelled = damage
                        .player
                        .as_ref()
                        .is_some_and(|player| player.get_name() == "Alex");
                }
                // It takes no damage, but falls apart when it is nearly broken
                AnvilDamageCause::Fell if damage.new_state_id != 0 => {
                    damage.new_state_id = damage.old_state_id;
                }
                AnvilDamageCause::Fell => {}
            });
            return Ok(IpcMessage::default());
        }
        if &*step == b"set the speed of generators" {
            let server = SERVER.get().ok_or("the plugin was not loaded")?;
            let world = server.get_all_worlds().remove(0);
            world.set_generator_ticks(Some(40));
            context.listen_mut::<GeneratorDelayEvent>(async |_server, generator| {
                if generator.block_pos.x < 0 {
                    generator.ticks /= 2;
                }
            });
            return Ok(world.get_generator_ticks().to_string().into());
        }
        if &*step == b"reset the speed of generators" {
            let server = SERVER.get().ok_or("the plugin was not loaded")?;
            server.get_all_worlds().remove(0).set_generator_ticks(None);
            return Ok(IpcMessage::default());
        }
        if &*step == b"events" {
            let mut events = EVENTS.lock().map_err(|_| "a handler panicked")?;
            return Ok(std::mem::take(&mut *events).join("\n").into());
        }
        let server = SERVER.get().ok_or("the plugin was not loaded")?;
        let recipes = server.get_recipe_manager();
        match &*step {
            b"write recipes back" => return Ok(recipes::write_back(&recipes).await.into()),
            b"change recipes" => return Ok(recipes::change(&recipes).await?.into()),
            b"wrong recipes" => return Ok(recipes::mistakes(&recipes).await.into()),
            _ => {}
        }
        let world = server.get_all_worlds().remove(0);
        if let Some(step) = step.strip_prefix(b"kind: ") {
            return Ok(kinds::handle(step, server, &world).await?.into());
        }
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
            (BlockEntityType::FurnaceBlockEntity(furnace), b"set rules") => {
                let ore = SlotAccess::through(Sides::TOP).only(["minecraft:raw_iron"]);
                let fuel =
                    SlotAccess::through(Sides::around() | Sides::TOP).only(["#coals", "stick"]);
                let furnace = furnace.get_container();
                let set = |slot, insert| {
                    let extract = SlotAccess::closed();
                    furnace.set_slot_rule(slot, Some(&SlotRule { insert, extract }))
                };
                set(0, ore.clone())?;
                set(1, fuel)?;
                let mistakes = [
                    set(3, ore.clone()),
                    set(0, ore.clone().only(["minecraft:ore"])),
                    set(0, ore.only(["#minecraft:ore"])),
                ];
                let rules: Vec<_> = (0..4).map(|slot| furnace.get_slot_rule(slot)).collect();
                format!("{rules:?}\n{mistakes:?}")
            }
            (BlockEntityType::FurnaceBlockEntity(furnace), b"remove rules") => {
                let furnace = furnace.get_container();
                furnace.set_slot_rule(0, None)?;
                furnace.set_slot_rule(1, None)?;
                format!("{:?}", furnace.get_slot_rule(0))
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
