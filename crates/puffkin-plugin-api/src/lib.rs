//! Rust SDK for plugins targeting `puffkin:plugin@0.2.1`.
//!
//! Implement [`Plugin`] and export it with [`register_plugin!`]. Register handlers in
//! [`Plugin::on_load`]; [`Plugin::new`] and [`Plugin::metadata`] stay synchronous.
//!
//! Generated imports are available through [`host`]. Their signatures follow the WIT:
//! await async calls. Constructors and event/task registration remain synchronous.
//! Recipe and enchantment registration helpers are async, as are the typed methods on
//! [`PersistentDataHolder`]. Initialization installs the SDK's `tracing` subscriber.
//!
//! A suspended callback may overlap another invocation in the same component. Do not
//! hold locks or mutable borrows across `.await`. Callback futures need not be `Send`.
//! Dropping a future does not undo host operations that have already completed.
//!
//! A plugin that computes for ten seconds without a pause is stopped and unloaded, because the
//! server cannot go on in most callbacks. Split long work over several scheduled tasks.
//!
//! A plugin built as a native library is not stopped, and the server cannot see that it waits.
//! While one of its callbacks waits, the server stands still, even in a scheduled task. Wait on a
//! thread of your own, send the answer through a channel and pick it up in a scheduled task. End
//! the thread in [`Plugin::on_unload`].
//!
//! ## Early Development Warning
//! This SDK is in preview. Events are borrowed host resources that handlers read and edit
//! through [`events::EventRef`].
//!

// The derives name this crate the way a plugin does
#[cfg(test)]
extern crate self as puffkin_plugin_api;

use std::sync::{Arc, OnceLock};

pub use puffkin_plugin_macros::{Settings, data_pack, languages};
pub use registry::LocalBoxFuture;

pub mod areas;
pub mod block;
pub mod breaking;
pub mod container;
pub mod cooldown;
pub mod countdown;
pub mod datapack;
pub mod enchantment;
mod entity_data;
mod ext;
pub mod files;
pub mod forms;
pub mod hologram;
pub mod inventory;
pub mod item;
pub mod item_looks;
pub mod java_dialog;
mod keys;
pub mod logging;
pub mod melody;
pub mod menu;
pub mod messages;
pub mod mobs;
pub mod npc;
pub mod packets;
pub mod path;
pub mod permissions;
pub mod persistent_data;
pub mod placeholders;
pub mod question;
pub mod recipe;
pub mod settings;
pub mod team;

pub mod ai;
pub mod commands;
pub mod display;
pub mod events;
pub mod gametest;
mod registry;
pub mod scheduler;
pub mod screen_text;
pub mod services;
pub mod shape;
mod shown;
pub mod sidebar;
pub mod skin;
mod slot;
pub mod solid_boxes;
pub mod transfer;
pub mod voice_chat;
pub mod websocket;
pub mod worldgen;

