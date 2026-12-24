//! What happens to blocks, mobs and worlds, as the plugins hear about it.

use std::sync::{Arc, PoisonError};

use pumpkin_core::{
    entity::{EntityBase, player::Player},
    plugin::{
        block::{
            block_burn::BlockBurnEvent,
            block_form::BlockFormEvent,
            block_from_to::BlockFromToEvent,
            block_grow::BlockGrowEvent,
            block_ignite::BlockIgniteEvent,
            block_piston::{BlockPistonExtendEvent, BlockPistonRetractEvent},
            block_spread::BlockSpreadEvent,
            leaves_decay::LeavesDecayEvent,
        },
        entity::{
            entity_combust::EntityCombustEvent,
            entity_death::EntityDeathEvent,
            entity_regain_health::EntityRegainHealthEvent,
            entity_target::{EntityTargetEvent, TargetReason},
            projectile_hit::ProjectileHitEvent,
            projectile_launch::ProjectileLaunchEvent,
        },
        player::{
            player_bed::{PlayerBedEnterEvent, PlayerBedLeaveEvent},
            player_bucket::{PlayerBucketEmptyEvent, PlayerBucketFillEvent},
        },
        world::{
            weather_change::WeatherChangeEvent, world_init::WorldInitEvent,
            world_load::WorldLoadEvent,
        },
    },
    world::World,
};
use pumpkin_data::BlockStateId;
use pumpkin_util::{Hand, math::position::BlockPos};
use soulshale_abi::{
    events::{bucket_action, event, ignite_cause, target_reason, weather_thunder},
    worlds::weather,
};
use soulshale_plugin_host::{EntityDying, GameEvent, Victim};

use crate::{
    blocks,
    bridge::Bridge,
    convert,
    game_events::{Forward, hand, pos, positions_text, state_at},
    items, registry,
};

const AIR: &str = "minecraft:air";
const BUCKET: &str = "minecraft:bucket";

/// An entity by its number, and its world. Some events only have the number.
fn find(bridge: &Bridge, id: i32) -> Option<(Arc<World>, Arc<dyn EntityBase>)> {
    let worlds = bridge.game.server.worlds.load();
    worlds.iter().find_map(|world| {
        crate::game_events::entity_by_id(world, id).map(|entity| (world.clone(), entity))
    })
}

fn uuid_of(bridge: &Bridge, id: Option<i32>) -> u128 {
    id.and_then(|id| find(bridge, id))
        .map_or(0, |(_, entity)| entity.get_entity().entity_uuid.as_u128())
}

fn kind_of(entity: &dyn EntityBase) -> String {
    convert::qualified(entity.get_entity().entity_type.resource_name).into_owned()
}

/// A block turning into another one. Returns whether a plugin cancelled it.
fn block_changes(
    bridge: &Bridge,
    kind: u32,
    world: &Arc<World>,
    at: &BlockPos,
    new_state: &str,
    cancelled: bool,
) -> bool {
    let old = state_at(world, at);
    let mut fired = GameEvent {
        kind,
        cancelled,
        pos: pos(*at),
        key: &old,
        state: new_state,
        ..GameEvent::default()
    };
    bridge.fire(world, &mut fired);
    fired.cancelled
}

fn state_text(state: BlockStateId) -> String {
    blocks::state_text(state.to_state())
}

impl Forward for BlockBurnEvent {
    fn forward(&mut self, bridge: &Bridge) {
        let (world, at) = (&self.world, &self.block_pos);
        self.cancelled = block_changes(bridge, event::BLOCK_BURN, world, at, AIR, self.cancelled);
    }
}

impl Forward for LeavesDecayEvent {
    fn forward(&mut self, bridge: &Bridge) {
        let (world, at) = (&self.world, &self.block_pos);
        self.cancelled = block_changes(bridge, event::LEAVES_DECAY, world, at, AIR, self.cancelled);
    }
}

impl Forward for BlockGrowEvent {
    fn forward(&mut self, bridge: &Bridge) {
        let (world, at, new) = (&self.world, &self.block_pos, state_text(self.new_state_id));
        self.cancelled = block_changes(bridge, event::BLOCK_GROW, world, at, &new, self.cancelled);
    }
}

