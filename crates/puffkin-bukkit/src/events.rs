//! Passes the server's events on to the plugins.
//!
//! A handler is only registered once a plugin listens to its kind, so an event nobody wants costs
//! nothing.

use std::sync::{Arc, Mutex, PoisonError};

use puffkin_core::{
    entity::{EntityBase, player::Player},
    plugin::{
        BoxFuture, EventPriority, EventRwHandler, Payload,
        block::{
            block_break::BlockBreakEvent,
            block_burn::BlockBurnEvent,
            block_form::BlockFormEvent,
            block_from_to::BlockFromToEvent,
            block_grow::BlockGrowEvent,
            block_ignite::BlockIgniteEvent,
            block_piston::{BlockPistonExtendEvent, BlockPistonRetractEvent},
            block_place::BlockPlaceEvent,
            block_spread::BlockSpreadEvent,
            leaves_decay::LeavesDecayEvent,
            sign_change::SignChangeEvent,
        },
        entity::{
            entity_combust::EntityCombustEvent,
            entity_damage::EntityDamageEvent,
            entity_death::{EntityDeathEvent, PlayerDeathEvent},
            entity_explode::EntityExplodeEvent,
            entity_pickup_item::EntityPickupItemEvent,
            entity_regain_health::EntityRegainHealthEvent,
            entity_spawn::EntitySpawnEvent,
            entity_target::EntityTargetEvent,
            food_level_change::FoodLevelChangeEvent,
            projectile_hit::ProjectileHitEvent,
            projectile_launch::ProjectileLaunchEvent,
        },
        inventory::{inventory_drag::InventoryDragEvent, inventory_open::InventoryOpenEvent},
        player::{
            async_player_pre_login::AsyncPlayerPreLoginEvent,
            exp_change::PlayerExpChangeEvent,
            fish::PlayerFishEvent,
            inventory_close::InventoryCloseEvent,
            inventory_interact::InventoryClickEvent,
            item_held::PlayerItemHeldEvent,
            player_bed::{PlayerBedEnterEvent, PlayerBedLeaveEvent},
            player_bucket::{PlayerBucketEmptyEvent, PlayerBucketFillEvent},
            player_changed_world::PlayerChangedWorldEvent,
            player_chat::PlayerChatEvent,
            player_command_preprocess::PlayerCommandPreprocessEvent,
            player_custom_payload::PlayerCustomPayloadEvent,
            player_drop_item::PlayerDropItemEvent,
            player_gamemode_change::PlayerGamemodeChangeEvent,
            player_interact_entity_event::PlayerInteractEntityEvent,
            player_interact_event::PlayerInteractEvent,
            player_join::PlayerJoinEvent,
            player_kick::PlayerKickEvent,
            player_leave::PlayerLeaveEvent,
            player_level_change::PlayerLevelChangeEvent,
            player_login::PlayerLoginEvent,
            player_move::PlayerMoveEvent,
            player_permission_check::PlayerPermissionCheckEvent,
            player_respawn::PlayerRespawnEvent,
            player_swap_hands::PlayerSwapHandItemsEvent,
            player_teleport::PlayerTeleportEvent,
            player_toggle_flight_event::PlayerToggleFlightEvent,
            player_toggle_sneak_event::PlayerToggleSneakEvent,
            player_toggle_sprint_event::PlayerToggleSprintEvent,
        },
        server::{server_command::ServerCommandEvent, server_tick_start::ServerTickStartEvent},
        world::{
            weather_change::WeatherChangeEvent, world_init::WorldInitEvent,
            world_load::WorldLoadEvent,
        },
    },
    server::Server,
};
use puffkin_util::{permission::PermissionLvl, text::TextComponent};
use soulshale_abi::events::event;
use soulshale_plugin_host::{ChatLine, EventWorlds, TextDecision};

use crate::{
    bridge::Bridge,
    convert,
    server::{Kept, login_address},
    world::AllWorlds,
};

type Listen = fn(&Arc<Bridge>);

