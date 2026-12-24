//! What happens in the game, as the plugins hear about it.

use std::{
    fmt::Write,
    sync::{Arc, PoisonError},
};

use pumpkin_core::{
    entity::{Entity, EntityBase, living::LivingEntity, player::Player},
    plugin::{
        BoxFuture, EventRwHandler, Payload,
        block::{
            block_break::BlockBreakEvent, block_place::BlockPlaceEvent,
            sign_change::SignChangeEvent,
        },
        entity::{
            entity_damage::EntityDamageEvent, entity_death::PlayerDeathEvent,
            entity_explode::EntityExplodeEvent, entity_pickup_item::EntityPickupItemEvent,
            entity_spawn::EntitySpawnEvent, food_level_change::FoodLevelChangeEvent,
        },
        player::{
            exp_change::PlayerExpChangeEvent,
            fish::{PlayerFishEvent, PlayerFishState},
            item_held::PlayerItemHeldEvent,
            player_changed_world::PlayerChangedWorldEvent,
            player_drop_item::PlayerDropItemEvent,
            player_gamemode_change::PlayerGamemodeChangeEvent,
            player_interact_entity_event::PlayerInteractEntityEvent,
            player_interact_event::{InteractAction, PlayerInteractEvent},
            player_kick::PlayerKickEvent,
            player_level_change::PlayerLevelChangeEvent,
            player_move::PlayerMoveEvent,
            player_respawn::PlayerRespawnEvent,
            player_swap_hands::PlayerSwapHandItemsEvent,
            player_teleport::{PlayerTeleportEvent, TeleportCause},
            player_toggle_flight_event::PlayerToggleFlightEvent,
            player_toggle_sneak_event::PlayerToggleSneakEvent,
            player_toggle_sprint_event::PlayerToggleSprintEvent,
        },
        server::server_command::ServerCommandEvent,
    },
    server::Server,
    world::World,
};
use pumpkin_data::{
    data_component_impl::EquipmentSlot, effect::StatusEffect, item_stack::ItemStack,
};
use pumpkin_inventory::Clearable;
use pumpkin_protocol::java::server::play::ActionType;
use pumpkin_util::{
    Hand,
    math::{position::BlockPos, vector3::Vector3},
};
use soulshale_abi::events::{event, fish_state, interact, level_fate, teleport_cause};
use soulshale_plugin_host::{
    DamageReductions, GameEvent, InteractTarget, Location, NewText, PlaceFacts, PlayerDeath, Victim,
};

use crate::{blocks, bridge::Bridge, convert, inventories, items, registry, world::AllWorlds};

/// An event that `forward` passes on. It runs on the plugin thread and changes the event as the
/// plugins did.
pub trait Forward: Payload + Clone {
    fn forward(&mut self, bridge: &Bridge);
}

impl<E: Forward + 'static> EventRwHandler<E> for Bridge {
    fn handle<'a>(&'a self, _: &'a Arc<Server>, event: &'a mut E) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let mut copy = event.clone();
            let changed = self
                .with(move |bridge| {
                    copy.forward(bridge);
                    copy
                })
                .await;
            if let Some(changed) = changed {
                *event = changed;
            }
        })
    }
}

impl Bridge {
    /// Fires an event that happens in `world`. Plugins reach the others through the handover.
    pub fn fire(&self, world: &Arc<World>, event: &mut GameEvent<'_>) {
        event.world = self.game.handle(world).index;
        self.host
            .game_event(Some(&mut self.game.view_of(world)), event);
    }

    pub fn location(&self, world: &World, pos: Vector3<f64>, (yaw, pitch): (f32, f32)) -> Location {
        Location {
            world: self.game.handle(world).index,
            pos: [pos.x, pos.y, pos.z],
            yaw,
            pitch,
        }
    }
}

const fn id(player: &Player) -> u128 {
    player.gameprofile.id.as_u128()
}

pub const fn hand(hand: Hand) -> u32 {
    match hand {
        Hand::Right => 0,
        Hand::Left => 1,
    }
}