/// The generated `puffkin:plugin@0.2.1` guest bindings
#[allow(
    clippy::all,
    clippy::pedantic,
    clippy::nursery,
    clippy::cargo,
    clippy::too_many_arguments,
    missing_docs
)]
pub mod wit {
    wit_bindgen::generate!({
        path: "../puffkin-plugin-wit/v0.2",
        world: "plugin",
        pub_export_macro: true,
        additional_type_attributes: {
            "puffkin:plugin/uuid@0.2.1/uuid": [#[derive(PartialEq, Eq, Hash)]],
        },
        chainable_methods: [
            "puffkin:plugin/command@0.2.1#command",
            "puffkin:plugin/command@0.2.1#command-node",
            "puffkin:plugin/text@0.2.1#text-component"
        ]
    });
}

/// Host interfaces, with the async and synchronous functions the WIT declares
pub use wit::puffkin::plugin as host;

/// Command WIT API re-exports.
pub mod command {
    pub use crate::wit::puffkin::plugin::command::{
        Arg, ArgumentType, ClientSuggestions, Command, CommandError, CommandNode, CommandSender,
        CommandSuggestion, CommandSuggestions, ConsumedArgs, StringType, SuggestionRequest,
    };
}

pub use wit::puffkin::plugin::{
    advancement as advancement_wit, bedrock_packets, block_entity, boss_bar,
    command as command_wit, common,
    context::{self, MarketplaceMetadata},
    damage_types as damage_types_wit, data_components, datapack as datapack_wit,
    display as display_wit, enchantments as enchantments_wit, entity,
    entity_statuses as entity_statuses_wit,
    entity_types::EntityType,
    event as events_wit, game_events as game_events_wit, gui, i18n, inventory as inventory_wit,
    ipc, item_stack, java_dialogs, java_packets, particles, permission, player,
    potions as potions_wit, recipe as recipe_wit, scoreboard, screens as screens_wit, server,
    statistics as statistics_wit, uuid, world,
};

// Convenience re-exports of commonly-used plugin types so plugin authors can
// name them directly (e.g. build an `ItemStack` for a GUI or `/give`).
pub use areas::Area;
pub use block::{BlockStateTypeExt, BlockTypeExt, IntoBlockKey};
pub use breaking::{BreakingRule, BreakingTool, WithoutTool};
pub use container::{ContainerKind, ContainerRecipe, ContainerSlot, PlacedContainer};
pub use cooldown::Cooldowns;
pub use countdown::{Countdown, RunningCountdown};
pub use damage_types_wit::DamageType;
pub use datapack::{DatapackInfo, DatapackManager, EnablePosition};
pub use display::{
    BillboardMode, BlockDisplayEntity, DisplayEntity, DisplayEntityExt, DisplayTransformation,
    EntityDisplayExt, InteractionEntity, ItemDisplayEntity, ItemDisplayMode, Quaternionf,
    TextAlignment, TextDisplayEntity, TextDisplayEntityExt, TransformationBuilder, Vector3f,
};
pub use enchantment::{
    AttributeModifierSlot, CustomEnchantment, CustomEnchantmentValue, Enchantment,
    EnchantmentBuilder, EnchantmentError, EnchantmentManager, RegistrableEnchantment,
};
pub use entity_statuses_wit::EntityStatus;
pub use events::{EventAccessError, EventHandler, EventKind, EventRef};
pub use ext::player::{PlayerCooldownExt, PlayerEnderChestExt};
pub use game_events_wit::GameEvent;
pub use hologram::{Hologram, HologramLine, SpawnedHologram};
pub use host::game_rules::{GameRule, GameRuleValue};
pub use host::world::{ChunkBuffer, GenerationPhase};
pub use inventory::{Inventory, PlayerInventory, Sides, SlotAccess, SlotRule};
pub use item::{IntoItemKey, Item, ItemClick, ItemStackExt, ItemUse};
pub use item_looks::ItemLook;
pub use melody::{Melody, PlayingMelody};
pub use menu::{Menu, MenuClick, MenuItem, MenuView};
pub use messages::{MessageKind, Messages, Tell};
pub use mobs::{
    Ageable, AgeableData, Cat, CatData, Creeper, CreeperData, DyeColor, Enderman, EndermanData,
    EntityCastExt, Fox, FoxData, IronGolem, IronGolemData, MobCast, MobData, Sheep, SheepData,
    Shulker, ShulkerData, Slime, SlimeData, Villager, VillagerData, VillagerProfession, Wolf,
    WolfData, Zombie, ZombieData,
};
pub use npc::{Npc, NpcPose, Route, SpawnedNpc, Walk, WalkEnd};
pub use path::{FoundPath, PathFinder};
pub use persistent_data::PersistentDataHolder;
pub use potions_wit::PotionType;
pub use question::Question;
pub use recipe::{
    CookingRecipeBuilder, Ingredient, Recipe, RecipeCategory, RecipeError, RecipeInput, RecipeKind,
    RecipeManager, RegistrableRecipe, ShapedRecipeBuilder, ShapelessRecipeBuilder,
};
pub use screen_text::{ScreenText, TextPart};
pub use screens_wit::Screen;
pub use services::Service;
pub use settings::Settings;
pub use shape::{Particles, Shape};
pub use sidebar::Sidebar;
pub use skin::Skin;
pub use solid_boxes::{BoxClick, SolidBoxes, SpawnedBoxes};
pub use statistics_wit::{CustomStatistic, StatisticCategory};
pub use team::{PlayerTeamExt, ScoreboardTeamExt, Team, TeamSettingsBuilder};
pub use transfer::Transfer;
pub use voice_chat::{ChannelMember, VoiceChannel};
pub use websocket::{WebSocket, WebsocketMessage};
pub use wit::puffkin::plugin::attributes::{Attribute, AttributeModifier, ModifierOperation};
pub use wit::puffkin::plugin::item_stack::{ItemAttributeModifier, ItemStack};
pub use wit::puffkin::plugin::particles::Particle;
pub use wit::puffkin::plugin::player::{
    BedrockMinecraftVersion, BedrockPlayer, JavaMinecraftVersion, JavaPlayer, Player,
};
pub use wit::puffkin::plugin::scoreboard::{CollisionRule, NametagVisibility, TeamSettings};
pub use wit::puffkin::plugin::server::Dimension;
pub use wit::puffkin::plugin::world::{
    Block, BlockDirection, BlockState, BlockStateInfo, EntityData, EquipmentSlot, Flammable,
    LivingEntity, Mob, PathNodeType, RayTraceBlockResult, RayTraceEntityResult, RaycastResult,
    World, WorldBorder,
};
pub use worldgen::{ChunkGenerator, GeneratorManager, register_chunk_generator};

/// Advancement WIT API re-exports.
pub mod advancement {
    pub use crate::wit::puffkin::plugin::advancement::{
        AdvancementDisplay, AdvancementInfo, AdvancementProgress, FrameType,
    };
}

// The types most plugins name directly
pub use host::{
    context::Context,
    event::{Event, EventPriority, EventType},
    ipc::{IpcMessage, PluginId},
    server::Server,
    text::{self, TextComponent},
    world::Entity,
};

/// The result type used by plugin callbacks
pub type Result<T, E = String> = core::result::Result<T, E>;

pub use wit::exports::puffkin::plugin::metadata::PluginMetadata;

/// The entry point of a plugin
///
/// Implement it on one type and hand that type to [`register_plugin!`]; the host creates it once
/// and then drives it through [`on_load`](Self::on_load), the callbacks and [`on_unload`](Self::on_unload)
///
/// Only [`new`](Self::new) and [`metadata`](Self::metadata) are required
#[allow(
    async_fn_in_trait,
    unused_variables,
    reason = "guest futures are intentionally not Send and defaults ignore their arguments"
)]
pub trait Plugin: Send + Sync + 'static {
    /// Creates the plugin
    ///
    /// The host calls this once from the synchronous `init-plugin` export for bootstrap wiring
    /// The [`Context`] and awaitable setup belong in [`on_load`](Self::on_load)
    fn new() -> Self
    where
        Self: Sized;

    /// Returns a pure snapshot of the plugin metadata
    ///
    /// The host reads this once, right after `init-plugin`; it is a synchronous export that
    /// returns by value, so it must not call host imports
    fn metadata(&self) -> PluginMetadata;

    /// Called when the plugin is loaded
    ///
    /// This is where handlers are registered, through the [`Context`] for events, commands and
    /// permissions and through the [`scheduler`], [`ai`] and [`worldgen`] modules for the rest
    ///
    /// Players can be online already, because the plugin also loads when it is reloaded, and when
    /// the server starts it again after a crash. They do not join again, so a plugin that keeps
    /// something for everyone starts with [`Server::get_all_players`]
    ///
    /// # Errors
    ///
    /// An error fails the load: the host reports it as an initialization failure, calls
    /// [`on_unload`](Self::on_unload) and discards the plugin
    async fn on_load(&self, context: Context) -> Result<()> {
        Ok(())
    }

    /// Called before the plugin goes away
    ///
    /// The host also calls this after a failed [`on_load`](Self::on_load), so it has to cope with
    /// registrations that are only partly done
    ///
    /// Spawned futures should end here, the host drops the ones still running 5 seconds later
    ///
    /// # Errors
    ///
    /// The host ignores the result at every call site, so an error here is dropped
    async fn on_unload(&self, context: Context) -> Result<()> {
        Ok(())
    }

    /// Called when another plugin sends this one a message with [`host::ipc::send_ipc_message`]
    ///
    /// `sender` is the name of the sending plugin, and the sender awaits the reply; the default
    /// rejects every message
    ///
    /// # Errors
    ///
    /// The error string reaches the sender as the inner `Err` of its `send_ipc_message` call
    async fn handle_ipc_message(
        &self,
        sender: PluginId,
        message: IpcMessage,
    ) -> Result<IpcMessage, String> {
        Err("this plugin cannot receive messages".to_string())
    }
}