/// Every kind the server passes on, with what registers its handler.
const KINDS: &[(u32, Listen)] = &[
    (event::PLAYER_PRE_LOGIN, listen::<AsyncPlayerPreLoginEvent>),
    (event::PLAYER_LOGIN, listen::<PlayerLoginEvent>),
    (event::PLAYER_JOIN, listen::<PlayerJoinEvent>),
    (event::PLAYER_LEAVE, listen::<PlayerLeaveEvent>),
    (event::PLAYER_CHAT, listen::<PlayerChatEvent>),
    (
        event::PLAYER_COMMAND,
        listen::<PlayerCommandPreprocessEvent>,
    ),
    (
        event::PLAYER_PLUGIN_MESSAGE,
        listen::<PlayerCustomPayloadEvent>,
    ),
    (event::SERVER_COMMAND, listen::<ServerCommandEvent>),
    (event::PLAYER_MOVE, listen::<PlayerMoveEvent>),
    (event::PLAYER_TELEPORT, listen::<PlayerTeleportEvent>),
    (
        event::PLAYER_CHANGE_WORLD,
        listen::<PlayerChangedWorldEvent>,
    ),
    (event::PLAYER_RESPAWN, listen::<PlayerRespawnEvent>),
    (
        event::PLAYER_GAME_MODE_CHANGE,
        listen::<PlayerGamemodeChangeEvent>,
    ),
    (event::PLAYER_INTERACT, listen::<PlayerInteractEvent>),
    (
        event::PLAYER_INTERACT_ENTITY,
        listen::<PlayerInteractEntityEvent>,
    ),
    (event::PLAYER_ITEM_HELD, listen::<PlayerItemHeldEvent>),
    (event::PLAYER_SWAP_HANDS, listen::<PlayerSwapHandItemsEvent>),
    (event::PLAYER_TOGGLE_SNEAK, listen::<PlayerToggleSneakEvent>),
    (
        event::PLAYER_TOGGLE_SPRINT,
        listen::<PlayerToggleSprintEvent>,
    ),
    (event::PLAYER_DROP_ITEM, listen::<PlayerDropItemEvent>),
    (
        event::PLAYER_FOOD_LEVEL_CHANGE,
        listen::<FoodLevelChangeEvent>,
    ),
    (event::PLAYER_DEATH, listen::<PlayerDeathEvent>),
    (event::BLOCK_BREAK, listen::<BlockBreakEvent>),
    (event::BLOCK_PLACE, listen::<BlockPlaceEvent>),
    (event::ENTITY_DAMAGE, listen::<EntityDamageEvent>),
    (event::ENTITY_PICKUP_ITEM, listen::<EntityPickupItemEvent>),
    (event::ENTITY_SPAWN, listen::<EntitySpawnEvent>),
    (event::ENTITY_EXPLODE, listen::<EntityExplodeEvent>),
    (event::ENTITY_DYING, listen::<EntityDeathEvent>),
    (event::ENTITY_TARGET, listen::<EntityTargetEvent>),
    (
        event::ENTITY_REGAIN_HEALTH,
        listen::<EntityRegainHealthEvent>,
    ),
    (event::ENTITY_COMBUST, listen::<EntityCombustEvent>),
    (event::PROJECTILE_LAUNCH, listen::<ProjectileLaunchEvent>),
    (event::PROJECTILE_HIT, listen::<ProjectileHitEvent>),
    (event::PLAYER_KICK, listen::<PlayerKickEvent>),
    (event::PLAYER_EXP_CHANGE, listen::<PlayerExpChangeEvent>),
    (event::PLAYER_LEVEL_CHANGE, listen::<PlayerLevelChangeEvent>),
    (
        event::PLAYER_TOGGLE_FLIGHT,
        listen::<PlayerToggleFlightEvent>,
    ),
    (event::PLAYER_FISH, listen::<PlayerFishEvent>),
    (event::PLAYER_BED_ENTER, listen::<PlayerBedEnterEvent>),
    (event::PLAYER_BED_LEAVE, listen::<PlayerBedLeaveEvent>),
    (event::PLAYER_BUCKET, |bridge| {
        listen::<PlayerBucketEmptyEvent>(bridge);
        listen::<PlayerBucketFillEvent>(bridge);
    }),
    (event::SIGN_CHANGE, listen::<SignChangeEvent>),
    (event::BLOCK_IGNITE, listen::<BlockIgniteEvent>),
    (event::BLOCK_BURN, listen::<BlockBurnEvent>),
    (event::BLOCK_FLUID_FLOW, listen::<BlockFromToEvent>),
    (event::LEAVES_DECAY, listen::<LeavesDecayEvent>),
    (event::BLOCK_GROW, listen::<BlockGrowEvent>),
    (event::BLOCK_FORM, listen::<BlockFormEvent>),
    (event::BLOCK_SPREAD, listen::<BlockSpreadEvent>),
    (event::BLOCK_PISTON, |bridge| {
        listen::<BlockPistonExtendEvent>(bridge);
        listen::<BlockPistonRetractEvent>(bridge);
    }),
    (event::WEATHER_CHANGE, listen::<WeatherChangeEvent>),
    (event::WORLD_INIT, listen::<WorldInitEvent>),
    (event::WORLD_LOAD, listen::<WorldLoadEvent>),
    (event::INVENTORY_OPEN, listen::<InventoryOpenEvent>),
    (event::INVENTORY_CLICK, listen::<InventoryClickEvent>),
    (event::INVENTORY_DRAG, listen::<InventoryDragEvent>),
    (event::INVENTORY_CLOSE, listen::<InventoryCloseEvent>),
];