pub const fn pos(pos: BlockPos) -> [i32; 3] {
    [pos.0.x, pos.0.y, pos.0.z]
}

pub fn state_at(world: &World, pos: &BlockPos) -> String {
    blocks::state_text(world.get_block_state(pos))
}

pub fn entity_by_id(world: &World, id: i32) -> Option<Arc<dyn EntityBase>> {
    let player = world.get_player_by_id(id);
    player
        .map(|player| player as Arc<dyn EntityBase>)
        .or_else(|| world.get_entity_by_id(id))
}

impl Forward for PlayerMoveEvent {
    fn forward(&mut self, bridge: &Bridge) {
        let world = self.player.world();
        let turned = self.player.rotation();
        let to = bridge.location(&world, self.to, turned);
        let mut fired = GameEvent {
            kind: event::PLAYER_MOVE,
            cancelled: self.cancelled,
            entity: id(&self.player),
            from: bridge.location(&world, self.from, turned),
            to,
            ..GameEvent::default()
        };
        bridge.fire(&world, &mut fired);
        self.cancelled = fired.cancelled;
        if self.cancelled || fired.to == to {
            return;
        }
        // The client is already at the old target, so it has to be told
        if fired.to.world == to.world {
            let [x, y, z] = fired.to.pos;
            self.to = Vector3::new(x, y, z);
        } else {
            self.cancelled = true;
        }
        if let Err(e) = bridge.game.send_to(&self.player, &fired.to) {
            tracing::warn!(
                "A plugin moved {} to nowhere: {}",
                self.player.gameprofile.name,
                e.message()
            );
        }
    }
}

const fn cause(cause: TeleportCause) -> u32 {
    match cause {
        TeleportCause::EnderPearl => teleport_cause::ENDER_PEARL,
        TeleportCause::Command => teleport_cause::COMMAND,
        TeleportCause::Plugin => teleport_cause::PLUGIN,
        TeleportCause::NetherPortal => teleport_cause::NETHER_PORTAL,
        TeleportCause::EndPortal => teleport_cause::END_PORTAL,
        TeleportCause::EndGateway => teleport_cause::END_GATEWAY,
        TeleportCause::Spectate => teleport_cause::SPECTATE,
        TeleportCause::ConsumableEffect => teleport_cause::CONSUMABLE,
        TeleportCause::Dismount => teleport_cause::DISMOUNT,
        TeleportCause::ExitBed | TeleportCause::Unknown => teleport_cause::UNKNOWN,
    }
}

impl Forward for PlayerTeleportEvent {
    fn forward(&mut self, bridge: &Bridge) {
        let world = self.player.world();
        let turned = self.player.rotation();
        let turns = (self.yaw.unwrap_or(turned.0), self.pitch.unwrap_or(turned.1));
        let to = bridge.location(&self.to_world, self.to, turns);
        let mut fired = GameEvent {
            kind: event::PLAYER_TELEPORT,
            cancelled: self.cancelled,
            entity: id(&self.player),
            cause: cause(self.cause),
            from: bridge.location(&world, self.from, turned),
            to,
            ..GameEvent::default()
        };
        bridge.fire(&world, &mut fired);
        self.cancelled = fired.cancelled;
        if self.cancelled || fired.to == to {
            return;
        }
        if fired.to.world != to.world {
            // This teleport can't change its world any more, so another one takes its place
            self.cancelled = true;
            if let Err(e) = bridge.game.send_to(&self.player, &fired.to) {
                tracing::warn!(
                    "A plugin sent {} to nowhere: {}",
                    self.player.gameprofile.name,
                    e.message()
                );
            }
            return;
        }
        let [x, y, z] = fired.to.pos;
        self.to = Vector3::new(x, y, z);
        if (fired.to.yaw, fired.to.pitch) != turns {
            self.yaw = Some(fired.to.yaw);
            self.pitch = Some(fired.to.pitch);
        }
    }
}

