//! Test fixture compiled to a component by `tests/component.rs`, not a distributable plugin

// The component exports only link on wasm, so on native targets this example is empty
#![cfg(target_family = "wasm")]

use std::{fmt::Display, time::Duration};

use puffkin_plugin_api::{
    Context, Enchantment, EventPriority, Item, ItemStack, ItemStackExt, Menu, MenuItem, Messages,
    Player, Plugin, PluginMetadata, Result, Server, Tell, TextComponent,
    ai::{AiGoal, register_ai_goal},
    commands::{CommandHandler, CommandSuggestionHandler},
    data_pack,
    display::EntityDisplayExt,
    events::{EventHandler, EventRef, PlayerChatEvent, unregister_event_handler},
    gametest::{register_async_test, register_entity_predicate, register_void_callback},
    host::{
        command::{
            Command, CommandError, CommandNode, CommandSender, CommandSuggestion,
            CommandSuggestions, ConsumedArgs, SuggestionRequest,
        },
        ipc, scheduler,
        world::{ChunkBuffer, Entity},
    },
    languages,
    menu::ClickType,
    register_plugin,
    scheduler::{schedule_delayed_task, schedule_repeating_task},
    worldgen::{ChunkGenerator, register_chunk_generator},
};

data_pack!("tests/fixture/datapack");

struct Fixture;

struct ChatGuard;

impl EventHandler<PlayerChatEvent> for ChatGuard {
    async fn handle(&self, _server: Server, event: EventRef<'_, PlayerChatEvent>) {
        let Ok(mut chat) = event.get() else {
            return;
        };
        // has_permission is an async import, so the handler suspends here
        if !chat.player.has_permission("fixture.chat".to_string()).await {
            chat.cancelled = true;
            let _ = event.set(chat);
        }
    }
}

struct Ping;

impl CommandHandler for Ping {
    async fn handle(
        &self,
        sender: CommandSender,
        _server: Server,
        _args: ConsumedArgs,
    ) -> Result<i32, CommandError> {
        Ok(i32::from(
            sender.has_permission("fixture.ping".to_string()).await,
        ))
    }
}

struct Suggest;

impl CommandSuggestionHandler for Suggest {
    async fn suggest(
        &self,
        _sender: CommandSender,
        _server: Server,
        request: SuggestionRequest,
    ) -> CommandSuggestions {
        CommandSuggestions {
            start: request.start,
            length: request.remaining.len() as u32,
            values: vec![CommandSuggestion {
                value: "fixture".into(),
                tooltip: None,
            }],
        }
    }
}

struct NotDisplay;

impl AiGoal for NotDisplay {
    async fn can_start(&self, _server: Server, entity: Entity) -> bool {
        // A failed cast leaves the original entity available for another cast
        entity.as_display().is_none() && entity.as_interaction().is_none()
    }

    async fn start(&self, _server: Server, _entity: Entity) {
        scheduler::cancel_task(101);
    }
    async fn tick(&self, _server: Server, _entity: Entity) {
        scheduler::cancel_task(102);
    }
    async fn stop(&self, _server: Server, _entity: Entity) {
        scheduler::cancel_task(103);
    }
}

struct Flat;

impl ChunkGenerator for Flat {
    async fn generate_surface(&self, chunk: ChunkBuffer) {
        chunk.fill_layer(chunk.get_min_y(), 1);
    }
}

impl Plugin for Fixture {
    fn new() -> Self {
        Self
    }

    fn metadata(&self) -> PluginMetadata {
        PluginMetadata {
            name: "fixture".into(),
            version: "0.0.0".into(),
            authors: Vec::new(),
            description: "puffkin-plugin-api test fixture".into(),
            dependencies: Vec::new(),
            permissions: Vec::new(),
        }
    }