pub fn listen<E: Payload + 'static>(bridge: &Arc<Bridge>)
where
    Bridge: EventRwHandler<E>,
{
    bridge
        .context()
        .register_event_blocking::<E, _>(bridge.clone(), EventPriority::Normal);
}

/// The kinds a plugin can listen to; the host tells one that asks for another.
pub fn fired() -> Vec<u32> {
    KINDS.iter().map(|(kind, _)| *kind).collect()
}

/// Which of [`KINDS`] have their handler.
pub struct Registered(Mutex<[bool; KINDS.len()]>);

impl Default for Registered {
    fn default() -> Self {
        Self(Mutex::new([false; KINDS.len()]))
    }
}

/// Registers the handlers of the kinds plugins listen to by now.
pub fn register(bridge: &Arc<Bridge>) {
    let mut registered = bridge
        .registered
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    for ((kind, listen), registered) in KINDS.iter().zip(registered.iter_mut()) {
        if !*registered && bridge.host.wants(*kind) {
            *registered = true;
            listen(bridge);
        }
    }
}

impl EventRwHandler<ServerTickStartEvent> for Bridge {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        _event: &'a mut ServerTickStartEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.with(Self::tick).await;
        })
    }
}

/// Permission plugins decide about the server's own permissions too.
impl EventRwHandler<PlayerPermissionCheckEvent> for Bridge {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        event: &'a mut PlayerPermissionCheckEvent,
    ) -> BoxFuture<'a, ()> {
        let player = &event.player;
        let operator = player.permission_lvl.load() > PermissionLvl::Zero;
        let id = player.gameprofile.id.as_u128();
        // Like for commands, any thread may ask.
        if let Some(granted) = self.host.permission_answer(id, &event.permission, operator) {
            event.result = granted;
        }
        Box::pin(std::future::ready(()))
    }
}

impl EventRwHandler<AsyncPlayerPreLoginEvent> for Bridge {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        event: &'a mut AsyncPlayerPreLoginEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if event.cancelled {
                return;
            }
            let (id, name) = (event.player_uuid.as_u128(), event.player_name.clone());
            let address = login_address(&event.ip_address);
            let outcome = self
                .with(move |bridge| {
                    bridge
                        .host
                        .player_pre_login(id, &name, (&address, "", ""), "[]")
                })
                .await
                .flatten();
            if let Some(outcome) = outcome.filter(|outcome| outcome.refused) {
                event.cancelled = true;
                if let Some(message) = outcome.message {
                    event.kick_message = convert::new_text(&message);
                }
            }
        })
    }
}