impl Forward for BlockFormEvent {
    fn forward(&mut self, bridge: &Bridge) {
        let new = blocks::state_text(self.block.default_state);
        let (world, at) = (&self.world, &self.block_pos);
        self.cancelled = block_changes(bridge, event::BLOCK_FORM, world, at, &new, self.cancelled);
    }
}

impl Forward for BlockSpreadEvent {
    fn forward(&mut self, bridge: &Bridge) {
        let (world, at, new) = (&self.world, &self.target_pos, state_text(self.new_state_id));
        self.cancelled =
            block_changes(bridge, event::BLOCK_SPREAD, world, at, &new, self.cancelled);
    }
}

impl Forward for BlockFromToEvent {
    fn forward(&mut self, bridge: &Bridge) {
        let old = state_at(&self.world, &self.to_pos);
        let new = blocks::state_text(self.block.default_state);
        let mut fired = GameEvent {
            kind: event::BLOCK_FLUID_FLOW,
            cancelled: self.cancelled,
            pos: pos(self.to_pos),
            from: bridge.location(&self.world, self.from_pos.to_f64(), (0.0, 0.0)),
            key: &old,
            state: &new,
            ..GameEvent::default()
        };
        bridge.fire(&self.world, &mut fired);
        self.cancelled = fired.cancelled;
    }
}

impl Forward for BlockIgniteEvent {
    fn forward(&mut self, bridge: &Bridge) {
        // Blazekin only fires it for players
        let Some(player) = &self.player else { return };
        let mut fired = GameEvent {
            kind: event::BLOCK_IGNITE,
            cancelled: self.cancelled,
            player: player.gameprofile.id.as_u128(),
            entity: player.gameprofile.id.as_u128(),
            pos: pos(self.block_pos),
            cause: ignite_cause::FLINT_AND_STEEL,
            ..GameEvent::default()
        };
        bridge.fire(&player.world(), &mut fired);
        self.cancelled = fired.cancelled;
    }
}

/// The number of a direction the piston events name.
fn face(direction: &str) -> i64 {
    match direction {
        "Down" => 0,
        "North" => 2,
        "South" => 3,
        "West" => 4,
        "East" => 5,
        _ => 1,
    }
}

macro_rules! piston {
    ($event:ty, $extending:expr) => {
        impl Forward for $event {
            fn forward(&mut self, bridge: &Bridge) {
                let state = state_at(&self.world, &self.block_pos);
                let mut fired = GameEvent {
                    kind: event::BLOCK_PISTON,
                    cancelled: self.cancelled,
                    pos: pos(self.block_pos),
                    state: &state,
                    text: &positions_text(&self.blocks),
                    extra: i64::from(convert::count(self.blocks.len())),
                    value: face(&self.direction),
                    cause: $extending,
                    ..GameEvent::default()
                };
                bridge.fire(&self.world, &mut fired);
                self.cancelled = fired.cancelled;
            }
        }
    };
}

piston!(BlockPistonExtendEvent, 1);
piston!(BlockPistonRetractEvent, 0);

const fn reason(reason: TargetReason) -> u32 {
    match reason {
        TargetReason::ClosestPlayer => target_reason::CLOSEST_PLAYER,
        TargetReason::ClosestEntity | TargetReason::RandomTarget => target_reason::CLOSEST_ENTITY,
        TargetReason::TargetAttackedEntity | TargetReason::TargetAttackedNearbyEntity => {
            target_reason::RETALIATE
        }
        TargetReason::TargetAttackedOwner | TargetReason::OwnerAttackedTarget => {
            target_reason::OWNER
        }
        TargetReason::PigZombieTarget | TargetReason::Angry => target_reason::ANGER,
        TargetReason::ForgotTarget | TargetReason::Fleeing => target_reason::FORGET,
        TargetReason::Unknown => target_reason::UNKNOWN,
    }
}

impl Forward for EntityTargetEvent {
    fn forward(&mut self, bridge: &Bridge) {
        let Some((world, entity)) = find(bridge, self.entity_id) else {
            return;
        };
        let mut fired = GameEvent {
            kind: event::ENTITY_TARGET,
            cancelled: self.cancelled,
            entity: entity.get_entity().entity_uuid.as_u128(),
            entity_type: &kind_of(entity.as_ref()),
            other: uuid_of(bridge, self.target_id),
            cause: reason(self.reason),
            ..GameEvent::default()
        };
        bridge.fire(&world, &mut fired);
        self.cancelled = fired.cancelled;
    }
}