    async fn on_load(&self, context: Context) -> Result<()> {
        use puffkin_plugin_api::{
            PlayerCooldownExt, PlayerEnderChestExt, enchantment::EnchantmentBuilder,
            recipe::ShapedRecipeBuilder,
        };
        context.register_event_handler::<PlayerChatEvent, _>(
            ChatGuard,
            EventPriority::Normal,
            true,
        );
        let ping = Command::new(&["ping".to_string()], "replies when allowed").execute(Ping);
        let node = CommandNode::literal("complete").suggest(Suggest);
        context
            .register_command(ping.then(node), "fixture.ping".to_string())
            .await;
        register_closures(&context).await;
        Messages::new(languages!("tests/fixture/lang")).load()?;
        let player = context
            .get_server()
            .get_player_by_name("fixture")
            .ok_or("missing fixture player")?;
        assert_eq!(player.get_cooldown_ticks("diamond"), Some(12));
        player
            .set_all_ender_chest_items([Some(ItemStack::new("minecraft:diamond", 2))])
            .await;
        player.set_all_ender_chest_items([]).await;
        player
            .set_all_ender_chest_items(std::iter::repeat_with(|| None).take(30))
            .await;
        ShapedRecipeBuilder::new("fixture:diamond", ItemStack::of("diamond", 2))
            .pattern(["   ", " D ", " D "])
            .key('D', "diamond")
            .register_to_context(&context)
            .await
            .map_err(|error| error.to_string())?;
        EnchantmentBuilder::new("fixture:test", TextComponent::text("Test"))
            .register_to_context(&context)
            .await
            .map_err(|error| error.to_string())?;
        tracing::info!("fixture loaded");
        register_ai_goal(NotDisplay);
        register_entity_predicate(Entity::is_on_ground);
        register_chunk_generator(Flat);
        let done = register_void_callback(|| {});
        register_async_test(move |test| async move {
            let _ = test.succeed_when(done);
        });
        let message = std::cell::Cell::new("fixture task ran".to_string());
        schedule_delayed_task(20, move |server| async move {
            server
                .broadcast_message(
                    TextComponent::text(&message.into_inner()),
                    TextComponent::text("Server"),
                )
                .await;
        });
        schedule_repeating_task(20, 40, |server| async move {
            server
                .broadcast_message(
                    TextComponent::text("fixture repeating task ran"),
                    TextComponent::text("Server"),
                )
                .await;
        });
        Ok(())
    }

    async fn on_unload(&self, _context: Context) -> Result<()> {
        scheduler::cancel_task(77);
        Ok(())
    }

    async fn handle_ipc_message(
        &self,
        sender: ipc::PluginId,
        message: ipc::IpcMessage,
    ) -> Result<ipc::IpcMessage> {
        if sender == "helpers" {
            use puffkin_plugin_api::{
                IntoBlockKey, IntoItemKey, PersistentDataHolder, TransformationBuilder,
                enchantment::EnchantmentBuilder,
                forms::{FormResponse, SimpleFormBuilder},
                recipe::{Ingredient, ShapedRecipeBuilder},
            };
            let item = ItemStack::of("diamond", 2);
            assert!(item.matches_item("diamond").await);
            assert_eq!("diamond".into_item_key(), "minecraft:diamond");
            assert_eq!("custom:item".into_item_key(), "custom:item");
            assert_eq!("stone".into_block_key(), "minecraft:stone");
            assert_eq!("custom:block".into_block_key(), "custom:block");
            item.set_string("fixture", "owner", "guest").await;
            assert_eq!(
                item.get_string("fixture", "owner").await.as_deref(),
                Some("guest")
            );
            assert!(
                ShapedRecipeBuilder::new("fixture:invalid", item)
                    .pattern(["DD"])
                    .key('D', "minecraft:diamond")
                    .validate()
                    .is_ok()
            );
            assert_eq!(
                Ingredient::tag("planks"),
                Ingredient::Tag("minecraft:planks".into())
            );
            assert_eq!(
                Ingredient::from("custom:ruby"),
                Ingredient::Item("custom:ruby".into())
            );
            assert_eq!(
                Ingredient::from("#logs"),
                Ingredient::Tag("minecraft:logs".into())
            );
            assert_eq!(
                Ingredient::from("#minecraft:planks"),
                Ingredient::Tag("minecraft:planks".into())
            );
            assert_eq!(
                Ingredient::from(["coal", "charcoal"]),
                Ingredient::OneOf(vec!["minecraft:coal".into(), "minecraft:charcoal".into()])
            );
            assert!(
                EnchantmentBuilder::new("", TextComponent::text("Invalid"))
                    .validate()
                    .is_err()
            );
            let _form =
                SimpleFormBuilder::new(TextComponent::text("Title"), TextComponent::text("Body"))
                    .button(TextComponent::text("OK"), None)
                    .build();
            assert!(matches!(
                FormResponse::parse(Some("0".into())),
                FormResponse::Simple(0)
            ));
            assert_eq!(
                TransformationBuilder::new()
                    .uniform_scale(2.0)
                    .build()
                    .scale
                    .x,
                2.0
            );
            check_cancelled_tasks()?;
            return Ok(b"helpers passed".to_vec());
        }
        // cancel_task is a synchronous import; the send is an async one and has to be awaited
        scheduler::cancel_task(0);
        ipc::send_ipc_message(sender, message)
            .await
            .map_err(|()| "ipc send failed".to_string())?
    }
}