trait ErasedPlugin: Send + Sync {
    fn metadata(&self) -> PluginMetadata;
    fn on_load(&self, context: Context) -> LocalBoxFuture<'_, Result<()>>;
    fn on_unload(&self, context: Context) -> LocalBoxFuture<'_, Result<()>>;
    fn handle_ipc_message(
        &self,
        sender: PluginId,
        message: IpcMessage,
    ) -> LocalBoxFuture<'_, Result<IpcMessage, String>>;
}

impl<P: Plugin> ErasedPlugin for P {
    fn metadata(&self) -> PluginMetadata {
        Plugin::metadata(self)
    }

    fn on_load(&self, context: Context) -> LocalBoxFuture<'_, Result<()>> {
        Box::pin(Plugin::on_load(self, context))
    }

    fn on_unload(&self, context: Context) -> LocalBoxFuture<'_, Result<()>> {
        Box::pin(Plugin::on_unload(self, context))
    }

    fn handle_ipc_message(
        &self,
        sender: PluginId,
        message: IpcMessage,
    ) -> LocalBoxFuture<'_, Result<IpcMessage, String>> {
        Box::pin(Plugin::handle_ipc_message(self, sender, message))
    }
}

static PLUGIN: OnceLock<Arc<dyn ErasedPlugin>> = OnceLock::new();