impl Forward for EntityDeathEvent {
    fn forward(&mut self, bridge: &Bridge) {
        let entity = self.entity.get_entity();
        // Players have an event of their own
        if self.entity.get_player().is_some() {
            return;
        }
        let world = entity.world.load_full();
        let mut dying = EntityDying {
            drops: Some(items::list_text(&self.drops)),
            experience: self.dropped_exp,
            ..EntityDying::default()
        };
        bridge.host.entity_dying(
            Some(&mut bridge.game.view_of(&world)),
            Victim {
                world: bridge.game.handle(&world).index,
                entity: entity.entity_uuid.as_u128(),
                kind: &kind_of(self.entity.as_ref()),
                damage_type: &convert::qualified(registry::damage_name(self.damage_type)),
                killer: self.killer.map(|id| id.as_u128()),
            },
            &mut dying,
        );
        self.dropped_exp = dying.experience;
        if let Some(drops) = dying.drops {
            self.drops = items::list(&drops);
        }
    }
}

impl Forward for EntityRegainHealthEvent {
    fn forward(&mut self, bridge: &Bridge) {
        let Some((world, entity)) = find(bridge, self.entity_id) else {
            return;
        };
        let mut fired = GameEvent {
            kind: event::ENTITY_REGAIN_HEALTH,
            cancelled: self.cancelled,
            entity: entity.get_entity().entity_uuid.as_u128(),
            entity_type: &kind_of(entity.as_ref()),
            amount: self.amount.into(),
            // The event doesn't say why
            cause: soulshale_abi::events::regain_reason::CUSTOM,
            ..GameEvent::default()
        };
        bridge.fire(&world, &mut fired);
        self.cancelled = fired.cancelled;
        #[expect(clippy::cast_possible_truncation, reason = "a health")]
        {
            self.amount = fired.amount as f32;
        }
    }
}

impl Forward for EntityCombustEvent {
    fn forward(&mut self, bridge: &Bridge) {
        let Some((world, entity)) = find(bridge, self.entity_id) else {
            return;
        };
        let mut fired = GameEvent {
            kind: event::ENTITY_COMBUST,
            cancelled: self.cancelled,
            entity: entity.get_entity().entity_uuid.as_u128(),
            entity_type: &kind_of(entity.as_ref()),
            amount: self.duration_secs.into(),
            ..GameEvent::default()
        };
        bridge.fire(&world, &mut fired);
        self.cancelled = fired.cancelled;
        #[expect(clippy::cast_possible_truncation, reason = "a time in seconds")]
        {
            self.duration_secs = fired.amount as f32;
        }
    }
}

impl Forward for ProjectileLaunchEvent {
    fn forward(&mut self, bridge: &Bridge) {
        let Some((world, entity)) = find(bridge, self.entity_id) else {
            return;
        };
        let mut fired = GameEvent {
            kind: event::PROJECTILE_LAUNCH,
            cancelled: self.cancelled,
            entity: entity.get_entity().entity_uuid.as_u128(),
            entity_type: &kind_of(entity.as_ref()),
            other: uuid_of(bridge, self.shooter_id),
            ..GameEvent::default()
        };
        bridge.fire(&world, &mut fired);
        self.cancelled = fired.cancelled;
    }
}

impl Forward for ProjectileHitEvent {
    fn forward(&mut self, bridge: &Bridge) {
        let Some((world, entity)) = find(bridge, self.entity_id) else {
            return;
        };
        let at = self.hit_position.to_block_pos();
        let state = state_at(&world, &at);
        let mut fired = GameEvent {
            kind: event::PROJECTILE_HIT,
            cancelled: self.cancelled,
            entity: entity.get_entity().entity_uuid.as_u128(),
            entity_type: &kind_of(entity.as_ref()),
            other: uuid_of(bridge, self.hit_entity_id),
            pos: pos(at),
            state: if self.hit_entity_id.is_some() {
                ""
            } else {
                &state
            },
            ..GameEvent::default()
        };
        bridge.fire(&world, &mut fired);
        self.cancelled = fired.cancelled;
    }
}