async fn register_closures(context: &Context) {
    // Captured state is borrowed by every call, without a clone for each of them
    let prefix = String::from("watched");
    context.listen::<PlayerChatEvent>(async move |server, chat| {
        let text = TextComponent::text(&format!("{prefix} {}", chat.message));
        server
            .broadcast_message(text, TextComponent::text("Server"))
            .await;
    });
    let removed = context.listen::<PlayerChatEvent>(|_server, _chat| async move {
        scheduler::cancel_task(200);
    });
    assert!(unregister_event_handler(removed));
    context.listen_mut::<PlayerChatEvent>(async |_server, chat| {
        if chat.message == "loud" {
            chat.message.make_ascii_uppercase();
        }
    });

    let color = CommandNode::literal("color")
        .suggest_from(async |_sender, _server, _request| ["gray", "green", "red"]);
    let heal = Command::new(&["heal".into()], "Heals you").run(async |sender, _server, _args| {
        let player = sender.as_player().ok_or("Only players can be healed")?;
        player.set_health(20.0);
        Ok(1)
    });
    context
        .register_command(heal.then(color), "fixture.heal".into())
        .await;
    context.listen::<PlayerChatEvent>(async |_server, chat| {
        if chat.message == "shop" {
            open_shop(&chat.player).await;
        }
        if chat.message == "bought" {
            let values: &[(&str, &dyn Display)] = &[("item", &"<red>Sword"), ("price", &100)];
            chat.player.tell_success("shop.bought", values);
            chat.player.tell("shop.closed", &[]);
        }
        if chat.message == "realm" {
            let player = chat.player.clone();
            puffkin_plugin_api::scheduler::spawn(async move {
                let answers = format!("answers {:?}", create_realm(&player).await);
                let reply = ipc::send_ipc_message(answers, Vec::new()).await;
                assert!(matches!(reply, Ok(Ok(_))));
            });
        }
        if chat.message == "compass" {
            let compass = Item::of("compass")
                .count(2)
                .name("<green>To the spawn")
                .lore(["Right-click", "to go there"])
                .enchant(Enchantment::Sharpness, 3)
                .unbreakable()
                .data("fixture", "price", 100)
                .action("spawn");
            assert!(chat.player.give(compass).await.is_none());
        }
    });
    context.on_item_use("spawn", async |click| {
        assert!(click.block.is_none());
        let reply = ipc::send_ipc_message("slow".into(), Vec::new()).await;
        assert!(matches!(reply, Ok(Ok(_))));
    });
}

async fn create_realm(player: &Player) -> Option<(String, usize, bool)> {
    let name = player
        .ask_text("Name?")
        .check(|name| {
            if name.len() < 3 {
                Err("Too short")
            } else {
                Ok(())
            }
        })
        .time_limit(Duration::from_secs(1))
        .await?;
    let biome = player
        .ask_choice("Biome?", ["Forest", "Desert"])
        .details("It stays")
        .time_limit(Duration::from_secs(1))
        .await?;
    let sure = player
        .ask_yes_no("Sure?")
        .time_limit(Duration::from_secs(1));
    Some((name, biome, sure.await?))
}

async fn open_shop(player: &Player) {
    let item = |name: &str| ItemStack::of(name, 1);
    let button = |name: &'static str| {
        MenuItem::button(item(name), async move |click| {
            if click.kind == ClickType::Drop {
                let _ = ipc::send_ipc_message("slow".into(), Vec::new()).await;
            }
            let clicked = format!("{name}_{:?}_{}", click.kind, click.slot);
            click.menu.set_item(4, item(&clicked.to_lowercase())).await;
        })
    };
    Menu::new("Shop", 1)
        .fill(item("glass"))
        .item(0, item("sign"))
        .item(1, button("sword"))
        .button(2, item("door"), async |click| click.menu.close().await)
        .list(5..7, [button("a"), button("b"), button("c")])
        .next_page(8, item("arrow"))
        .free_slots([3])
        .on_close(async |menu| {
            assert!(!menu.is_open());
            let reply = ipc::send_ipc_message("closed".into(), Vec::new()).await;
            assert!(matches!(reply, Ok(Ok(_))));
        })
        .open(player)
        .await;
}

fn check_cancelled_tasks() -> Result<()> {
    use std::sync::Arc;
    let captured = Arc::new(());
    let delayed = Arc::downgrade(&captured);
    let task = schedule_delayed_task(20, move |_server| async move {
        drop(captured);
    });
    puffkin_plugin_api::scheduler::cancel_task(task);
    if delayed.upgrade().is_some() {
        return Err("cancelled delayed task retains its closure".into());
    }

    let captured = Arc::new(());
    let repeating = Arc::downgrade(&captured);
    let task = schedule_repeating_task(20, 40, move |_server| {
        let captured = Arc::clone(&captured);
        async move { drop(captured) }
    });
    puffkin_plugin_api::scheduler::cancel_task(task);
    if repeating.upgrade().is_some() {
        return Err("cancelled repeating task retains its closure".into());
    }
    Ok(())
}

register_plugin!(Fixture);