impl EventRwHandler<PlayerLoginEvent> for Bridge {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        event: &'a mut PlayerLoginEvent,
    ) -> BoxFuture<'a, ()> {
        use soulshale_abi::events::login_reason;
        Box::pin(async move {
            let player = event.player.clone();
            let address = login_address(&player.client.address());
            let refused = event.cancelled;
            let message = convert::json(&event.kick_message);
            let outcome = self
                .with(move |bridge| {
                    let reason = if refused {
                        login_reason::PLUGIN
                    } else {
                        login_reason::ALLOWED
                    };
                    let id = player.gameprofile.id.as_u128();
                    let name = &player.gameprofile.name;
                    bridge
                        .host
                        .player_login(id, name, (&address, "", ""), reason, &message)
                })
                .await
                .flatten();
            if let Some(outcome) = outcome {
                event.cancelled = outcome.refused;
                if let Some(message) = outcome.message {
                    event.kick_message = convert::new_text(&message);
                }
            }
        })
    }
}

/// Joining and leaving differ in their event and the host's function only.
macro_rules! presence {
    ($event:ty, $message:ident, $fire:ident $(, $keep:ident)?) => {
        impl EventRwHandler<$event> for Bridge {
            fn handle<'a>(
                &'a self,
                _server: &'a Arc<Server>,
                event: &'a mut $event,
            ) -> BoxFuture<'a, ()> {
                Box::pin(async move {
                    let player = event.player.clone();
                    let message = convert::json(&event.$message);
                    let text = self
                        .with(move |bridge| {
                            $(let _kept = $keep(bridge, player.clone());)?
                            let world = bridge.game.handle(&player.world()).index;
                            let worlds = &mut AllWorlds(&bridge.game);
                            bridge.host.$fire(
                                EventWorlds::All { worlds, world },
                                player.gameprofile.id.as_u128(),
                                &player.gameprofile.name,
                                &message,
                            )
                        })
                        .await
                        .flatten();
                    if let Some(text) = text {
                        event.$message = convert::new_text(&text);
                    }
                })
            }
        }
    };
}

/// Lets plugins use a player who is leaving until this is dropped, then forgets it.
struct Leaving<'a> {
    bridge: &'a Bridge,
    player: Arc<Player>,
    _kept: Kept<'a, Arc<Player>>,
}

impl Drop for Leaving<'_> {
    fn drop(&mut self) {
        let id = self.player.gameprofile.id;
        self.bridge.host.player_gone(id.as_u128());
        self.bridge.game.packets.forget(id);
    }
}

fn leaving(bridge: &Bridge, player: Arc<Player>) -> Leaving<'_> {
    Leaving {
        bridge,
        _kept: bridge.game.leaving(player.clone()),
        player,
    }
}

presence!(PlayerJoinEvent, join_message, player_join);
presence!(PlayerLeaveEvent, leave_message, player_leave, leaving);