/// A player going to or leaving a bed. Returns whether a plugin cancelled it.
fn bed(bridge: &Bridge, kind: u32, player: &Player, at: BlockPos) -> bool {
    let world = player.world();
    !bridge.host.player_block(
        kind,
        Some(&mut bridge.game.view_of(&world)),
        bridge.game.handle(&world).index,
        player.gameprofile.id.as_u128(),
        pos(at),
        &state_at(&world, &at),
    )
}

impl Forward for PlayerBedEnterEvent {
    fn forward(&mut self, bridge: &Bridge) {
        self.cancelled |= bed(bridge, event::PLAYER_BED_ENTER, &self.player, self.bed_pos);
    }
}

impl Forward for PlayerBedLeaveEvent {
    fn forward(&mut self, bridge: &Bridge) {
        bed(bridge, event::PLAYER_BED_LEAVE, &self.player, self.bed_pos);
    }
}

fn bucket(
    bridge: &Bridge,
    player: &Player,
    (world, at): (&Arc<World>, BlockPos),
    (action, held, result): (u32, &str, &str),
) -> bool {
    let item = |name: &str| format!("{{id:\"{name}\",count:1}}");
    let holds = |hand| {
        convert::qualified(player.inventory().get_stack_in_hand(hand).item.registry_key) == held
    };
    let used = if !holds(Hand::Right) && holds(Hand::Left) {
        Hand::Left
    } else {
        Hand::Right
    };
    let (held, result) = (item(held), item(result));
    let mut fired = GameEvent {
        kind: event::PLAYER_BUCKET,
        entity: player.gameprofile.id.as_u128(),
        cause: action,
        flags: hand(used),
        pos: pos(at),
        from: bridge.location(world, at.to_f64(), (0.0, 0.0)),
        extra: 1,
        item: &held,
        other_item: &result,
        ..GameEvent::default()
    };
    bridge.fire(world, &mut fired);
    fired.cancelled
}

impl Forward for PlayerBucketEmptyEvent {
    fn forward(&mut self, bridge: &Bridge) {
        let held = convert::qualified(&self.bucket);
        let items = (bucket_action::EMPTY, &*held, BUCKET);
        self.cancelled |= bucket(bridge, &self.player, (&self.world, self.block_pos), items);
    }
}

impl Forward for PlayerBucketFillEvent {
    fn forward(&mut self, bridge: &Bridge) {
        let filled = convert::qualified(&self.bucket);
        let items = (bucket_action::FILL, BUCKET, &*filled);
        self.cancelled |= bucket(bridge, &self.player, (&self.world, self.block_pos), items);
    }
}

impl Forward for WeatherChangeEvent {
    fn forward(&mut self, bridge: &Bridge) {
        let (rained, thunders) = {
            let now = self.world.weather.lock();
            let now = now.unwrap_or_else(PoisonError::into_inner);
            (now.raining, now.thundering)
        };
        if rained == self.to_weather_state {
            return;
        }
        let code = |rains| match (rains, thunders) {
            (false, _) => weather::CLEAR,
            (true, false) => weather::RAIN,
            (true, true) => weather::THUNDER,
        };
        let mut fired = GameEvent {
            kind: event::WEATHER_CHANGE,
            cancelled: self.cancelled,
            cause: code(self.to_weather_state),
            extra: code(rained).into(),
            flags: if thunders {
                weather_thunder::BEFORE | weather_thunder::NOW
            } else {
                0
            },
            ..GameEvent::default()
        };
        bridge.fire(&self.world, &mut fired);
        self.cancelled = fired.cancelled;
    }
}

fn world_event(bridge: &Bridge, kind: u32, world: &Arc<World>) {
    let dimension = bridge.game.dimension(world);
    let folder = convert::dimension_folder(&world.level);
    let mut fired = GameEvent {
        kind,
        key: &dimension,
        text: &folder,
        flags: 1,
        ..GameEvent::default()
    };
    bridge.fire(world, &mut fired);
}

impl Forward for WorldInitEvent {
    fn forward(&mut self, bridge: &Bridge) {
        world_event(bridge, event::WORLD_INIT, &self.world);
    }
}

impl Forward for WorldLoadEvent {
    fn forward(&mut self, bridge: &Bridge) {
        world_event(bridge, event::WORLD_LOAD, &self.world);
    }
}
