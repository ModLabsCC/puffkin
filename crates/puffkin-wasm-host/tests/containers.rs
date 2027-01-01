//! Runs `container_fixture` of `puffkin-plugin-api` on the real host.
//!
//! The fixture is compiled for `wasm32-wasip3`, so the first run needs
//! `rustup target add wasm32-wasip3`

// The Android emulator job has no cargo to build the fixture with
#![cfg(not(target_os = "android"))]

mod fixture;

use std::{
    error::Error,
    iter::once,
    sync::{Arc, Mutex, MutexGuard, PoisonError, atomic::Ordering},
};

use puffkin_core::{
    block::{
        common::anvil,
        entities::{
            BlockEntity, brewing_stand::BrewingStandBlockEntity, chest::ChestBlockEntity,
            crafter::CrafterBlockEntity, furnace::FurnaceBlockEntity,
            furnace_like_block_entity::CookingBlockEntityBase, hopper::HopperBlockEntity,
        },
    },
    content::Content,
    custom_container::{ContainerHolder, ContainerPlace},
    entity::EntityBase,
    plugin::{
        PluginManager,
        events::block::{AnvilDamageCause, GeneratorDelayEvent},
    },
    server::{Server, recipe::Cooking},
};
use puffkin_data::{
    Block, BlockStateId,
    block_properties::{CrafterLikeProperties, FurnaceLikeProperties},
    data_component_impl::{CustomNameImpl, PotionContentsImpl},
    dimension::Dimension,
    item::Item,
    item_stack::ItemStack,
    potion::Potion,
    recipes::CookingRecipeKind,
};
use puffkin_inventory::{
    Inventory,
    crafting::{
        crafting_inventory::CraftingInventory, crafting_screen_handler::match_crafting_recipe,
    },
    generic_container_screen_handler::create_generic_9x3,
    player::player_inventory::PlayerInventory,
    screen_handler::{InventoryPlayer, ScreenHandlerFactory, SharedScreenHandler},
};
use puffkin_nbt::compound::NbtCompound;
use puffkin_protocol::{
    codec::{item_stack_seralizer::OptionalItemStackHash, var_int::VarInt},
    java::server::play::{SClickSlot, SlotActionType},
};
use puffkin_test_support::{java_sound_recipient, server_with};
use puffkin_util::{math::position::BlockPos, text::TextComponent};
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
        fixture::build("container_fixture", &path)?;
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

fn saved(block_entity: &(impl BlockEntity + ?Sized)) -> NbtCompound {
    let mut nbt = NbtCompound::new();
    block_entity.write_nbt(&mut nbt);
    nbt
}