impl Forward for PlayerChangedWorldEvent {
    fn forward(&mut self, bridge: &Bridge) {
        let at = self.player.position();
        bridge.host.player_world(
            false,
            &mut bridge.game.view_of(&self.to_world),
            id(&self.player),
            bridge.game.handle(&self.from_world).index,
            [at.x, at.y, at.z],
            self.player.rotation().into(),
        );
    }
}

impl Forward for PlayerRespawnEvent {
    fn forward(&mut self, bridge: &Bridge) {
        bridge.host.player_world(
            true,
            &mut bridge.game.view_of(&self.respawned_world),
            id(&self.player),
            bridge.game.handle(&self.previous_world).index,
            [self.position.x, self.position.y, self.position.z],
            [self.yaw, self.pitch],
        );
    }
}

impl Forward for PlayerGamemodeChangeEvent {
    fn forward(&mut self, bridge: &Bridge) {
        self.cancelled |= !bridge.host.global_mode_change(
            &mut AllWorlds(&bridge.game),
            id(&self.player),
            convert::abi_game_mode(self.previous_gamemode),
            convert::abi_game_mode(self.new_gamemode),
        );
    }
}

impl Forward for PlayerInteractEvent {
    fn forward(&mut self, bridge: &Bridge) {
        if self.cancelled {
            return;
        }
        let world = self.player.world();
        let stack = self.player.inventory().get_stack_in_hand(self.hand);
        let state = self.clicked_pos.map(|pos| state_at(&world, &pos));
        let target = self
            .clicked_pos
            .zip(state.as_deref())
            .map(|(at, state)| InteractTarget {
                pos: pos(at),
                face: self.clicked_face.map_or(1, |face| face as u32),
                state,
                cursor: None,
            });
        let item = if stack.is_empty() {
            String::new()
        } else {
            format!("minecraft:{}", stack.item.registry_key)
        };
        let action = match self.action {
            InteractAction::LeftClickBlock => interact::LEFT_CLICK_BLOCK,
            InteractAction::LeftClickAir => interact::LEFT_CLICK_AIR,
            InteractAction::RightClickAir => interact::USE_ITEM,
            InteractAction::RightClickBlock => interact::USE_ON_BLOCK,
        };
        self.cancelled = !bridge.host.player_interact(
            Some(&mut bridge.game.view_of(&world)),
            bridge.game.handle(&world).index,
            id(&self.player),
            action,
            hand(self.hand),
            &item,
            &items::text(&stack),
            target,
        );
    }
}

impl Forward for PlayerInteractEntityEvent {
    fn forward(&mut self, bridge: &Bridge) {
        let kind = match self.action {
            // Bukkit tells of attacks as damage
            ActionType::Attack => return,
            ActionType::Interact | ActionType::InteractAt => event::PLAYER_INTERACT_ENTITY,
        };
        let stack = self.player.inventory().get_stack_in_hand(self.hand);
        let at = self.target_position.unwrap_or_default();
        let item = items::text(&stack);
        let mut fired = GameEvent {
            kind,
            cancelled: self.cancelled,
            entity: id(&self.player),
            other: self.target.get_entity().entity_uuid.as_u128(),
            cause: hand(self.hand),
            item: &item,
            to: bridge.location(&self.player.world(), at, (0.0, 0.0)),
            ..GameEvent::default()
        };
        bridge.fire(&self.player.world(), &mut fired);
        self.cancelled = fired.cancelled;
    }
}

impl Forward for PlayerItemHeldEvent {
    fn forward(&mut self, bridge: &Bridge) {
        let mut fired = GameEvent {
            kind: event::PLAYER_ITEM_HELD,
            cancelled: self.cancelled,
            entity: id(&self.player),
            value: self.new_slot.into(),
            extra: self.previous_slot.into(),
            ..GameEvent::default()
        };
        bridge.fire(&self.player.world(), &mut fired);
        self.cancelled = fired.cancelled;
    }
}