// The plugin is cloned out of the cell, so no borrow of the cell outlives the lookup
fn plugin() -> Arc<dyn ErasedPlugin> {
    #[allow(
        clippy::expect_used,
        reason = "the host calls init-plugin before any callback"
    )]
    PLUGIN
        .get()
        .cloned()
        .expect("init-plugin must run before other plugin callbacks")
}

/// The functions [`register_plugin!`] forwards every export to, not part of the public API
///
/// Each one is a thin hop into a table in this crate; keeping them here instead of in the macro
/// means the logic is compiled once and the expansion stays easy to read
#[doc(hidden)]
pub mod runtime {
    use super::{
        Arc, Context, IpcMessage, OnceLock, PLUGIN, Plugin, PluginId, PluginMetadata, Result,
        plugin,
    };
    use crate::{
        Event, Server, ai, commands, events, files,
        host::{
            command::{
                CommandError, CommandSender, CommandSuggestions, ConsumedArgs, SuggestionRequest,
            },
            world::{ChunkBuffer, Entity, GenerationPhase},
        },
        menu, question, scheduler, worldgen,
    };

    pub use crate::gametest::{
        invoke_async_test, invoke_block_predicate, invoke_entity_predicate, invoke_test,
        invoke_void,
    };

    pub fn init_plugin<P: Plugin>() {
        let _ = tracing::subscriber::set_global_default(crate::logging::WitSubscriber::new());
        PLUGIN.get_or_init(|| Arc::new(P::new()));
    }