fn potion(potion: &Potion) -> ItemStack {
    let mut stack = ItemStack::new(1, &Item::POTION);
    stack.set_data_component(PotionContentsImpl {
        potion_id: Some(potion.id.into()),
        custom_color: None,
        custom_effects: Vec::new(),
        custom_name: None,
    });
    stack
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
    stand.set_stack(0, potion(&Potion::WATER));
    stand.set_stack(3, ItemStack::new(1, &Item::NETHER_WART));
    assert_eq!(plugin.tell("brew").await?, "1 0");
    let restarted = BrewingStandBlockEntity::from_nbt(&saved(&*stand), POS);
    let total = |value: &std::sync::atomic::AtomicI32| value.load(Ordering::Relaxed);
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

#[tokio::test(flavor = "multi_thread")]
async fn plugins_change_what_containers_make() -> Result<(), Box<dyn Error>> {
    let plugin = Plugin::load().await?;
    let world = plugin
        .server
        .get_world_from_dimension(&Dimension::OVERWORLD);
    let place = |pos: &BlockPos, block: &Block, entity: Arc<dyn BlockEntity>| {
        world.set_block_state(pos, block.default_state.id, BlockFlags::empty());
        world.add_block_entity(entity);
    };
    plugin.tell("listen").await?;

    let furnace = Arc::new(FurnaceBlockEntity::new(POS));
    place(&POS, &Block::FURNACE, furnace.clone());
    furnace.set_stack(1, ItemStack::new(2, &Item::COAL));
    let cook = || {
        furnace.set_cooking_total_time(1);
        furnace.tick(&world);
        (
            furnace.get_input_item().item_count,
            furnace.get_output_item(),
        )
    };

    furnace.set_stack(0, ItemStack::new(5, &Item::POTATO));
    let (left, output) = cook();
    assert_eq!(
        (left, output.item, output.item_count),
        (4, &Item::GOLD_INGOT, 2)
    );
    assert_eq!(
        output
            .get_custom_name()
            .cloned()
            .map(TextComponent::get_text),
        Some("Made here".into())
    );
    assert_eq!(
        plugin.tell("events").await?,
        "FurnaceBurnEvent in minecraft:overworld: 2 coal -> \n\
         FurnaceSmeltEvent in minecraft:overworld: 5 potato -> \
         2 gold_ingot called Made here"
    );
    // The output no longer holds what the recipe makes, and the furnace goes on anyway.
    let (left, output) = cook();
    assert_eq!((left, output.item_count), (3, 4));
    let restarted = FurnaceBlockEntity::from_nbt(&saved(&*furnace), POS);
    assert!(restarted.can_accept_recipe_output(furnace.current_recipe().as_ref(), 64));
    // Two do not fit any more, so it waits and keeps the potato.
    furnace.set_stack(2, output.copy_with_count(63));
    let (left, output) = cook();
    assert_eq!(
        (left, output.item_count, furnace.get_cooking_time_spent()),
        (3, 63, 0)
    );

    let cook_one = |item: &'static Item| {
        furnace.set_stack(0, ItemStack::new(2, item));
        furnace.set_stack(2, ItemStack::EMPTY.clone());
        let (left, output) = cook();
        (left, output.item, output.item_count)
    };
    assert_eq!(cook_one(&Item::RAW_COPPER), (1, &Item::EMERALD, 1));
    let (left, output, _) = cook_one(&Item::SAND);
    assert_eq!((left, output), (1, &Item::AIR));
    // The plugin takes the input during the event, so nothing may come out of it.
    let (left, output, _) = cook_one(&Item::RAW_IRON);
    assert_eq!((left, output), (0, &Item::AIR));
    // More than a stack is refused.
    assert_eq!(cook_one(&Item::KELP), (1, &Item::DRIED_KELP, 1));
    let events = plugin.tell("events").await?;
    assert!(
        events.contains("a stack of minecraft:gold_ingot holds 64 at most"),
        "{events}"
    );

    let stand = Arc::new(BrewingStandBlockEntity::new(POS));
    place(&POS, &Block::BREWING_STAND, stand.clone());
    for slot in 0..3 {
        stand.set_stack(slot, potion(&Potion::WATER));
    }
    stand.set_stack(3, ItemStack::new(2, &Item::NETHER_WART));
    stand.change_brew_time(1);
    stand.tick(&world);
    assert_eq!(stand.get_stack(0).item, &Item::HONEY_BOTTLE);
    assert!(stand.get_stack(1).are_equal(&potion(&Potion::AWKWARD)));
    assert!(stand.get_stack(2).is_empty());
    assert_eq!(stand.get_stack(3).item_count, 1);
    assert_eq!(
        plugin.tell("events").await?,
        "BrewEvent in minecraft:overworld: \
         1 potion, 1 potion, 1 potion, 2 nether_wart -> \
         1 honey_bottle called Made here, 1 potion, nothing"
    );

    let honey = stand.get_stack(0);
    let above = POS.up();
    let hopper = Arc::new(HopperBlockEntity::new(above));
    place(&POS, &Block::CHEST, Arc::new(ChestBlockEntity::new(POS)));
    place(&above, &Block::HOPPER, hopper.clone());
    hopper.set_stack(0, honey.copy_with_count(3));
    hopper.tick(&world);
    assert_eq!(hopper.get_stack(0).item_count, 2);
    assert_eq!(
        plugin.tell("events").await?,
        "InventoryMoveItemEvent in minecraft:overworld: \
         1 honey_bottle called Made here -> "
    );

    plugin.server.stop();
    plugin.server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn plugins_decide_what_hoppers_do_with_a_slot() -> Result<(), Box<dyn Error>> {
    let plugin = Plugin::load().await?;
    let world = plugin
        .server
        .get_world_from_dimension(&Dimension::OVERWORLD);
    let place = |pos: &BlockPos, block: &Block, entity: Arc<dyn BlockEntity>| {
        world.set_block_state(pos, block.default_state.id, BlockFlags::empty());
        world.add_block_entity(entity);
    };
    let furnace = Arc::new(FurnaceBlockEntity::new(POS));
    let hopper = Arc::new(HopperBlockEntity::new(POS.up()));
    place(&POS, &Block::FURNACE, furnace.clone());
    place(&POS.up(), &Block::HOPPER, hopper.clone());
    // Once more than it has something to move, so that it also waits for the next change.
    let run_hopper = || {
        for _ in 0..4 {
            hopper.cooldown_time.store(0, Ordering::Relaxed);
            hopper.tick(&world);
        }
        [0, 1].map(|slot| furnace.get_stack(slot).item)
    };

    assert_eq!(
        plugin.tell("set rules").await?,
        "[Some(SlotRule { insert: SlotAccess { sides: Sides { bits: 2 }, \
         items: Some([\"minecraft:raw_iron\"]) }, \
         extract: SlotAccess { sides: Sides { bits: 0 }, items: None } }), \
         Some(SlotRule { insert: SlotAccess { sides: Sides { bits: 62 }, \
         items: Some([\"#coals\", \"stick\"]) }, \
         extract: SlotAccess { sides: Sides { bits: 0 }, items: None } }), None, None]\n\
         [Err(\"there is no slot 3, only 3 slots\"), \
         Err(\"there is no item or tag \\\"minecraft:ore\\\"\"), \
         Err(\"there is no item or tag \\\"#minecraft:ore\\\"\")]"
    );
    hopper.set_stack(0, ItemStack::new(2, &Item::POTATO));
    hopper.set_stack(1, ItemStack::new(1, &Item::STICK));
    assert_eq!(run_hopper(), [&Item::AIR, &Item::STICK]);
    let with_rules = saved(&*furnace);
    assert!(with_rules.has("puffkin:slot_rules"));
    let restarted = FurnaceBlockEntity::from_nbt(&with_rules, POS);
    assert_eq!(saved(&restarted), with_rules);

    // The hopper waits, and has to notice that it can go on.
    assert_eq!(plugin.tell("remove rules").await?, "None");
    assert_eq!(run_hopper(), [&Item::POTATO, &Item::STICK]);
    assert!(!saved(&*furnace).has("puffkin:slot_rules"));

    plugin.server.stop();
    plugin.server.shutdown().await;
    Ok(())
}

struct ChestFactory(Arc<ChestBlockEntity>);

impl ScreenHandlerFactory for ChestFactory {
    fn create_screen_handler(
        &self,
        sync_id: u8,
        player_inventory: &Arc<PlayerInventory>,
        player: &dyn InventoryPlayer,
    ) -> Option<SharedScreenHandler> {
        let chest = self.0.clone();
        let menu = create_generic_9x3(sync_id, player_inventory, chest, player);
        Some(Arc::new(std::sync::Mutex::new(menu)))
    }

    fn get_display_name(&self) -> TextComponent {
        TextComponent::empty()
    }
}

fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[tokio::test(flavor = "multi_thread")]
async fn plugins_see_what_a_drag_does_and_which_block_was_closed() -> Result<(), Box<dyn Error>> {
    const LEFT: i8 = 0;
    const RIGHT: i8 = 1;
    let plugin = Plugin::load().await?;
    let world = plugin
        .server
        .get_world_from_dimension(&Dimension::OVERWORLD);
    let chest = Arc::new(ChestBlockEntity::new(POS));
    world.set_block_state(&POS, Block::CHEST.default_state.id, BlockFlags::empty());
    world.add_block_entity(chest.clone());
    let (player, _peer) = java_sound_recipient(&plugin.server, &world, "Dragger")?;
    player.get_entity().set_pos(POS.up().to_f64());
    plugin.tell("listen").await?;

    let menu = || lock(&player.current_screen_handler).clone();
    let drag = |cursor: ItemStack, slots: &[i16], button: i8| {
        let menu = menu();
        let sync_id = {
            let menu = lock(&menu);
            let behaviour = menu.get_behaviour();
            *lock(&behaviour.cursor_stack) = cursor;
            behaviour.sync_id
        };
        let steps = once((-999, 0))
            .chain(slots.iter().map(|slot| (*slot, 1)))
            .chain(once((-999, 2)));
        for (slot, step) in steps {
            let click = SClickSlot {
                sync_id: VarInt(sync_id.into()),
                revision: VarInt(0),
                slot,
                button: button << 2 | step,
                mode: SlotActionType::QuickCraft,
                length_of_array: VarInt(0),
                array_of_changed_slots: Vec::new(),
                carried_item: OptionalItemStackHash(None),
            };
            player.on_slot_click(click, &plugin.server);
        }
        let menu = lock(&menu);
        lock(&menu.get_behaviour().cursor_stack).item_count
    };

    player.open_handled_screen(&ChestFactory(chest.clone()), Some(POS));
    let stone = |count| ItemStack::new(count, &Item::STONE);
    chest.set_stack(2, stone(60));
    assert_eq!(drag(stone(20), &[0, 1, 2], LEFT), 4);
    let counts = [0, 1, 2].map(|slot| chest.get_stack(slot).item_count);
    assert_eq!(counts, [6, 6, 64]);
    assert_eq!(
        plugin.tell("events").await?,
        "nothing yet\nnothing yet\nnothing yet\nnothing yet\n\
         DragKind::Split: 0 has 6 stone, 1 has 6 stone, 2 has 64 stone, 4 stone left"
    );
    // The game clicks a single slot instead.
    assert_eq!(drag(stone(4), &[1], RIGHT), 3);
    assert_eq!(chest.get_stack(1).item_count, 7);
    assert_eq!(
        plugin.tell("events").await?,
        "nothing yet\nnothing yet\nDragKind::OneEach: 1 has 7 stone, 3 stone left"
    );

    player.close_handled_screen();
    player.open_handled_screen(&ChestFactory(chest), None);
    player.close_handled_screen();
    assert_eq!(
        plugin.tell("events").await?,
        "closed 1 64 1 in minecraft:overworld\nclosed no block"
    );

    plugin.server.stop();
    plugin.server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn plugins_see_the_items_that_players_drop() -> Result<(), Box<dyn Error>> {
    const FIRST_SLOT_OF_HOTBAR: i16 = 36;
    let plugin = Plugin::load().await?;
    let world = plugin
        .server
        .get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, _peer) = java_sound_recipient(&plugin.server, &world, "Dropper")?;
    player.get_entity().set_pos(POS.up().to_f64());
    plugin.tell("listen").await?;
    let throw = || {
        let click = SClickSlot {
            sync_id: VarInt(0),
            revision: VarInt(0),
            slot: FIRST_SLOT_OF_HOTBAR,
            button: SClickSlot::BUTTON_DROP_STACK,
            mode: SlotActionType::Throw,
            length_of_array: VarInt(0),
            array_of_changed_slots: Vec::new(),
            carried_item: OptionalItemStackHash(None),
        };
        player.on_slot_click(click, &plugin.server);
        player.inventory().held_item().item_count
    };

    let mut sword = ItemStack::new(1, &Item::DIAMOND_SWORD);
    sword.set_data_component(CustomNameImpl {
        name: TextComponent::text("Dawn"),
    });
    player.inventory().set_held_item(sword);
    assert_eq!(throw(), 1);
    assert!(world.entities.load().is_empty());
    let told = plugin.tell("events").await?;
    assert!(
        told.ends_with(" drops 1 diamond_sword called Dawn"),
        "{told}"
    );

    (player.inventory()).set_held_item(ItemStack::new(5, &Item::DIRT));
    assert_eq!(throw(), 0);
    let dropped = world
        .entities
        .load()
        .first()
        .map(|item| item.get_entity().entity_id);
    let dropped = dropped.ok_or("nothing was dropped")?;
    assert_eq!(
        plugin.tell("events").await?,
        format!("{dropped} drops 5 dirt")
    );

    plugin.server.stop();
    plugin.server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn plugins_read_change_and_remove_recipes() -> Result<(), Box<dyn Error>> {
    let plugin = Plugin::load().await?;
    let manager = &plugin.server.recipe_manager;
    let describe = || {
        let ids = manager.recipe_ids().into_iter();
        let recipes = ids.map(|id| format!("{:?}", manager.recipe(&id)));
        recipes.collect::<Vec<_>>()
    };
    let first_change = |before: &[String]| {
        let after = describe();
        assert_eq!(after.len(), before.len());
        let mut changes = after.into_iter().zip(before);
        changes
            .find(|(after, before)| after != *before)
            .map(|(after, _)| after)
    };
    let of_the_game = describe();
    assert!(of_the_game.len() > 1000);
    assert_eq!(plugin.tell("write recipes back").await?, "");
    assert_eq!(first_change(&of_the_game), None);

    let grid = |stacks: [ItemStack; 2]| {
        let grid = CraftingInventory::new(2, 2);
        for (slot, stack) in stacks.into_iter().enumerate() {
            grid.set_stack(slot, stack);
        }
        match_crafting_recipe(&grid, Some(&**manager)).map(|result| result.to_item_stack())
    };
    let coal = |count| ItemStack::new(count, &Item::CHARCOAL);
    let stick = |name: &str| {
        let mut stick = ItemStack::new(1, &Item::STICK);
        stick.set_custom_name(name.to_owned());
        stick
    };
    let log = || [ItemStack::new(1, &Item::OAK_LOG), ItemStack::EMPTY.clone()];
    assert!(grid(log()).is_some());
    assert_eq!(
        plugin
            .tell("change recipes")
            .await?
            .lines()
            .collect::<Vec<_>>(),
        [
            r#"["cs"]"#,
            r#"c = 4 Ingredient::Tag("minecraft:coals") any"#,
            r#"s = 1 Ingredient::Item("minecraft:stick") 1 stick called Made here"#,
            "removed [true, false, false]",
        ]
    );
    assert!(grid(log()).is_none());
    assert!(grid([coal(3), stick("Made here")]).is_none());
    assert!(grid([coal(4), stick("Made there")]).is_none());
    let diamonds = grid([coal(4), stick("Made here")]).ok_or("no diamonds")?;
    assert_eq!(diamonds.item_count, 2);
    assert_eq!(diamonds.get_hover_name(), "Made here");
    let raw_iron = ItemStack::new(1, &Item::RAW_IRON);
    let iron = Cooking::find(
        Some(
            &plugin
                .server
                .get_world_from_dimension(&Dimension::OVERWORLD),
        ),
        &raw_iron,
        CookingRecipeKind::Smelting,
    );
    let iron = iron.ok_or("no iron")?;
    assert_eq!((iron.time(), iron.result().item_count), (100, 3));

    let before = describe();
    assert_eq!(
        plugin
            .tell("wrong recipes")
            .await?
            .lines()
            .collect::<Vec<_>>(),
        [
            r#"there is no item "minecraft:no_such_item""#,
            "an input takes 1 to 99 items, not 0",
            "the output is more than one stack",
            "a recipe has 1 to 9 inputs, not 0",
            "a pattern needs one to three rows of the same length, up to three characters long",
            "the pattern has '?', which stands for nothing",
            "a campfire takes only one item",
            "the recipe has no output",
            "the server has rules of its own for such a recipe",
            r#""Not a name" is no valid name for a recipe"#,
        ]
    );
    assert_eq!(first_change(&before), None);

    plugin.server.stop();
    plugin.server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn plugins_add_containers_of_their_own() -> Result<(), Box<dyn Error>> {
    let plugin = Plugin::load().await?;
    let world = plugin
        .server
        .get_world_from_dimension(&Dimension::OVERWORLD);
    let tell = async |step: &str| plugin.tell(&format!("kind: {step}")).await;
    let cauldron = Block::CAULDRON.default_state.id;
    world.set_block_state(&POS, cauldron, BlockFlags::empty());
    assert_eq!(
        tell("mistakes").await?.lines().collect::<Vec<_>>(),
        [
            r#""Crucible" is not a name like "example:crucible""#,
            "a container can't have this screen",
            "the screen has 5 slots, so there is no slot 5",
            r#"there is no item or tag "ore""#,
            r#"there are two recipes "wrong""#,
            r#"recipe "wrong": there is no item "minecraft:ore""#,
            r#"recipe "wrong": slot 2 is not for inputs"#,
            r#"recipe "wrong": slot 0 is not for outputs"#,
            r#"recipe "wrong": the outputs don't fit into the container"#,
            r#"there is no item "minecraft:ore""#,
            r#"there is no kind of container "fixture:a""#,
        ]
    );
    tell("register").await?;
    assert_eq!(tell("place").await?, "fixture:crucible");
    let container = world.get_custom_container(&POS).ok_or("no container")?;
    let place = ContainerPlace {
        world: world.clone(),
        holder: ContainerHolder::Block(POS),
    };
    let run = |ticks: usize| {
        for _ in 0..ticks {
            container.tick(&place);
        }
        [0, 1, 2].map(|slot| container.get_stack(slot).item_count)
    };

    assert_eq!(
        tell("fill").await?,
        "fixture:crucible at 64, made None, 1 dirt left\n\
         ContainerWork { recipe: None, spent: 0, total: 0, burn-left: 0, burn-total: 0 }"
    );
    let work = container.work();
    assert_eq!((work.spent, work.total), (1, 3));
    let (player, _peer) = java_sound_recipient(&plugin.server, &world, "Smith")?;
    player.get_entity().set_pos(POS.up().to_f64());
    world.players.store(Arc::new(vec![player.clone()]));
    assert_eq!(tell("open").await?, "true");
    // Not hot yet, so it cools down.
    assert_eq!(run(5), [5, 2, 0]);
    assert_eq!(container.work().spent, 0);
    tell("heat").await?;
    assert_eq!(run(25), [2, 1, 5]);
    assert_eq!(container.get_stack(2).get_hover_name(), "Made here");
    player.close_handled_screen();
    assert_eq!(
        plugin.tell("events").await?.lines().collect::<Vec<_>>(),
        [
            "Smith opened, 1 there",
            "nobody changed 0: nothing -> 5 copper_ingot called Made here",
            "nobody changed 1: nothing -> 2 iron_ingot",
            "start bronze 200",
            "done bronze: 4 gold_ingot",
            "a stack of minecraft:stick holds 64 at most",
            "the outputs don't fit into the container",
            "Smith closed, 0 there",
        ]
    );
    let nbt = saved(&*world.get_block_entity(&POS).ok_or("no block entity")?);
    let made = nbt
        .get_compound("data")
        .and_then(|data| data.get_compound("fixture"));
    assert_eq!(made.and_then(|data| data.get_int("made")), Some(1));

    tell("unregister").await?;
    assert_eq!(tell("open").await?, "false");
    assert_eq!(run(1), [2, 1, 5]);
    tell("register").await?;
    assert_eq!(
        tell("entity").await?,
        "true false true, nothing, 2 iron_ingot, nothing\na player can't have a container"
    );
    assert_eq!(tell("remove").await?, "[true, false] true");
    assert!(world.get_custom_container(&POS).is_none());
    assert_eq!(world.get_block(&POS), &Block::CAULDRON);

    plugin.server.stop();
    plugin.server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn plugins_decide_what_damages_anvils() -> Result<(), Box<dyn Error>> {
    use AnvilDamageCause::{Fell, Used};
    let plugin = Plugin::load().await?;
    let world = plugin
        .server
        .get_world_from_dimension(&Dimension::OVERWORLD);
    let (alex, _peer) = java_sound_recipient(&plugin.server, &world, "Alex")?;
    let (steve, _other_peer) = java_sound_recipient(&plugin.server, &world, "Steve")?;
    let [new, chipped, damaged] = [&Block::ANVIL, &Block::CHIPPED_ANVIL, &Block::DAMAGED_ANVIL]
        .map(|anvil| anvil.default_state.id);
    plugin.tell("look after anvils").await?;

    for (state_id, player, cause, expected) in [
        (new, Some(&alex), Used, new),
        (new, Some(&steve), Used, chipped),
        (chipped, None, Fell, chipped),
        (damaged, None, Fell, BlockStateId::AIR),
    ] {
        let result = anvil::damage(&world, POS, state_id, player.cloned(), cause);
        assert_eq!(result, expected, "{cause:?} {state_id:?}");
    }

    plugin.server.stop();
    plugin.server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn plugins_set_the_speed_of_generators() -> Result<(), Box<dyn Error>> {
    let plugin = Plugin::load().await?;
    let server = &plugin.server;
    let world = server.worlds.load().first().ok_or("no world")?.clone();
    assert_eq!(world.generator_ticks(), 0);
    assert_eq!(plugin.tell("set the speed of generators").await?, "40");
    assert_eq!(world.generator_ticks(), 40);
    for (x, expected) in [(3, 40), (-3, 20)] {
        let pos = BlockPos::new(x, 64, 7);
        let event = GeneratorDelayEvent::new(world.clone(), pos, world.generator_ticks());
        let answer = server.plugin_manager.fire_blocking(server, event);
        assert_eq!((answer.block_pos, answer.ticks), (pos, expected));
    }
    plugin.tell("reset the speed of generators").await?;
    assert_eq!(world.generator_ticks(), 0);

    server.stop();
    server.shutdown().await;
    Ok(())
}