impl Forward for PlayerSwapHandItemsEvent {
    fn forward(&mut self, bridge: &Bridge) {
        // The record names the stacks as they are after the swap
        let main = items::text(&self.player.inventory().get_stack_in_hand(Hand::Left));
        let off = items::text(&self.player.inventory().get_stack_in_hand(Hand::Right));
        let mut fired = GameEvent {
            kind: event::PLAYER_SWAP_HANDS,
            cancelled: self.cancelled,
            entity: id(&self.player),
            item: &main,
            other_item: &off,
            ..GameEvent::default()
        };
        bridge.fire(&self.player.world(), &mut fired);
        self.cancelled = fired.cancelled;
    }
}

macro_rules! toggle {
    ($event:ty, $kind:expr, $on:ident) => {
        impl Forward for $event {
            fn forward(&mut self, bridge: &Bridge) {
                let mut fired = GameEvent {
                    kind: $kind,
                    cancelled: self.cancelled,
                    entity: id(&self.player),
                    flags: u32::from(self.$on),
                    ..GameEvent::default()
                };
                bridge.fire(&self.player.world(), &mut fired);
                self.cancelled = fired.cancelled;
            }
        }
    };
}

toggle!(
    PlayerToggleSneakEvent,
    event::PLAYER_TOGGLE_SNEAK,
    is_sneaking
);
toggle!(
    PlayerToggleSprintEvent,
    event::PLAYER_TOGGLE_SPRINT,
    is_sprinting
);
toggle!(
    PlayerToggleFlightEvent,
    event::PLAYER_TOGGLE_FLIGHT,
    is_flying
);

impl Forward for PlayerKickEvent {
    fn forward(&mut self, bridge: &Bridge) {
        let mut fired = GameEvent {
            kind: event::PLAYER_KICK,
            cancelled: self.cancelled,
            entity: id(&self.player),
            text: &self.reason,
            ..GameEvent::default()
        };
        bridge.fire(&self.player.world(), &mut fired);
        self.cancelled = fired.cancelled;
    }
}

impl Forward for PlayerExpChangeEvent {
    fn forward(&mut self, bridge: &Bridge) {
        let mut fired = GameEvent {
            kind: event::PLAYER_EXP_CHANGE,
            entity: id(&self.player),
            value: self.amount.into(),
            ..GameEvent::default()
        };
        bridge.fire(&self.player.world(), &mut fired);
        self.amount = i32::try_from(fired.value).unwrap_or(self.amount);
    }
}

impl Forward for PlayerLevelChangeEvent {
    fn forward(&mut self, bridge: &Bridge) {
        let mut fired = GameEvent {
            kind: event::PLAYER_LEVEL_CHANGE,
            entity: id(&self.player),
            value: self.old_level.into(),
            extra: self.new_level.into(),
            ..GameEvent::default()
        };
        bridge.fire(&self.player.world(), &mut fired);
    }
}

impl Forward for PlayerFishEvent {
    fn forward(&mut self, bridge: &Bridge) {
        let state = match self.state {
            PlayerFishState::Fishing => fish_state::FISHING,
            PlayerFishState::CaughtFish => fish_state::CAUGHT_FISH,
            PlayerFishState::CaughtEntity => fish_state::CAUGHT_ENTITY,
            PlayerFishState::InGround => fish_state::IN_GROUND,
            PlayerFishState::ReelIn => fish_state::REEL_IN,
            _ => return,
        };
        let mut fired = GameEvent {
            kind: event::PLAYER_FISH,
            cancelled: self.cancelled,
            entity: id(&self.player),
            other: self.hook_uuid.as_u128(),
            source: self.caught_uuid.map_or(0, |caught| caught.as_u128()),
            cause: state,
            flags: hand(self.hand),
            value: self.exp_to_drop.into(),
            ..GameEvent::default()
        };
        bridge.fire(&self.player.world(), &mut fired);
        self.cancelled = fired.cancelled;
        self.exp_to_drop = i32::try_from(fired.value).unwrap_or(self.exp_to_drop);
    }
}