    #[must_use]
    pub fn metadata() -> PluginMetadata {
        plugin().metadata()
    }

    static SERVER: OnceLock<Server> = OnceLock::new();

    pub(crate) fn server() -> Result<&'static Server> {
        Ok(SERVER.get().ok_or("The server takes until on_load")?)
    }

    pub async fn on_load(context: Context) -> Result<()> {
        files::set_folder(context.get_data_folder());
        SERVER.get_or_init(|| context.get_server());
        plugin().on_load(context).await
    }

    pub async fn on_unload(context: Context) -> Result<()> {
        question::close_all().await;
        menu::close_all().await;
        plugin().on_unload(context).await
    }

    pub async fn handle_event(event_id: u32, server: Server, event: &Event) {
        events::dispatch(event_id, server, event).await;
    }

    pub async fn handle_command(
        command_id: u32,
        sender: CommandSender,
        server: Server,
        args: ConsumedArgs,
    ) -> Result<i32, CommandError> {
        commands::dispatch_command(command_id, sender, server, args).await
    }

    pub async fn handle_command_suggestion(
        handler_id: u32,
        sender: CommandSender,
        server: Server,
        request: SuggestionRequest,
    ) -> CommandSuggestions {
        commands::dispatch_suggestion(handler_id, sender, server, request).await
    }

    pub async fn handle_task(handler_id: u32, server: Server) {
        scheduler::dispatch(handler_id, server).await;
    }

    pub async fn handle_ipc_message(
        sender: PluginId,
        message: IpcMessage,
    ) -> Result<IpcMessage, String> {
        plugin().handle_ipc_message(sender, message).await
    }

    pub async fn handle_ai_goal_can_start(goal_id: u32, server: Server, entity: Entity) -> bool {
        ai::can_start(goal_id, server, entity).await
    }

    pub async fn handle_ai_goal_should_continue(
        goal_id: u32,
        server: Server,
        entity: Entity,
    ) -> bool {
        ai::should_continue(goal_id, server, entity).await
    }

    pub async fn handle_ai_goal_start(goal_id: u32, server: Server, entity: Entity) {
        ai::start(goal_id, server, entity).await;
    }

    pub async fn handle_ai_goal_tick(goal_id: u32, server: Server, entity: Entity) {
        ai::tick(goal_id, server, entity).await;
    }

    pub async fn handle_ai_goal_stop(goal_id: u32, server: Server, entity: Entity) {
        ai::stop(goal_id, server, entity).await;
    }

    pub async fn handle_generate_phase(
        generator_id: u32,
        phase: GenerationPhase,
        chunk: ChunkBuffer,
    ) {
        worldgen::dispatch(generator_id, phase, chunk).await;
    }
}

/// Runtime glue used by [`register_plugin!`] on native (`cdylib`) targets to bridge
/// `wit-bindgen`'s Rust-level `register_import_resolver` and `cabi_realloc` to the host loader
#[cfg(not(target_family = "wasm"))]
#[doc(hidden)]
pub mod native_wit_rt {
    use core::ptr::NonNull;

    struct SendPtr(*mut ());

    // SAFETY: The host passes a thread-safe context pointer (or null) alongside a `'static`
    // resolver function pointer whose lifetime spans the loaded dynamic library.
    unsafe impl Send for SendPtr {}
    // SAFETY: Same as `Send`; the host resolver is required to be safe to invoke concurrently.
    unsafe impl Sync for SendPtr {}

    pub unsafe fn cabi_realloc(
        old_ptr: *mut u8,
        old_len: usize,
        align: usize,
        new_len: usize,
    ) -> *mut u8 {
        // SAFETY: forwards the host's allocation request unchanged to wit-bindgen's allocator.
        unsafe { wit_bindgen::rt::cabi_realloc(old_ptr, old_len, align, new_len) }
    }