impl EventRwHandler<PlayerChatEvent> for Bridge {
    fn handle<'a>(
        &'a self,
        server: &'a Arc<Server>,
        event: &'a mut PlayerChatEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if event.cancelled {
                return;
            }
            let player = event.player.clone();
            let message = event.message.clone();
            let everyone = event.recipients.is_empty();
            let mut recipients = if everyone {
                server.get_all_players()
            } else {
                event.recipients.clone()
            };
            let ids: Vec<u128> = recipients
                .iter()
                .map(|player| player.gameprofile.id.as_u128())
                .collect();
            let decision = self
                .with(move |bridge| {
                    let world = bridge.game.handle(&player.world()).index;
                    let worlds = &mut AllWorlds(&bridge.game);
                    bridge.host.player_chat(
                        EventWorlds::All { worlds, world },
                        player.gameprofile.id.as_u128(),
                        &player.gameprofile.name,
                        &message,
                        &ids,
                    )
                })
                .await;
            let Some(mut decision) = decision else {
                return;
            };
            if let Some(kept) = decision.recipients.take() {
                recipients.retain(|player| kept.contains(&player.gameprofile.id.as_u128()));
                event.recipients.clone_from(&recipients);
                // No recipients would mean everyone
                event.cancelled |= recipients.is_empty();
            }
            event.cancelled |= decision.cancelled;
            if event.cancelled {
                return;
            }
            if decision.line || decision.renderer.is_some() {
                // The plugin wrote the whole line, so the server's own format must not wrap it
                event.cancelled = true;
                self.send_lines(decision, &event.player, &event.message, recipients)
                    .await;
            } else if let Some(text) = &decision.text {
                event.message = convert::new_text(text).get_text();
            }
        })
    }
}

impl Bridge {
    /// Sends chat a plugin formatted: one line for all, or a line per viewer by its renderer.
    async fn send_lines(
        &self,
        decision: TextDecision,
        sender: &Player,
        message: &str,
        recipients: Vec<Arc<Player>>,
    ) {
        let text = decision.text.as_ref().map(convert::new_text);
        let Some(renderer) = decision.renderer else {
            if let Some(line) = text {
                tracing::info!("{}", line.clone().to_pretty_console());
                for player in recipients {
                    player.send_system_message(&line);
                }
            }
            return;
        };
        let message =
            convert::json(&text.unwrap_or_else(|| TextComponent::text(message.to_owned())));
        let (id, name) = (
            sender.gameprofile.id.as_u128(),
            sender.gameprofile.name.clone(),
        );
        let display_name = convert::json(&sender.get_display_name());
        self.with(move |bridge| {
            let render = |viewer: Option<u128>| {
                bridge.host.render_chat(
                    &renderer,
                    &ChatLine {
                        viewer,
                        player: id,
                        name: &name,
                        display_name: &display_name,
                        message: &message,
                    },
                )
            };
            for player in recipients {
                if let Some(line) = render(Some(player.gameprofile.id.as_u128())) {
                    player.send_system_message(&convert::new_text(&line));
                }
            }
            if let Some(line) = render(None) {
                tracing::info!("{}", convert::new_text(&line).to_pretty_console());
            }
        })
        .await;
    }
}

impl EventRwHandler<PlayerCustomPayloadEvent> for Bridge {
    fn handle<'a>(
        &'a self,
        _: &'a Arc<Server>,
        event: &'a mut PlayerCustomPayloadEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if !self.host.wants_channel(&event.channel) {
                return;
            }
            let event = event.clone();
            self.with(move |bridge| {
                let world = bridge.game.handle(&event.player.world()).index;
                let worlds = &mut AllWorlds(&bridge.game);
                bridge.host.plugin_message(
                    EventWorlds::All { worlds, world },
                    event.player.gameprofile.id.as_u128(),
                    &event.channel,
                    &event.data,
                );
            })
            .await;
        })
    }
}

impl EventRwHandler<PlayerCommandPreprocessEvent> for Bridge {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        event: &'a mut PlayerCommandPreprocessEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if event.cancelled {
                return;
            }
            let player = event.player.clone();
            let command = event.command.clone();
            let decision = self
                .with(move |bridge| {
                    let world = bridge.game.handle(&player.world()).index;
                    let worlds = &mut AllWorlds(&bridge.game);
                    bridge.host.player_command(
                        EventWorlds::All { worlds, world },
                        player.gameprofile.id.as_u128(),
                        &player.gameprofile.name,
                        &command,
                    )
                })
                .await;
            let Some(decision) = decision else { return };
            event.cancelled = decision.cancelled;
            if let Some(text) = &decision.text {
                event.command = convert::new_text(text).get_text();
            }
        })
    }
}