impl Forward for SignChangeEvent {
    fn forward(&mut self, bridge: &Bridge) {
        let lines = serde_json::to_string(&self.lines).unwrap_or_default();
        let mut fired = GameEvent {
            kind: event::SIGN_CHANGE,
            cancelled: self.cancelled,
            player: id(&self.player),
            pos: pos(self.block_pos),
            text: &lines,
            flags: self.is_front_text.into(),
            ..GameEvent::default()
        };
        bridge.fire(&self.world, &mut fired);
        self.cancelled = fired.cancelled;
        if let Some(NewText::Plain(lines) | NewText::Json(lines)) = &fired.text_out
            && let Ok(lines) = serde_json::from_str::<Vec<serde_json::Value>>(lines)
        {
            self.lines = lines.iter().map(convert::legacy).collect();
        }
    }
}

impl Forward for PlayerDropItemEvent {
    fn forward(&mut self, bridge: &Bridge) {
        let stack = {
            let stack = self.item.get_item_stack().lock();
            items::text(&stack.unwrap_or_else(PoisonError::into_inner))
        };
        let _arriving = bridge.game.arriving(self.item.clone());
        let mut fired = GameEvent {
            kind: event::PLAYER_DROP_ITEM,
            cancelled: self.cancelled,
            entity: id(&self.player),
            other: self.item.get_entity().entity_uuid.as_u128(),
            item: &stack,
            ..GameEvent::default()
        };
        bridge.fire(&self.player.world(), &mut fired);
        self.cancelled = fired.cancelled;
    }
}

impl Forward for BlockBreakEvent {
    fn forward(&mut self, bridge: &Bridge) {
        // Bukkit knows this event for players only
        let Some(player) = &self.player else { return };
        let state = state_at(&self.world, &self.block_position);
        let mut fired = GameEvent {
            kind: event::BLOCK_BREAK,
            cancelled: self.cancelled,
            player: id(player),
            pos: pos(self.block_position),
            state: &state,
            value: self.exp.into(),
            flags: u32::from(self.drop),
            ..GameEvent::default()
        };
        bridge.fire(&self.world, &mut fired);
        self.cancelled = fired.cancelled;
        self.exp = u32::try_from(fired.value).unwrap_or(0);
        self.drop = fired.flags != 0;
    }
}

impl Forward for BlockPlaceEvent {
    fn forward(&mut self, bridge: &Bridge) {
        if self.cancelled {
            return;
        }
        let world = self.player.world();
        let inventory = self.player.inventory();
        let places = |hand| {
            let stack: ItemStack = inventory.get_stack_in_hand(hand);
            (stack.item.id == self.block_placed.item_id).then_some((hand, stack))
        };
        let (used, stack) = places(Hand::Right)
            .or_else(|| places(Hand::Left))
            .unwrap_or_else(|| (Hand::Right, inventory.get_stack_in_hand(Hand::Right)));
        let at = pos(self.block_position);
        self.cancelled = !bridge.host.block_change(
            Some(&mut bridge.game.view_of(&world)),
            Some(&PlaceFacts {
                against: at,
                hand: hand(used),
                item: &items::text(&stack),
            }),
            bridge.game.handle(&world).index,
            id(&self.player),
            at,
            &blocks::state_text(self.block_placed.default_state),
        );
    }
}

/// What will reduce the damage. Blazekin works that out later, so only what is known by then is
/// told.
fn reductions(living: Option<&LivingEntity>) -> DamageReductions {
    let helmet = living.is_some_and(|living| {
        !living
            .entity_equipment
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&EquipmentSlot::HEAD)
            .is_empty()
    });
    DamageReductions {
        protection: 0.0,
        armor: 0.0,
        toughness: 0.0,
        resistance: living
            .and_then(|living| living.get_effect(&StatusEffect::RESISTANCE))
            .map_or(-1, |effect| effect.amplifier.into()),
        absorption: living.map_or(0.0, LivingEntity::get_absorption),
        helmet,
        last_hurt: 0.0,
    }
}