    pub unsafe fn set_import_resolver(
        resolver: unsafe extern "C" fn(*mut (), *const u8, usize, *const u8, usize) -> *mut (),
        ctx: *mut (),
    ) {
        let ctx = SendPtr(ctx);
        // SAFETY: the resolver and context stay valid for the lifetime of the loaded library.
        unsafe {
            wit_bindgen::rt::register_import_resolver(move |module, name| {
                let ctx = &ctx;
                let ptr = resolver(
                    ctx.0,
                    module.as_ptr(),
                    module.len(),
                    name.as_ptr(),
                    name.len(),
                );
                NonNull::new(ptr)
            });
        }
    }
}

/// Registers a type as the plugin and exports the plugin world from the final component
///
/// Call it once, at the top level of the plugin crate, with a type that implements [`Plugin`]
///
/// # Why this is a macro
///
/// `init-plugin` has to construct your plugin type, and the generated `Guest` traits are
/// implemented in the crate that exports them
///
/// The macro implements the three `Guest` traits of the world (the callbacks, `metadata` and the
/// `GameTest` callbacks) on a private type and exports it, so no symbol has to be resolved at
/// link time; each method forwards to this crate's tables and holds no logic of its own
///
/// ```rust,ignore
/// register_plugin!(MyPlugin);
/// ```
#[macro_export]
macro_rules! register_plugin {
    ($plugin_type:ty) => {
        const _: () = {
            struct PuffkinPluginComponent;

            impl $crate::wit::Guest for PuffkinPluginComponent {
                fn init_plugin() {
                    $crate::runtime::init_plugin::<$plugin_type>();
                }

                async fn on_load(
                    context: $crate::host::context::Context,
                ) -> ::core::result::Result<(), ::std::string::String> {
                    $crate::runtime::on_load(context).await
                }

                async fn on_unload(
                    context: $crate::host::context::Context,
                ) -> ::core::result::Result<(), ::std::string::String> {
                    $crate::runtime::on_unload(context).await
                }

                async fn handle_event(
                    event_id: u32,
                    server: $crate::host::server::Server,
                    event: &$crate::host::event::Event,
                ) {
                    $crate::runtime::handle_event(event_id, server, event).await;
                }

                async fn handle_command(
                    command_id: u32,
                    sender: $crate::host::command::CommandSender,
                    server: $crate::host::server::Server,
                    args: $crate::host::command::ConsumedArgs,
                ) -> ::core::result::Result<i32, $crate::host::command::CommandError> {
                    $crate::runtime::handle_command(command_id, sender, server, args).await
                }

                async fn handle_command_suggestion(
                    handler_id: u32,
                    sender: $crate::host::command::CommandSender,
                    server: $crate::host::server::Server,
                    request: $crate::host::command::SuggestionRequest,
                ) -> $crate::host::command::CommandSuggestions {
                    $crate::runtime::handle_command_suggestion(handler_id, sender, server, request)
                        .await
                }

                async fn handle_task(handler_id: u32, server: $crate::host::server::Server) {
                    $crate::runtime::handle_task(handler_id, server).await;
                }

                async fn handle_ipc_message(
                    sender: $crate::host::ipc::PluginId,
                    message: $crate::host::ipc::IpcMessage,
                ) -> ::core::result::Result<$crate::host::ipc::IpcMessage, ::std::string::String>
                {
                    $crate::runtime::handle_ipc_message(sender, message).await
                }

                async fn handle_ai_goal_can_start(
                    goal_id: u32,
                    server: $crate::host::server::Server,
                    entity: $crate::host::world::Entity,
                ) -> bool {
                    $crate::runtime::handle_ai_goal_can_start(goal_id, server, entity).await
                }

                async fn handle_ai_goal_should_continue(
                    goal_id: u32,
                    server: $crate::host::server::Server,
                    entity: $crate::host::world::Entity,
                ) -> bool {
                    $crate::runtime::handle_ai_goal_should_continue(goal_id, server, entity).await
                }

                async fn handle_ai_goal_start(
                    goal_id: u32,
                    server: $crate::host::server::Server,
                    entity: $crate::host::world::Entity,
                ) {
                    $crate::runtime::handle_ai_goal_start(goal_id, server, entity).await;
                }

                async fn handle_ai_goal_tick(
                    goal_id: u32,
                    server: $crate::host::server::Server,
                    entity: $crate::host::world::Entity,
                ) {
                    $crate::runtime::handle_ai_goal_tick(goal_id, server, entity).await;
                }

                async fn handle_ai_goal_stop(
                    goal_id: u32,
                    server: $crate::host::server::Server,
                    entity: $crate::host::world::Entity,
                ) {
                    $crate::runtime::handle_ai_goal_stop(goal_id, server, entity).await;
                }

                async fn handle_generate_phase(
                    generator_id: u32,
                    phase: $crate::host::world::GenerationPhase,
                    chunk: $crate::host::world::ChunkBuffer,
                ) {
                    $crate::runtime::handle_generate_phase(generator_id, phase, chunk).await;
                }
            }

            impl $crate::wit::exports::puffkin::plugin::metadata::Guest for PuffkinPluginComponent {
                fn get_metadata() -> $crate::wit::exports::puffkin::plugin::metadata::PluginMetadata
                {
                    $crate::runtime::metadata()
                }
            }

            impl $crate::wit::exports::puffkin::plugin::gametest_callbacks::Guest
                for PuffkinPluginComponent
            {
                fn invoke_void(callback: $crate::gametest::VoidCallbackId) {
                    $crate::runtime::invoke_void(&callback);
                }

                fn invoke_test(
                    callback: $crate::gametest::TestCallbackId,
                    test: $crate::gametest::Test,
                ) {
                    $crate::runtime::invoke_test(&callback, test);
                }

                async fn invoke_async_test(
                    callback: $crate::gametest::AsyncTestCallbackId,
                    test: $crate::gametest::Test,
                ) {
                    $crate::runtime::invoke_async_test(&callback, test).await;
                }

                fn invoke_block_predicate(
                    callback: $crate::gametest::BlockPredicateCallbackId,
                    permutation: $crate::gametest::BlockPermutation,
                ) -> bool {
                    $crate::runtime::invoke_block_predicate(&callback, permutation)
                }

                fn invoke_entity_predicate(
                    callback: $crate::gametest::EntityPredicateCallbackId,
                    entity: &$crate::host::world::Entity,
                ) -> bool {
                    $crate::runtime::invoke_entity_predicate(&callback, entity)
                }
            }

    $crate::wit::export!(PuffkinPluginComponent with_types_in $crate::wit);

            #[cfg(not(target_family = "wasm"))]
            #[unsafe(export_name = "__puffkin_native_wit_cabi_realloc")]
            pub unsafe extern "C" fn __puffkin_native_wit_cabi_realloc(
                old_ptr: *mut u8,
                old_len: usize,
                align: usize,
                new_len: usize,
            ) -> *mut u8 {
                unsafe { $crate::native_wit_rt::cabi_realloc(old_ptr, old_len, align, new_len) }
            }

            #[cfg(not(target_family = "wasm"))]
            #[unsafe(export_name = "__puffkin_native_wit_set_import_resolver")]
            pub unsafe extern "C" fn __puffkin_native_wit_set_import_resolver(
                resolver: unsafe extern "C" fn(
                    *mut (),
                    *const u8,
                    usize,
                    *const u8,
                    usize,
                ) -> *mut (),
                ctx: *mut (),
            ) {
                unsafe { $crate::native_wit_rt::set_import_resolver(resolver, ctx) };
            }
        };
    };
}