impl Forward for EntityDamageEvent {
    fn forward(&mut self, bridge: &Bridge) {
        if self.cancelled {
            return;
        }
        let Some(victim) = entity_by_id(&self.world, self.entity_id) else {
            return;
        };
        let entity: &Entity = victim.get_entity();
        let damage = bridge.host.entity_damage(
            Some(&mut bridge.game.view_of(&self.world)),
            bridge.game.handle(&self.world).index,
            entity.entity_uuid.as_u128(),
            &convert::qualified(entity.entity_type.resource_name),
            &convert::qualified(registry::damage_name(self.damage_type)),
            self.damage,
            &reductions(victim.get_living_entity()),
            self.cause.or(self.source).map(|id| id.as_u128()),
            self.source.map(|id| id.as_u128()),
        );
        match damage {
            Some(damage) => self.damage = damage,
            None => self.cancelled = true,
        }
    }
}

impl Forward for EntityPickupItemEvent {
    fn forward(&mut self, bridge: &Bridge) {
        let server = &bridge.game.server;
        let Some((world, item)) = server.worlds.load().iter().find_map(|world| {
            let item = world.get_entity_by_uuid(self.item)?;
            Some((world.clone(), item))
        }) else {
            return;
        };
        let Some(collector) = entity_by_id(&world, self.entity_id) else {
            return;
        };
        let stack = item.get_item_entity().map_or_else(String::new, |item| {
            let stack = item.get_item_stack().lock();
            items::text(&stack.unwrap_or_else(PoisonError::into_inner))
        });
        let collector = collector.get_entity();
        let kind = convert::qualified(collector.entity_type.resource_name);
        let mut fired = GameEvent {
            kind: event::ENTITY_PICKUP_ITEM,
            cancelled: self.cancelled,
            entity: collector.entity_uuid.as_u128(),
            entity_type: &kind,
            other: self.item.as_u128(),
            item: &stack,
            value: self.count.into(),
            extra: self.count.into(),
            ..GameEvent::default()
        };
        bridge.fire(&world, &mut fired);
        self.cancelled = fired.cancelled;
    }
}

impl Forward for EntitySpawnEvent {
    fn forward(&mut self, bridge: &Bridge) {
        let entity = self.entity.get_entity();
        let kind = convert::qualified(entity.entity_type.resource_name);
        let _arriving = bridge.game.arriving(self.entity.clone());
        let mut fired = GameEvent {
            kind: event::ENTITY_SPAWN,
            cancelled: self.cancelled,
            entity: entity.entity_uuid.as_u128(),
            entity_type: &kind,
            to: bridge.location(
                &self.world,
                self.position,
                (entity.yaw.load(), entity.pitch.load()),
            ),
            ..GameEvent::default()
        };
        bridge.fire(&self.world, &mut fired);
        self.cancelled = fired.cancelled;
    }
}

impl Forward for EntityExplodeEvent {
    fn forward(&mut self, bridge: &Bridge) {
        let source = entity_by_id(&self.world, self.entity_id)
            .map_or(0, |source| source.get_entity().entity_uuid.as_u128());
        let blocks = positions_text(&self.affected_blocks);
        let mut fired = GameEvent {
            kind: event::ENTITY_EXPLODE,
            cancelled: self.cancelled,
            entity: source,
            to: bridge.location(&self.world, self.position, (0.0, 0.0)),
            text: &blocks,
            // The event carries one over the power
            amount: f64::from(self.yield_rate).recip(),
            flags: soulshale_abi::worlds::explode_flag::BREAK_BLOCKS,
            ..GameEvent::default()
        };
        bridge.fire(&self.world, &mut fired);
        self.cancelled = fired.cancelled;
        if let Some(NewText::Plain(kept)) = &fired.text_out {
            self.affected_blocks = positions(kept);
        }
    }
}

/// `x,y,z;x,y,z`, as the host passes lists of blocks.
pub fn positions_text(blocks: &[BlockPos]) -> String {
    let mut text = String::new();
    for BlockPos(pos) in blocks {
        if !text.is_empty() {
            text.push(';');
        }
        let _ = write!(text, "{},{},{}", pos.x, pos.y, pos.z);
    }
    text
}

fn positions(text: &str) -> Vec<BlockPos> {
    text.split(';')
        .filter_map(|pos| {
            let mut axes = pos.split(',').map(str::parse);
            let mut next = || axes.next()?.ok();
            Some(BlockPos::new(next()?, next()?, next()?))
        })
        .collect()
}

impl Forward for FoodLevelChangeEvent {
    fn forward(&mut self, bridge: &Bridge) {
        let player = bridge
            .game
            .server
            .get_all_players()
            .into_iter()
            .find(|player| player.entity_id() == self.entity_id);
        let Some(player) = player else { return };
        let mut fired = GameEvent {
            kind: event::PLAYER_FOOD_LEVEL_CHANGE,
            cancelled: self.cancelled,
            entity: id(&player),
            value: self.food_level.into(),
            ..GameEvent::default()
        };
        bridge.fire(&player.world(), &mut fired);
        self.cancelled = fired.cancelled;
        self.food_level = u8::try_from(fired.value.clamp(0, 20)).unwrap_or_default();
    }
}

impl Forward for PlayerDeathEvent {
    fn forward(&mut self, bridge: &Bridge) {
        if self.cancelled {
            return;
        }
        let world = self.player.world();
        let drops = if self.keep_inventory {
            String::from("[]")
        } else {
            items::list_text(&inventories::drops(&self.player))
        };
        let message = convert::json(&self.death_message);
        let shown = if world.level_info.load().game_rules.show_death_messages {
            message.as_str()
        } else {
            ""
        };
        let living = &self.player.living_entity;
        let (damage, killer) = living
            .get_last_damage_source()
            .map_or(("generic", None), |(damage, killer)| {
                (registry::damage_name(damage), entity_by_id(&world, killer))
            });
        let killer = killer.map(|killer| killer.get_entity().entity_uuid.as_u128());
        let mut death = PlayerDeath {
            keep_inventory: self.keep_inventory,
            level_fate: level_fate::WITH_INVENTORY,
            drops: Some(drops),
            experience: self.dropped_exp,
            ..PlayerDeath::default()
        };
        bridge.host.player_death(
            Some(&mut bridge.game.view_of(&world)),
            Victim {
                world: bridge.game.handle(&world).index,
                entity: id(&self.player),
                kind: "minecraft:player",
                damage_type: &convert::qualified(damage),
                killer,
            },
            (shown, &message),
            &mut death,
        );
        self.cancelled = death.cancelled;
        self.keep_inventory = death.keep_inventory;
        if let Some(message) = &death.message {
            self.death_message = convert::new_text(message);
        }
        if self.cancelled {
            #[expect(clippy::cast_possible_truncation, reason = "a health")]
            self.player.set_health(death.revive_health.max(1.0) as f32);
        } else if let Some(drops) = death.drops {
            // The plugins' list takes the inventory's place
            if !self.keep_inventory {
                self.player.inventory().clear();
            }
            let at = self.player.position().to_block_pos();
            for stack in items::list(&drops) {
                world.drop_stack(&at, stack);
            }
        }
    }
}

impl Forward for ServerCommandEvent {
    fn forward(&mut self, bridge: &Bridge) {
        let mut fired = GameEvent {
            kind: event::SERVER_COMMAND,
            cancelled: self.cancelled,
            text: &self.command,
            ..GameEvent::default()
        };
        bridge
            .host
            .menu_event(&mut AllWorlds(&bridge.game), &mut fired);
        self.cancelled = fired.cancelled;
        if let Some(text) = &fired.text_out {
            self.command = convert::new_text(text).get_text();
        }
    }
}
