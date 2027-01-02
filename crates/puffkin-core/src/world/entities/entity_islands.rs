//! What each entity can read or change in a tick. [`TickGraph`](super::tick_graph::TickGraph)
//! uses it to find entities that can tick at the same time.

use std::ops::RangeInclusive;
use std::sync::Arc;

use puffkin_data::{
    Block,
    attributes::Attributes,
    data_component_impl::{EquipmentSlot, KineticWeaponImpl},
    entity::EntityType,
    tag,
    tag::Taggable,
};
use puffkin_util::math::{
    boundingbox::BoundingBox, get_section_cord, position::BlockPos, vector2::Vector2,
    vector3::Vector3,
};
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};

use puffkin_config::world::EntityIslandsConfig;
use puffkin_world::chunk::CHUNK_WIDTH;

use super::tick_graph::Buffers;
use crate::block::common::bubble_column::SURFACE_UPWARD_ACCELERATION;
use crate::block::common::redstone::SIGNAL_MAX;
use crate::entity::ai::brain::sensing::ITEM_SEARCH_RANGE;
use crate::entity::ai::target_match::TargetMatch;
use crate::entity::{
    DelayedLeash, EntityBase, max_fluid_push_speed,
    mob::{MobEntity, game_event_listener_links},
    player::Player,
    projectile::wind_charge::WindChargeEntity,
    tnt::TNTEntity,
    vehicle::{boat::BoatEntity, minecart::AbstractMinecart},
    velocity_transfer::PUSH_STRENGTH,
};
use crate::plugin::api::events::block::block_physics::BlockPhysicsEvent;
use crate::plugin::api::events::{
    block::{anvil_damage::AnvilDamageEvent, entity_block_form::EntityBlockFormEvent},
    entity::{
        EntityBreedEvent, EntityChangeBlockEvent, EntityMountEvent, EntityPoseChangeEvent,
        EntitySpawnEvent, EntityTargetEvent, EntityToggleSitEvent, PigZombieAngerEvent,
        StriderTemperatureChangeEvent, entity_teleport::EntityTeleportEvent,
    },
    vehicle::{vehicle_enter::VehicleEnterEvent, vehicle_update::VehicleUpdateEvent},
    world::GenericGameEvent,
};
use crate::plugin::{PluginManager, player::player_teleport::PlayerTeleportEvent};
use crate::world::World;

/// Reach of same-tick neighbour updates: a full wire line, the powered block and one component.
pub const BLOCK_UPDATE_REACH: f64 = SIGNAL_MAX as f64 + 2.0;

/// Grid cell size for large boxes.
const CELL_SIZE: f64 = 16.0;
const SMALL_CELL_SIZE: f64 = 4.0;
const MIN_COLUMN_DENSITY: usize = 32;

/// Distance around its path within which a vehicle picks somebody up, with a margin for whoever
/// moves there before its turn.
const PICKUP_REACH: f64 = 2.0;

/// Distance within which a mob hits, with the steps that it and its prey take first. Also covers
/// how far it gets by itself, like into a bed.
const STRIKE_REACH: f64 = 6.0;

/// Pushes that the search for threats allows for beforehand.
const EXPECTED_PUSHES: usize = 16;
/// Entities compared to all unaudited ones by one job.
const COMPARED_TOGETHER: usize = 128;

/// Largest speed one `Entity.push` adds.
const PUSH_SPEED: f64 = PUSH_STRENGTH * std::f64::consts::SQRT_2;

/// Extra motion covered by the contact block scan.
const SCAN_SLACK: f64 = 0.5;

/// Minimum probe margin for conservative neighbour effects.
const PUSH_SLACK: f64 = 3.0 * PUSH_SPEED;

// Larger regions retain the conservative contact-write fallback.
const MAX_CONTACT_SECTIONS: i64 = 64;
const MAX_CONTACT_BLOCKS: usize = 4096;

// Cell operations and candidate visits allowed in each planning phase.
const MIN_PLANNING_WORK: usize = 262_144;
const PLANNING_WORK_PER_ENTITY: usize = 256;
/// Boxes compared one by one for each unit of planning work.
const BOXES_PER_WORK: usize = 8;

pub(super) struct PlanningBudget {
    allowed: usize,
    remaining: usize,
}

impl Default for PlanningBudget {
    fn default() -> Self {
        Self::for_entities(0)
    }
}

impl PlanningBudget {
    pub(super) fn for_entities(count: usize) -> Self {
        let allowed = MIN_PLANNING_WORK.max(count * PLANNING_WORK_PER_ENTITY);
        Self {
            allowed,
            remaining: allowed,
        }
    }

    pub(super) fn spend(&mut self, work: usize) -> Option<()> {
        self.remaining = self.remaining.checked_sub(work)?;
        Some(())
    }

    pub(super) const fn spent(&self) -> usize {
        self.allowed - self.remaining
    }

    fn cells(&mut self, area: &BoundingBox, size: f64) -> Option<[RangeInclusive<i32>; 2]> {
        let (cells, count) = covered_cells(area, size)?;
        self.spend(count)?;
        Some(cells)
    }
}

/// The columns of cells that `area` touches, and how many there are.
fn covered_cells(area: &BoundingBox, size: f64) -> Option<([RangeInclusive<i32>; 2], usize)> {
    // Block reads intentionally span all Y levels.
    if area.min.y.is_nan() || area.max.y.is_nan() || area.min.y > area.max.y {
        return None;
    }
    let x = cells_of(area.min.x, area.max.x, size)?;
    let z = cells_of(area.min.z, area.max.z, size)?;
    let count = cell_count(&x)?.checked_mul(cell_count(&z)?)?;
    Some(([x, z], count))
}

const MIN_PARALLEL_ENTITIES: usize = 16;
/// Ticks until the next plan after a useless one. The interval doubles with every further one, so
/// that a single explosion doesn't keep the next ticks serial.
const SERIAL_PROBE_INTERVAL: u32 = 1;
const MAX_SERIAL_PROBE_INTERVAL: u32 = 320;
/// Plan again at once if at least one in this many entities came or left.
const CHANGED_SHARE_DIVISOR: usize = 8;
const PARALLEL_SHARE_DIVISOR: usize = 4;

#[derive(Default)]
pub(in crate::world) struct Schedule {
    /// Entities at the last plan.
    entity_count: usize,
    ticks_until_probe: u32,
    probe_interval: u32,
    /// Kept, because allocating and touching new memory takes longer than using it.
    pub(in crate::world) buffers: Buffers,
}

impl Schedule {
    pub(in crate::world) const fn should_plan(&mut self, entity_count: usize) -> bool {
        if entity_count < MIN_PARALLEL_ENTITIES {
            return false;
        }
        let changed = self.entity_count.abs_diff(entity_count) * CHANGED_SHARE_DIVISOR;
        if changed >= entity_count {
            self.probe_interval = 0;
        } else if self.ticks_until_probe > 0 {
            self.ticks_until_probe -= 1;
            return false;
        }
        self.entity_count = entity_count;
        true
    }

    pub(in crate::world) fn record_plan(&mut self, longest_chain: usize) -> bool {
        // A dominant chain leaves too little parallel work to pay for planning.
        let parallel =
            longest_chain < self.entity_count - self.entity_count / PARALLEL_SHARE_DIVISOR;
        // Only the serial preference is cached; parallel ticks always use a fresh plan.
        if parallel {
            self.probe_interval = 0;
            self.ticks_until_probe = 0;
        } else {
            self.probe_interval = if self.probe_interval == 0 {
                SERIAL_PROBE_INTERVAL
            } else {
                (self.probe_interval * 2).min(MAX_SERIAL_PROBE_INTERVAL)
            };
            self.ticks_until_probe = self.probe_interval - 1;
        }
        parallel
    }
}

/// A plugin listens to an event an entity tick can fire. Its handler may touch anything,
/// so the tick runs in list order.
// TODO: more events fire during entity ticks, e.g. the damage and explosion events.
#[must_use]
pub(in crate::world) fn plugins_observe_entity_ticks(
    plugins: &PluginManager,
    players: &[Arc<Player>],
) -> bool {
    plugins.has_handlers::<EntityTargetEvent>()
        || plugins.has_handlers::<EntityBreedEvent>()
        || plugins.has_handlers::<PigZombieAngerEvent>()
        || plugins.has_handlers::<EntityToggleSitEvent>()
        || plugins.has_handlers::<EntityBlockFormEvent>()
        || plugins.has_handlers::<EntityChangeBlockEvent>()
        || plugins.has_handlers::<AnvilDamageEvent>()
        || plugins.has_handlers::<StriderTemperatureChangeEvent>()
        || plugins.has_handlers::<EntityPoseChangeEvent>()
        || plugins.has_handlers::<EntitySpawnEvent>()
        || plugins.has_handlers::<GenericGameEvent>()
        || plugins.handles_sent_packets_in_tick(players)
        // Every vehicle tick, and a minecart picking up a mob.
        || plugins.has_handlers::<VehicleUpdateEvent>()
        || plugins.has_handlers::<EntityMountEvent>()
        || plugins.has_handlers::<VehicleEnterEvent>()
        // Trampled farmland pushes up whatever stands on it.
        || plugins.has_handlers::<EntityTeleportEvent>()
        || plugins.has_handlers::<PlayerTeleportEvent>()
}

pub(in crate::world) fn plugins_observe_passive_block_writes(plugins: &PluginManager) -> bool {
    plugins.has_handlers::<BlockPhysicsEvent>()
}

/// Block effects another entity can trigger, and any notifications around the owner.
pub struct PassiveBlockWrites {
    pub blocks: BoundingBox,
    pub notification_radius: f64,
}

/// What one entity can read or change next tick.
#[derive(Clone, Debug)]
pub struct TickReach {
    /// Type that searches find it by, or `None` if it may also spawn others or turn into them.
    pub entity_type: Option<&'static EntityType>,
    /// Space it can occupy during the tick.
    pub body: BoundingBox,
    /// Can change entities whose body overlaps this.
    pub entities: BoundingBox,
    /// Whether it only pushes those away.
    pub only_pushes: bool,
    /// Entities it looks for and reads, all but their velocity, but does not change. Each with the
    /// distance from its body.
    pub searches: Vec<(f64, TargetMatch)>,
    /// Can change players whose body overlaps this.
    pub players: BoundingBox,
    /// Can read players whose body overlaps this.
    pub visible_players: BoundingBox,
    pub block_reads: BoundingBox,
    pub block_writes: Option<BoundingBox>,
    /// Can act anywhere in the world.
    pub global: bool,
    /// Entities and players it can change at any distance.
    pub links: Vec<i32>,
    /// Entities and players it can read at any distance, all but their velocity.
    pub watched: Vec<i32>,
}

impl TickReach {
    /// Anything within `radius` of the box.
    #[must_use]
    pub fn conservative(bounding_box: &BoundingBox, radius: f64, links: Vec<i32>) -> Self {
        let body = bounding_box.expand(radius, radius, radius);
        let block_writes = body.expand(BLOCK_UPDATE_REACH, BLOCK_UPDATE_REACH, BLOCK_UPDATE_REACH);
        Self {
            entity_type: None,
            body,
            entities: body,
            only_pushes: false,
            searches: Vec::new(),
            players: body,
            visible_players: body,
            block_reads: block_writes,
            block_writes: Some(block_writes),
            global: false,
            links,
            watched: Vec::new(),
        }
    }

    /// Adds the reach of somebody who ticks in the same turn.
    fn include(&mut self, other: &Self) {
        self.entity_type = None;
        for (own, added) in [
            (&mut self.body, &other.body),
            (&mut self.entities, &other.entities),
            (&mut self.players, &other.players),
            (&mut self.visible_players, &other.visible_players),
            (&mut self.block_reads, &other.block_reads),
        ] {
            *own = union(own, added);
        }
        self.block_writes = match (&self.block_writes, &other.block_writes) {
            (Some(own), Some(added)) => Some(union(own, added)),
            (own, added) => own.or(*added),
        };
        self.only_pushes &= other.only_pushes;
        for search in &other.searches {
            if !self.searches.contains(search) {
                self.searches.push(*search);
            }
        }
        self.global |= other.global;
        self.links.extend(&other.links);
        self.watched.extend(&other.watched);
    }
}

/// Reach of an audited entity, as distances from its body.
#[derive(Clone, Debug)]
pub struct AuditedReach {
    pub id: i32,
    pub entity_type: &'static EntityType,
    pub bounding_box: BoundingBox,
    /// Horizontal and vertical distance it can move by itself.
    pub motion: (f64, f64),
    /// Distance within which it can change entities.
    pub entities: f64,
    /// Whether it only pushes those away.
    pub only_pushes: bool,
    /// Distances within which it only looks for entities.
    pub searches: Vec<(f64, TargetMatch)>,
    /// Distance within which it looks for players.
    pub players: f64,
    pub block_reads: f64,
    /// Area where block changes make it recompute its path.
    pub route: Option<BoundingBox>,
    pub changes_blocks: bool,
    pub global: bool,
    pub links: Vec<i32>,
    pub watched: Vec<i32>,
    /// Whether it goes after an entity that hurts it before its turn.
    pub strikes_back: bool,
    /// Whether others of its type then do so too.
    pub alerts_others: bool,
    /// What it can reach then.
    pub when_hurt: Option<Box<UnauditedReach>>,
}

/// Reach of an entity whose tick nobody audited, or that fights.
#[derive(Clone, Debug)]
pub struct UnauditedReach {
    pub id: i32,
    pub entity_type: &'static EntityType,
    pub reach: TickReach,
    /// Types it hurts or throws, besides those it is [linked](links_of) to. `None` for all.
    pub prey: Option<TargetMatch>,
    /// Where it can do that.
    pub strikes: BoundingBox,
    /// Whether others of its type also go after an entity that hurts it.
    pub alerts_others: bool,
}

impl UnauditedReach {
    /// Whether it never [threatens](Self::threatens) anybody.
    fn is_harmless(&self) -> bool {
        self.prey == Some(TargetMatch::NOBODY) && self.reach.links.is_empty()
    }

    /// Whether it can hurt or throw somebody who stays within `body` before their turn.
    fn threatens(&self, id: i32, entity_type: &'static EntityType, body: &BoundingBox) -> bool {
        overlaps(&self.reach.entities, body)
            && (self.reach.links.contains(&id)
                || (self.prey.is_none_or(|prey| prey.matches(entity_type))
                    && overlaps(&self.strikes, body)))
    }
}

impl AuditedReach {
    /// The reach of an entity that stays where it is and only changes itself. `None` if somebody
    /// rides it, because riders tick in its turn.
    #[must_use]
    pub fn at_rest(entity: &dyn EntityBase) -> Option<Self> {
        let base = entity.get_entity();
        (!base.has_passengers()).then(|| Self {
            id: base.entity_id,
            entity_type: base.entity_type,
            bounding_box: base.bounding_box.load(),
            motion: (0.0, 0.0),
            entities: 0.0,
            only_pushes: false,
            searches: Vec::new(),
            players: 0.0,
            block_reads: 1.0,
            route: None,
            changes_blocks: false,
            global: false,
            links: links_of(entity),
            watched: Vec::new(),
            strikes_back: false,
            alerts_others: false,
            when_hurt: None,
        })
    }

    /// The reach of an entity that falls, floats and slides, but has no will of its own. Something
    /// besides fluids can add `extra_speed` to it before it moves.
    #[must_use]
    pub fn drifting(entity: &dyn EntityBase, extra_speed: f64) -> Option<Self> {
        let base = entity.get_entity();
        let world = base.world.load();
        let pushes = extra_speed + max_fluid_push_speed(world.dimension.fast_lava);
        let velocity = base.velocity.load();
        let horizontal = velocity.x.hypot(velocity.z) + pushes;
        let vertical =
            velocity.y.abs() + pushes + entity.get_gravity() + SURFACE_UPWARD_ACCELERATION;
        let mut reach = Self {
            motion: (horizontal, vertical),
            ..Self::at_rest(entity)?
        };
        // Entering water splashes, wherever it ends up.
        let moved = reach.bounding_box.expand(horizontal, vertical, horizontal);
        game_event_listener_links(&world, false, &moved, &mut reach.links);
        reach.scan_contact_blocks(&world);
        Some(reach)
    }

    /// Flags blocks it can touch that change or teleport on contact.
    pub fn scan_contact_blocks(&mut self, world: &World) {
        let area = self
            .bounding_box
            .expand(
                self.motion.0 + SCAN_SLACK,
                self.motion.1 + SCAN_SLACK,
                self.motion.0 + SCAN_SLACK,
            )
            // Blocks stepped and landed on.
            .expand_towards(0.0, -1.0, 0.0);
        let blocks = (|| {
            let x = cells_of(area.min.x, area.max.x, 1.0)?;
            let y = cells_of(area.min.y, area.max.y, 1.0)?;
            let z = cells_of(area.min.z, area.max.z, 1.0)?;
            cell_count(&x)?
                .checked_mul(cell_count(&y)?)?
                .checked_mul(cell_count(&z)?)
        })();
        if blocks.is_none_or(|blocks| blocks > MAX_CONTACT_BLOCKS) {
            self.global = true;
            return;
        }
        let (min, max) = (area.min_block_pos().0, area.max_block_pos().0);
        for x in get_section_cord(min.x)..=get_section_cord(max.x) {
            for z in get_section_cord(min.z)..=get_section_cord(max.z) {
                for y in get_section_cord(min.y.max(world.get_bottom_y()))
                    ..=get_section_cord(max.y.min(world.get_top_y()))
                {
                    if !contact_section_may_change_blocks(world, x, y, z) {
                        continue;
                    }
                    let start = Vector3::new(x, y, z) * CHUNK_WIDTH as i32;
                    let end = start.add_raw(
                        CHUNK_WIDTH as i32 - 1,
                        CHUNK_WIDTH as i32 - 1,
                        CHUNK_WIDTH as i32 - 1,
                    );
                    for x in min.x.max(start.x)..=max.x.min(end.x) {
                        for y in min.y.max(start.y)..=max.y.min(end.y) {
                            for z in min.z.max(start.z)..=max.z.min(end.z) {
                                let block = world.get_block(&BlockPos::new(x, y, z));
                                // Shrieker warnings can affect players beyond block-update reach.
                                if block.id == Block::END_GATEWAY.id
                                    || block.works_like(&Block::SCULK_SHRIEKER)
                                {
                                    self.global = true;
                                } else if changes_on_contact(block) {
                                    self.changes_blocks = true;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Blocks whose contact, step or landing callbacks change blocks or change dimension.
// TODO: a touched tripwire updates hooks about 40 blocks along the wire, past the
// `BLOCK_UPDATE_REACH` that the writer's reach adds.
fn changes_on_contact(block: &Block) -> bool {
    block.has_tag(&tag::Block::MINECRAFT_PRESSURE_PLATES)
        || [
            &Block::DETECTOR_RAIL,
            &Block::TRIPWIRE,
            &Block::REDSTONE_ORE,
            &Block::DEEPSLATE_REDSTONE_ORE,
            &Block::BIG_DRIPLEAF,
            &Block::TURTLE_EGG,
            &Block::POWDER_SNOW,
            &Block::SCULK_SHRIEKER,
            &Block::SCULK_SENSOR,
            &Block::CALIBRATED_SCULK_SENSOR,
            &Block::LILY_PAD,
            &Block::FARMLAND,
            &Block::NETHER_PORTAL,
            &Block::END_PORTAL,
        ]
        .iter()
        .any(|candidate| candidate.id == block.id)
}

#[expect(
    clippy::large_enum_variant,
    reason = "Nearly all entities are audited, and boxing each one takes time in every tick."
)]
pub enum EntityReach {
    Audited(AuditedReach),
    Unaudited(Box<UnauditedReach>),
}

/// Which blocks an entity can change.
#[derive(Clone, Copy)]
pub(crate) enum BlockWriteCheck {
    /// It can place any block.
    Anything,
    /// It never places blocks that change on contact.
    NoContactBlocks,
    /// It only triggers blocks that change on contact, anywhere in its reach body.
    Contact,
}

impl EntityReach {
    #[must_use]
    pub(crate) fn block_write_check(&self, entity: &dyn EntityBase) -> BlockWriteCheck {
        match self {
            Self::Audited(audited) if !audited.changes_blocks => BlockWriteCheck::Contact,
            // Chest carts change blocks only through contact callbacks along their move. Knockback
            // before their turn isn't clamped vertically, so the whole body counts.
            Self::Unaudited(unaudited)
                if entity.get_entity().entity_type == &EntityType::CHEST_MINECART
                    && entity.cast_any().is::<AbstractMinecart>()
                    && unaudited.reach.links.is_empty() =>
            {
                let world = entity.get_entity().world.load();
                if world.server.upgrade().is_some_and(|server| {
                    (server.plugin_manager).handles_sent_packets_in_tick(&world.players.load())
                }) {
                    return BlockWriteCheck::Anything;
                }
                BlockWriteCheck::Contact
            }
            Self::Unaudited(unaudited) if unaudited.prey.is_none() => BlockWriteCheck::Anything,
            _ => BlockWriteCheck::NoContactBlocks,
        }
    }

    #[must_use]
    pub fn of(entity: &dyn EntityBase, config: &EntityIslandsConfig) -> Self {
        let Some(mut reach) = entity.audited_reach() else {
            return Self::Unaudited(Box::new(Self::unaudited(entity, config)));
        };
        if reach.strikes_back {
            reach.when_hurt = Some(Box::new(UnauditedReach {
                alerts_others: reach.alerts_others,
                ..Self::unaudited(entity, config)
            }));
        }
        Self::Audited(reach)
    }

    fn unaudited(entity: &dyn EntityBase, config: &EntityIslandsConfig) -> UnauditedReach {
        let base = entity.get_entity();
        let mut reach = Self::conservative(entity, config);
        let hunter = entity
            .get_mob()
            .and_then(|mob| mob.prey().map(|prey| (mob, prey)));
        let steps = base.bounding_box.load().expand_all(
            base.velocity.load().length()
                + hunter.map_or(0.0, |(mob, _)| mob.additional_tick_movement())
                + STRIKE_REACH,
        );
        if hunter.is_some_and(|(mob, _)| !mob.may_teleport())
            && !base.has_vehicle()
            && !base.has_passengers()
        {
            reach.body = steps;
        }
        // Some weapons hit more than the one they are used on.
        let prey = hunter
            .filter(|(mob, _)| !holds_special_weapon(mob.get_mob_entity()))
            .map(|(_, prey)| prey);
        let strikes = if prey.is_some() {
            steps
        } else {
            reach.entities
        };
        UnauditedReach {
            id: base.entity_id,
            entity_type: base.entity_type,
            reach,
            prey,
            strikes,
            alerts_others: true,
        }
    }

    /// Everything around an entity whose tick is not audited.
    fn conservative(entity: &dyn EntityBase, config: &EntityIslandsConfig) -> TickReach {
        let base = entity.get_entity();
        let minecart = entity.cast_any().downcast_ref::<AbstractMinecart>();
        // A cart clamps its own track and horizontal speed, so pushes before its turn can't
        // carry it sideways past this.
        let movement = base
            .velocity
            .load()
            .length()
            .max(minecart.map_or(0.0, AbstractMinecart::max_tick_travel))
            + entity
                .get_mob()
                .map_or(0.0, crate::entity::mob::Mob::additional_tick_movement);
        // A TNT cart set off by a push or a hit still keeps its blast inside the island.
        let margin = config.unaudited_reach.max(
            minecart
                .and_then(AbstractMinecart::explosion_reach)
                .unwrap_or(0.0),
        );
        let mut radius = margin
            + entity.get_living_entity().map_or(0.0, |living| {
                living
                    .get_attribute_value(&Attributes::FOLLOW_RANGE)
                    .max(0.0)
            });
        if entity
            .get_mob()
            .is_some_and(|mob| mob.get_mob_entity().has_brain())
        {
            radius = radius.max(ITEM_SEARCH_RANGE);
        }
        radius += movement;
        let mut reach =
            TickReach::conservative(&base.bounding_box.load(), radius, links_of(entity));
        if let Some(mob) = entity.get_mob() {
            let player_radius = radius.max(mob.player_tick_range() + movement);
            reach.players =
                base.bounding_box
                    .load()
                    .expand(player_radius, player_radius, player_radius);
            let block_radius = mob.conservative_block_read_radius() + movement;
            if block_radius > radius + BLOCK_UPDATE_REACH {
                reach.block_reads =
                    base.bounding_box
                        .load()
                        .expand(block_radius, block_radius, block_radius);
            }
        }
        // Wind charges can hit after gateway contact, and their impacts can trigger remote
        // damage effects such as death protection teleports. TNT can exceed the configured
        // margins through its blast power and chained block updates.
        reach.global = entity.cast_any().is::<WindChargeEntity>()
            || entity
                .get_mob()
                .is_some_and(crate::entity::mob::Mob::has_global_tick_reach)
            || entity
                .cast_any()
                .downcast_ref::<TNTEntity>()
                .is_some_and(TNTEntity::is_about_to_explode)
            || minecart.is_some_and(AbstractMinecart::may_explode_next_tick);
        reach
    }

    /// The reach of an entity that others can move by `extra` before its turn.
    fn grown(self, extra: f64) -> TickReach {
        match self {
            Self::Audited(audited) => finish(audited, extra),
            Self::Unaudited(unaudited) => {
                let mut reach = unaudited.reach;
                reach.body = reach.body.expand_all(extra);
                reach
            }
        }
    }

    const fn is_global(&self) -> bool {
        match self {
            Self::Audited(reach) => reach.global,
            Self::Unaudited(unaudited) => unaudited.reach.global,
        }
    }
}

fn holds_special_weapon(mob: &MobEntity) -> bool {
    let equipment = mob
        .living_entity
        .entity_equipment
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let weapon = equipment.get(&EquipmentSlot::MAIN_HAND);
    weapon.has_enchantments() || weapon.get_data_component::<KineticWeaponImpl>().is_some()
}

/// Vehicle, passengers, leash holder, owner, target and recent attackers.
#[must_use]
pub fn links_of(entity: &dyn EntityBase) -> Vec<i32> {
    let mut links = links_without_target(entity);
    if let Some(target) = entity
        .get_mob()
        .and_then(|mob| mob.get_mob_entity().get_target())
    {
        links.push(target.get_entity().entity_id);
    }
    links
}

/// [`links_of`] for a mob that cannot reach its target in this tick.
#[must_use]
pub(crate) fn links_without_target(entity: &dyn EntityBase) -> Vec<i32> {
    let base = entity.get_entity();
    let mut links: Vec<i32> = base
        .passengers
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .map(|passenger| passenger.get_entity().entity_id)
        .collect();
    for other in [base.get_vehicle(), base.get_leash_holder()]
        .into_iter()
        .flatten()
    {
        links.push(other.get_entity().entity_id);
    }
    if let Some(DelayedLeash::Entity(uuid)) = *base
        .delayed_leash
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
    {
        let world = base.world.load();
        links.extend(
            world
                .get_entity_by_uuid(uuid)
                .map(|holder| holder.get_entity().entity_id)
                .or_else(|| {
                    world
                        .get_player_by_uuid(uuid)
                        .map(|player| player.entity_id())
                }),
        );
    }
    if let Some(owner) = entity.get_owner_entity() {
        links.push(owner.get_entity().entity_id);
    }
    if let Some(fish) = entity.get_mob().and_then(|mob| mob.as_schooling_fish())
        && let Some(leader) = fish.leader()
    {
        links.push(leader.get_entity().entity_id);
    }
    if let Some(bullet) = entity
        .cast_any()
        .downcast_ref::<crate::entity::projectile::shulker_bullet::ShulkerBulletEntity>(
    ) && let Some(target) = bullet.target()
    {
        links.push(target.get_entity().entity_id);
    }
    if let Some(hook) = entity
        .cast_any()
        .downcast_ref::<crate::entity::projectile::fishing_bobber::FishingBobberEntity>(
    ) && let Some(hooked_id) = hook.hooked_id()
    {
        links.push(hooked_id);
    }
    if let Some(mob) = entity.get_mob() {
        links.extend(mob.tick_links());
    }
    if let Some(living) = entity.get_living_entity() {
        // Kill credit on death.
        links.extend(living.player_kill_credit_id());
        links.extend(living.get_last_hurt_by_mob_id().filter(|id| *id != 0));
    }
    links
}

/// Turns reports into reaches.
///
/// Audited bodies grow by the pushes they can receive, and by
/// `knockback_reach` within reach of an entity that can hurt or throw them.
/// Returns `None` when the tick needs serial execution or planning exceeds its budget.
#[must_use]
pub fn resolve(
    mut reports: Vec<EntityReach>,
    config: &EntityIslandsConfig,
) -> Option<Vec<TickReach>> {
    if reports.iter().any(EntityReach::is_global) {
        return None;
    }
    let mut budget = PlanningBudget::for_entities(reports.len());
    budget.spend(reports.len())?;
    expect_revenge(&mut reports, config, &mut budget)?;

    let unaudited: Vec<_> = reports
        .iter()
        .filter_map(|report| match report {
            EntityReach::Audited(_) => None,
            EntityReach::Unaudited(unaudited) => Some(unaudited),
        })
        .collect();
    budget.spend(unaudited.len() * reports.len() / BOXES_PER_WORK)?;
    let threats: Vec<_> = unaudited
        .iter()
        .filter(|unaudited| !unaudited.is_harmless())
        .collect();
    let is_threat_to = |id: i32, entity_type: &'static EntityType, body: &BoundingBox| {
        threats
            .iter()
            .any(|other| other.id != id && other.threatens(id, entity_type, body))
    };
    let threatened = |audited: &AuditedReach, pushes: usize| {
        let probe = grown_body(
            audited,
            pushes as f64 * PUSH_SPEED + config.knockback_reach.max(PUSH_SLACK),
        );
        is_threat_to(audited.id, audited.entity_type, &probe)
    };
    // Pushes by unaudited entities, and whether one of those is a threat.
    let exposed: Vec<_> = reports
        .par_iter()
        .with_min_len(COMPARED_TOGETHER)
        .map(|report| {
            let audited = match report {
                EntityReach::Audited(audited) => audited,
                EntityReach::Unaudited(unaudited) => {
                    let body = &unaudited.reach.body;
                    return (0, is_threat_to(unaudited.id, unaudited.entity_type, body));
                }
            };
            let pushes = unaudited
                .iter()
                .filter(|other| overlaps(&other.reach.body, &audited.bounding_box))
                .count();
            (pushes, threatened(audited, pushes + EXPECTED_PUSHES))
        })
        .collect();

    let mut pushers = Grid::default();
    let mut query = Query::new(reports.len());
    let mut growth = Vec::with_capacity(reports.len());
    for (report, (mut pushes, mut is_threatened)) in reports.iter().zip(exposed) {
        if let EntityReach::Audited(audited) = report {
            let mut expected = pushes + EXPECTED_PUSHES;
            pushers.for_each_overlapping(&mut query, &audited.bounding_box, &mut budget, |_| {
                pushes += 1;
            })?;
            while pushes > expected && !is_threatened {
                expected = pushes;
                is_threatened = threatened(audited, pushes);
            }
        }
        let mut extra = pushes as f64 * PUSH_SPEED;
        if is_threatened {
            extra += config.knockback_reach;
        }
        if let EntityReach::Audited(audited) = report {
            // Travel precedes pushing. Later audited turns can only change this body's
            // velocity for the next tick, so they do not grow its current movement bound.
            let body = grown_body(audited, extra);
            pushers.insert(pushers.boxes.len(), body, &mut budget)?;
        }
        growth.push(extra);
    }
    let reaches = reports
        .into_par_iter()
        .with_min_len(COMPARED_TOGETHER)
        .zip(growth)
        .map(|(report, extra)| report.grown(extra));
    Some(reaches.collect())
}

/// Vehicles tick whoever rides them in their own turn, also somebody they pick up in it.
/// Returns `None` when planning exceeds its budget.
pub(crate) fn include_riders(
    world: &World,
    tickable: &[&Arc<dyn EntityBase>],
    reaches: &mut [TickReach],
) -> Option<()> {
    let mut budget = PlanningBudget::for_entities(reaches.len());
    let mut slots = None;
    for (slot, vehicle) in tickable.iter().enumerate() {
        // Nobody rides an audited entity.
        if reaches[slot].entity_type.is_some() {
            continue;
        }
        let base = vehicle.get_entity();
        let mut riders: Vec<Arc<dyn EntityBase>> = Vec::new();
        if picks_up_riders(vehicle.as_ref()) {
            let distance = base.velocity.load().length() + PICKUP_REACH;
            riders = world.get_entities_at_box(&base.bounding_box.load().expand_all(distance));
        } else if !base.has_passengers() {
            continue;
        }
        let slots = slots.get_or_insert_with(|| {
            let ids = tickable.iter().map(|entity| entity.get_entity().entity_id);
            ids.zip(0..).collect::<FxHashMap<i32, usize>>()
        });
        riders.push((*vehicle).clone());
        let mut included = FxHashSet::default();
        while let Some(rider) = riders.pop() {
            let rider = rider.get_entity();
            budget.spend(1)?;
            if !included.insert(rider.entity_id) {
                continue;
            }
            riders.extend(
                rider
                    .passengers
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .iter()
                    .cloned(),
            );
            if let Some(&rider) = slots.get(&rider.entity_id)
                && rider != slot
            {
                let reach = reaches[rider].clone();
                budget.spend(reach.links.len() + reach.watched.len() + reach.searches.len())?;
                reaches[slot].include(&reach);
            }
        }
        // Vehicles in one spot include each other, so the ids would double with each of them.
        let reach = &mut reaches[slot];
        for ids in [&mut reach.links, &mut reach.watched] {
            ids.sort_unstable();
            ids.dedup();
        }
    }
    Some(())
}

fn picks_up_riders(entity: &dyn EntityBase) -> bool {
    entity.get_entity().entity_type == &EntityType::MINECART || entity.cast_any().is::<BoatEntity>()
}

/// Finds the entities that can be hurt before their turn. They strike back in it and tell others
/// of their kind, who then have a target that they did not report.
fn expect_revenge(
    reports: &mut [EntityReach],
    config: &EntityIslandsConfig,
    budget: &mut PlanningBudget,
) -> Option<()> {
    let strikes_back = |report: &EntityReach| match report {
        EntityReach::Audited(audited) => audited.when_hurt.is_some(),
        EntityReach::Unaudited(unaudited) => unaudited.prey.is_some(),
    };
    let margin = config.knockback_reach.max(PUSH_SLACK);
    let where_hurt = |report: &EntityReach| match report {
        EntityReach::Audited(audited) => grown_body(audited, margin),
        EntityReach::Unaudited(unaudited) => unaudited.strikes,
    };
    let mut unhurt: Vec<(usize, BoundingBox)> = Vec::new();
    let mut threats: Vec<usize> = Vec::new();
    for (slot, report) in reports.iter().enumerate() {
        if strikes_back(report) {
            unhurt.push((slot, where_hurt(report)));
        }
        if matches!(report, EntityReach::Unaudited(unaudited) if !unaudited.is_harmless()) {
            threats.push(slot);
        }
    }
    while let Some(slot) = threats.pop() {
        budget.spend(unhurt.len() / BOXES_PER_WORK + 1)?;
        let EntityReach::Unaudited(threat) = &reports[slot] else {
            continue;
        };
        let hurt: Vec<_> = unhurt
            .extract_if(.., |(other, body)| {
                overlaps(&threat.reach.entities, body)
                    && *other != slot
                    && match &reports[*other] {
                        EntityReach::Audited(audited) => {
                            threat.threatens(audited.id, audited.entity_type, body)
                        }
                        EntityReach::Unaudited(unaudited) => {
                            threat.threatens(unaudited.id, unaudited.entity_type, body)
                        }
                    }
            })
            .collect();
        for (victim, _) in hurt {
            if let EntityReach::Audited(audited) = &mut reports[victim]
                && let Some(when_hurt) = audited.when_hurt.take()
            {
                reports[victim] = EntityReach::Unaudited(when_hurt);
                threats.push(victim);
            }
            let EntityReach::Unaudited(victim) = &reports[victim] else {
                continue;
            };
            if !victim.alerts_others {
                continue;
            }
            let (kind, told) = (victim.entity_type, victim.reach.entities);
            budget.spend(reports.len() / BOXES_PER_WORK + 1)?;
            for (other, report) in reports.iter_mut().enumerate() {
                if let EntityReach::Audited(audited) = report
                    && audited.entity_type == kind
                    && overlaps(&told, &grown_body(audited, margin))
                    && let Some(when_hurt) = audited.when_hurt.take()
                {
                    *report = EntityReach::Unaudited(when_hurt);
                    threats.push(other);
                }
            }
            for (slot, body) in &mut unhurt {
                *body = where_hurt(&reports[*slot]);
            }
        }
    }
    Some(())
}

/// Removes contact-write fallbacks that no writer can make necessary.
pub(crate) fn prune_block_writes(
    world: &World,
    reaches: &mut [TickReach],
    checks: &[BlockWriteCheck],
    passive_writes: &[(i32, PassiveBlockWrites)],
) -> Option<()> {
    if reaches.iter().any(|reach| reach.global) {
        return Some(());
    }
    let mut budget = PlanningBudget::for_entities(reaches.len());
    budget.spend(reaches.len())?;
    let mut candidates = Vec::new();
    let mut contacts = Grid::default();
    let mut sections = FxHashMap::default();
    for (slot, reach) in reaches.iter().enumerate() {
        if reach.block_writes.is_none() || !matches!(checks[slot], BlockWriteCheck::Contact) {
            continue;
        }
        let area = reach.body.expand_towards(0.0, -1.0, 0.0);
        let contact = BoundingBox::new(
            area.min_block_pos().0.to_f64(),
            area.max_block_pos().0.to_f64() + Vector3::new(1.0, 1.0, 1.0),
        );
        if contact_may_change_blocks(world, &contact, &mut sections) {
            continue;
        }
        contacts.insert(candidates.len(), contact, &mut budget)?;
        candidates.push(slot);
    }
    if candidates.is_empty() {
        return Some(());
    }
    // Whoever touches a block that changes on contact never makes a new one out of it.
    let placed = reaches
        .iter()
        .zip(checks)
        .filter(|(_, check)| matches!(check, BlockWriteCheck::Anything))
        .filter_map(|(reach, _)| reach.block_writes.as_ref());
    let passive = passive_writes.iter().map(|(_, writes)| &writes.blocks);
    let mut query = Query::new(candidates.len());
    let mut needed = vec![false; candidates.len()];
    for area in placed.chain(passive) {
        contacts.for_each_overlapping(&mut query, area, &mut budget, |candidate| {
            needed[candidate] = true;
        })?;
    }
    for (slot, needed) in candidates.into_iter().zip(needed) {
        if !needed {
            reaches[slot].block_writes = None;
        }
    }
    Some(())
}

fn contact_may_change_blocks(
    world: &World,
    contact: &BoundingBox,
    sections: &mut FxHashMap<(i32, i32, i32), bool>,
) -> bool {
    if [
        contact.min.x,
        contact.min.y,
        contact.min.z,
        contact.max.x,
        contact.max.y,
        contact.max.z,
    ]
    .iter()
    .any(|value| !value.is_finite())
    {
        return true;
    }
    let bottom = world.dimension.min_y;
    let top = bottom + world.dimension.height;
    let min_y = (contact.min.y as i32).max(bottom);
    let max_y = ((contact.max.y - 1.0) as i32).min(top - 1);
    if min_y > max_y {
        return false;
    }
    let min = [
        get_section_cord(contact.min.x as i32),
        get_section_cord(min_y),
        get_section_cord(contact.min.z as i32),
    ];
    let max = [
        get_section_cord((contact.max.x - 1.0) as i32),
        get_section_cord(max_y),
        get_section_cord((contact.max.z - 1.0) as i32),
    ];
    let volume = (0..3).fold(1i64, |volume, axis| {
        volume.saturating_mul(i64::from(max[axis]) - i64::from(min[axis]) + 1)
    });
    if volume > MAX_CONTACT_SECTIONS {
        return true;
    }
    for x in min[0]..=max[0] {
        for z in min[2]..=max[2] {
            for y in min[1]..=max[1] {
                if *sections
                    .entry((x, y, z))
                    .or_insert_with(|| contact_section_may_change_blocks(world, x, y, z))
                {
                    return true;
                }
            }
        }
    }
    false
}

fn contact_section_may_change_blocks(world: &World, x: i32, y: i32, z: i32) -> bool {
    world
        .level
        .read_chunk_sync(&Vector2::new(x, z), |chunk| {
            let blocks = chunk
                .section
                .block_sections
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let index = y - get_section_cord(chunk.section.min_y);
            usize::try_from(index)
                .ok()
                .and_then(|index| blocks.get(index))
                .is_none_or(|palette| {
                    palette.contains_matching(|state| {
                        let block = Block::from_state_id(state);
                        block.id == Block::END_GATEWAY.id || changes_on_contact(block)
                    })
                })
        })
        .unwrap_or(true)
}

fn grown_body(audited: &AuditedReach, extra: f64) -> BoundingBox {
    let (horizontal, vertical) = audited.motion;
    audited
        .bounding_box
        .expand(horizontal + extra, vertical + extra, horizontal + extra)
}

fn finish(audited: AuditedReach, extra: f64) -> TickReach {
    let body = grown_body(&audited, extra);
    let around = |distance: f64| body.expand(distance, distance, distance);
    let changes_blocks = audited.changes_blocks || extra > SCAN_SLACK;
    let block_writes = changes_blocks.then(|| around(BLOCK_UPDATE_REACH));
    let mut block_reads = around(if changes_blocks {
        audited.block_reads.max(BLOCK_UPDATE_REACH)
    } else {
        audited.block_reads
    });
    if let Some(route) = &audited.route {
        block_reads = union(&block_reads, route);
    }
    // Searches follow water columns down to the bottom of the world.
    block_reads.min.y = f64::NEG_INFINITY;
    block_reads.max.y = f64::INFINITY;
    TickReach {
        entity_type: Some(audited.entity_type),
        body,
        entities: around(audited.entities),
        only_pushes: audited.only_pushes,
        searches: audited.searches,
        // Player pickup range in `World::tick`.
        players: body.expand(1.0, 0.5, 1.0),
        visible_players: around(audited.players),
        block_reads,
        block_writes,
        global: audited.global,
        links: audited.links,
        watched: audited.watched,
    }
}

pub(super) const fn union(a: &BoundingBox, b: &BoundingBox) -> BoundingBox {
    BoundingBox::new(
        puffkin_util::math::vector3::Vector3::new(
            a.min.x.min(b.min.x),
            a.min.y.min(b.min.y),
            a.min.z.min(b.min.z),
        ),
        puffkin_util::math::vector3::Vector3::new(
            a.max.x.max(b.max.x),
            a.max.y.max(b.max.y),
            a.max.z.max(b.max.z),
        ),
    )
}

/// Touching faces count as overlapping.
pub(super) fn overlaps(a: &BoundingBox, b: &BoundingBox) -> bool {
    a.min.x <= b.max.x
        && a.max.x >= b.min.x
        && a.min.y <= b.max.y
        && a.max.y >= b.min.y
        && a.min.z <= b.max.z
        && a.max.z >= b.min.z
}

fn cells_of(min: f64, max: f64, size: f64) -> Option<RangeInclusive<i32>> {
    if !min.is_finite() || !max.is_finite() || min > max {
        return None;
    }
    Some(((min / size).floor() as i32)..=((max / size).floor() as i32))
}

fn cell_count(range: &RangeInclusive<i32>) -> Option<usize> {
    usize::try_from(i64::from(*range.end()) - i64::from(*range.start()) + 1).ok()
}

/// The boxes in a column, as a linked list in [`Grid::members`].
#[derive(Clone, Copy)]
struct Cell {
    last: u32,
    count: u32,
}

const NO_MEMBER: u32 = u32::MAX;

/// Cells along each side of a page, as a power of two.
const PAGE_BITS: u32 = 3;
const PAGE_SIZE: i32 = 1 << PAGE_BITS;
type Page = [Cell; 1 << (2 * PAGE_BITS)];

/// Cells by their coordinates. Most areas lie in one page, which takes one lookup.
#[derive(Default)]
struct Cells {
    slots: FxHashMap<(i32, i32), u32>,
    pages: Vec<Page>,
    /// Cells with a member.
    used: usize,
}

impl Cells {
    /// The pages that `cells` touch, each with the indices of those cells in it.
    fn pages_of(
        [xs, zs]: [RangeInclusive<i32>; 2],
    ) -> impl Iterator<Item = ((i32, i32), impl Iterator<Item = usize>)> {
        let pages =
            |cells: &RangeInclusive<i32>| (cells.start() >> PAGE_BITS)..=(cells.end() >> PAGE_BITS);
        let inside = |cells: &RangeInclusive<i32>, page: i32| {
            let start = page << PAGE_BITS;
            let first = cells.start().saturating_sub(start).max(0);
            first..=cells.end().saturating_sub(start).min(PAGE_SIZE - 1)
        };
        let page_zs = pages(&zs);
        pages(&xs).flat_map(move |x| {
            let (xs, zs) = (inside(&xs, x), zs.clone());
            page_zs.clone().map(move |z| {
                let zs = inside(&zs, z);
                let row = move |x: i32| zs.clone().map(move |z| (x << PAGE_BITS | z) as usize);
                ((x, z), xs.clone().flat_map(row))
            })
        })
    }

    fn clear(&mut self) {
        self.slots.clear();
        self.pages.clear();
        self.used = 0;
    }
}

/// Boxes bucketed by column. Slots are inserted in order from zero.
#[derive(Default)]
pub(super) struct Grid {
    refined: bool,
    small_cells: Cells,
    cells: Cells,
    /// A slot, and the member of the same cell before it.
    members: Vec<(u32, u32)>,
    boxes: Vec<BoundingBox>,
}

impl Grid {
    pub(super) const fn len(&self) -> usize {
        self.boxes.len()
    }

    pub(super) fn area_of(&self, slot: usize) -> Option<&BoundingBox> {
        self.boxes.get(slot)
    }

    pub(super) fn insert(
        &mut self,
        slot: usize,
        area: BoundingBox,
        budget: &mut PlanningBudget,
    ) -> Option<()> {
        debug_assert_eq!(slot, self.boxes.len());
        self.insert_cells(slot, area, budget)?;
        self.boxes.push(area);
        if !self.refined
            && self.cells.used > 0
            && self.boxes.len() / MIN_COLUMN_DENSITY >= self.cells.used
        {
            // Sparse grids retain the cheaper coarse-only query path.
            self.refined = true;
            self.cells.clear();
            self.members.clear();
            for slot in 0..self.boxes.len() {
                self.insert_cells(slot, self.boxes[slot], budget)?;
            }
        }
        Some(())
    }

    fn insert_cells(
        &mut self,
        slot: usize,
        area: BoundingBox,
        budget: &mut PlanningBudget,
    ) -> Option<()> {
        let (cells, size) = if self.refined
            && area.max.x - area.min.x <= SMALL_CELL_SIZE
            && area.max.z - area.min.z <= SMALL_CELL_SIZE
        {
            (&mut self.small_cells, SMALL_CELL_SIZE)
        } else {
            (&mut self.cells, CELL_SIZE)
        };
        for (page, covered) in Cells::pages_of(budget.cells(&area, size)?) {
            let page = *cells.slots.entry(page).or_insert_with(|| {
                let empty = Cell {
                    last: NO_MEMBER,
                    count: 0,
                };
                cells.pages.push([empty; 1 << (2 * PAGE_BITS)]);
                cells.pages.len() as u32 - 1
            });
            let page = &mut cells.pages[page as usize];
            for index in covered {
                let cell = &mut page[index];
                cells.used += usize::from(cell.count == 0);
                self.members.push((slot as u32, cell.last));
                cell.last = self.members.len() as u32 - 1;
                cell.count += 1;
            }
        }
        Some(())
    }

    pub(super) fn for_each_overlapping(
        &self,
        query: &mut Query,
        area: &BoundingBox,
        budget: &mut PlanningBudget,
        mut visit: impl FnMut(usize),
    ) -> Option<()> {
        // Mobs look for players so far away that comparing the few there are takes less.
        let comparisons = self.boxes.len() / BOXES_PER_WORK + 1;
        if comparisons <= covered_cells(area, CELL_SIZE)?.1 {
            budget.spend(comparisons)?;
            for (member, other) in self.boxes.iter().enumerate() {
                if overlaps(area, other) {
                    visit(member);
                }
            }
            return Some(());
        }
        query.next();
        for (cells, size) in [
            (&self.small_cells, SMALL_CELL_SIZE),
            (&self.cells, CELL_SIZE),
        ] {
            if cells.used == 0 {
                continue;
            }
            for (page, covered) in Cells::pages_of(budget.cells(area, size)?) {
                let Some(&page) = cells.slots.get(&page) else {
                    continue;
                };
                let page = &cells.pages[page as usize];
                for cell in covered.map(|index| page[index]) {
                    budget.spend(cell.count as usize)?;
                    let mut next = cell.last;
                    while next != NO_MEMBER {
                        let (member, before) = self.members[next as usize];
                        let member = member as usize;
                        if query.visit(member) && overlaps(area, &self.boxes[member]) {
                            visit(member);
                        }
                        next = before;
                    }
                }
            }
        }
        Some(())
    }
}

/// Visits each member once per query.
pub(super) struct Query {
    stamps: Vec<u32>,
    current: u32,
}

impl Query {
    pub(super) fn new(len: usize) -> Self {
        Self {
            stamps: vec![0; len],
            current: 0,
        }
    }

    const fn next(&mut self) {
        self.current += 1;
    }

    fn visit(&mut self, member: usize) -> bool {
        let stamp = &mut self.stamps[member];
        let first = *stamp != self.current;
        *stamp = self.current;
        first
    }
}

#[cfg(test)]
mod tests {
    use super::super::tick_graph::tests::{cube, in_order, node};
    use super::*;
    use crate::Server;
    use crate::test_support;
    use crate::{
        entity::{Entity, r#type::from_type},
        plugin::{
            EventPriority, EventRwHandler, api::events::Payload, player::PlayerChatEvent,
            server::packet::PacketSentEvent,
        },
        world::BlockFlags,
    };
    use puffkin_data::dimension::Dimension;
    use std::sync::{Mutex, PoisonError, atomic::Ordering::Relaxed};
    use std::thread::{self, ThreadId};

    struct IgnoreEvent;
    impl<E: Payload> EventRwHandler<E> for IgnoreEvent {
        fn handle<'a>(
            &'a self,
            _server: &'a Arc<Server>,
            _event: &'a mut E,
        ) -> crate::plugin::BoxFuture<'a, ()> {
            Box::pin(async {})
        }
    }

    fn force_separated_chunk(world: &World, index: usize) -> Vector2<i32> {
        let chunk = Vector2::new(index as i32 * 32, 0);
        world.level.loaded_chunks.insert(
            chunk,
            puffkin_world::chunk::ChunkData::empty_sync(chunk.x, chunk.y),
        );
        world
            .forced_chunks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(chunk);
        chunk
    }

    struct ObserveChargeTick {
        entity: Entity,
        charge: Arc<dyn EntityBase>,
        tick: Mutex<Option<(ThreadId, bool)>>,
    }

    impl EntityBase for ObserveChargeTick {
        fn get_entity(&self) -> &Entity {
            &self.entity
        }

        fn get_living_entity(&self) -> Option<&crate::entity::living::LivingEntity> {
            None
        }

        fn cast_any(&self) -> &dyn std::any::Any {
            self
        }

        fn tick(&self, _caller: &dyn EntityBase, _server: &Server) {
            let removed = self.charge.get_entity().is_removed();
            *self.tick.lock().unwrap_or_else(PoisonError::into_inner) =
                Some((thread::current().id(), removed));
        }
    }

    #[tokio::test]
    async fn wind_charge_impacts_preserve_world_tick_order()
    -> Result<(), Box<dyn std::error::Error>> {
        for kind in [&EntityType::WIND_CHARGE, &EntityType::BREEZE_WIND_CHARGE] {
            let folder = tempfile::tempdir()?;
            let server = test_support::server(&folder).await?;
            let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
            let plugins = &server.plugin_manager;
            plugins.register_blocking::<PlayerChatEvent, _>(
                Arc::new(IgnoreEvent),
                EventPriority::Normal,
                None,
            );
            assert!(!plugins_observe_entity_ticks(&server.plugin_manager, &[]));

            for index in 0..MIN_PARALLEL_ENTITIES {
                let chunk = force_separated_chunk(&world, index);
                world.add_entity_silent(from_type(
                    &EntityType::ARMOR_STAND,
                    Vector3::new(f64::from(chunk.x * 16) + 0.5, 100.0, 0.5),
                    &world,
                    uuid::Uuid::new_v4(),
                ));
            }
            world.tick(&server);
            let (entity_count, ticks_until_probe) = {
                let schedule = world
                    .island_schedule
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                (schedule.entity_count, schedule.ticks_until_probe)
            };
            assert_eq!(entity_count, MIN_PARALLEL_ENTITIES);
            assert_eq!(ticks_until_probe, 0, "control tick should run in parallel");

            let owner = from_type(
                &EntityType::BREEZE,
                // Resolve the shooter without letting its tick influence the schedule.
                Vector3::new(-1023.5, 100.0, 0.5),
                &world,
                uuid::Uuid::new_v4(),
            );
            world.add_entity_silent(owner.clone());
            world.set_block_state(
                &BlockPos::new(5, 100, 2),
                Block::STONE.default_state.id,
                BlockFlags::UPDATE_KNOWN_SHAPE,
            );
            let charge = from_type(
                kind,
                Vector3::new(2.5, 100.6, 2.5),
                &world,
                uuid::Uuid::new_v4(),
            );
            charge
                .get_projectile_owner()
                .ok_or("expected a charge owner record")?
                .set_uuid(Some(owner.get_entity().entity_uuid));
            assert!(charge.get_owner_entity().is_some());
            charge
                .get_entity()
                .set_velocity(Vector3::new(3.0, 0.0, 0.0));
            world.add_entity_silent(charge.clone());
            let chunk = force_separated_chunk(&world, MIN_PARALLEL_ENTITIES);
            let observer = Arc::new(ObserveChargeTick {
                entity: Entity::new(
                    world.clone(),
                    Vector3::new(f64::from(chunk.x * 16) + 0.5, 100.0, 0.5),
                    &EntityType::ARMOR_STAND,
                ),
                charge: charge.clone(),
                tick: Mutex::new(None),
            });
            world.add_entity_silent(observer.clone());

            assert!(!charge.get_entity().is_removed());
            let world_thread = thread::current().id();
            world.tick(&server);

            assert_eq!(owner.get_entity().tick_count.load(Relaxed), 0);
            assert!(
                charge.get_entity().is_removed(),
                "the charge must hit the block"
            );
            assert_eq!(
                *observer.tick.lock().unwrap_or_else(PoisonError::into_inner),
                Some((world_thread, true)),
                "the later entity must tick on the world thread after the impact",
            );
            server.stop();
            server.shutdown().await;
        }
        Ok(())
    }

    #[tokio::test]
    async fn riders_tick_once_while_the_others_tick_in_parallel()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let spawn = |kind, index| {
            let chunk = force_separated_chunk(&world, index);
            // The seats of the boat have to be in this chunk too.
            let position = Vector3::new(f64::from(chunk.x * 16) + 8.0, 100.0, 8.0);
            let entity = from_type(kind, position, &world, uuid::Uuid::new_v4());
            world.add_entity_silent(entity.clone());
            entity
        };
        for index in 1..MIN_PARALLEL_ENTITIES {
            spawn(&EntityType::ARMOR_STAND, index);
        }
        // One rider is listed before its vehicle and one after it.
        let first = spawn(&EntityType::ARMOR_STAND, 0);
        let boat = spawn(&EntityType::OAK_BOAT, 0);
        let second = spawn(&EntityType::ARMOR_STAND, 0);
        for rider in [&first, &second] {
            assert!(
                boat.get_entity()
                    .add_passenger(boat.clone(), (*rider).clone())
            );
        }

        world.tick(&server);
        let ticks_until_probe = world
            .island_schedule
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .ticks_until_probe;
        assert_eq!(ticks_until_probe, 0, "riders should not stop the others");
        for entity in [&first, &boat, &second] {
            assert_eq!(entity.get_entity().tick_count.load(Relaxed), 1);
        }
        server.stop();
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test]
    async fn vehicles_in_one_spot_link_a_rider_once() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let world = test_support::world(&folder);
        force_separated_chunk(&world, 0);
        let spawn = |kind| {
            let position = Vector3::new(8.0, 100.0, 8.0);
            let entity = from_type(kind, position, &world, uuid::Uuid::new_v4());
            world.add_entity_silent(entity.clone());
            entity
        };
        let mut entities: Vec<_> = (0..20).map(|_| spawn(&EntityType::MINECART)).collect();
        let rider = spawn(&EntityType::ARMOR_STAND);
        let ridden = entities[0].clone();
        assert!(
            ridden
                .get_entity()
                .add_passenger(ridden.clone(), rider.clone())
        );
        let links = [ridden, rider.clone()].map(|entity| entity.get_entity().entity_id);
        entities.push(rider);

        let tickable: Vec<_> = entities.iter().collect();
        let config = EntityIslandsConfig::default();
        let reports = tickable
            .iter()
            .map(|entity| EntityReach::of(entity.as_ref(), &config))
            .collect();
        let mut reaches = resolve(reports, &config).ok_or("not planned")?;
        include_riders(&world, &tickable, &mut reaches).ok_or("too much work")?;
        for reach in &reaches[..20] {
            assert_eq!(reach.links, links);
        }
        Ok(())
    }

    fn unaudited(entity_type: &'static EntityType, x: f64, range: f64) -> UnauditedReach {
        let reach = TickReach::conservative(&cube(x, 1.0), range, Vec::new());
        UnauditedReach {
            id: 0,
            entity_type,
            strikes: reach.entities,
            reach,
            prey: None,
            alerts_others: true,
        }
    }

    #[test]
    fn hurt_avengers_become_threats_and_alert_their_kind() {
        let avenger = |x: f64, alerts_others: bool| {
            EntityReach::Audited(AuditedReach {
                entity_type: &EntityType::ZOMBIE,
                strikes_back: true,
                alerts_others,
                when_hurt: Some(Box::new(UnauditedReach {
                    alerts_others,
                    prey: Some(TargetMatch::NOBODY),
                    strikes: cube(x, 3.0),
                    ..unaudited(&EntityType::ZOMBIE, x, 32.0)
                })),
                ..audited_reach(x)
            })
        };
        let widened = |alerts_others| {
            // The first is in reach of the attacker, and the second in earshot of the first.
            let reports = vec![
                EntityReach::Unaudited(unaudited(&EntityType::BLAZE, 0.0, 32.0).into()),
                avenger(30.0, alerts_others),
                avenger(60.0, alerts_others),
                avenger(200.0, alerts_others),
                audited(60.0),
            ];
            resolve(reports, &EntityIslandsConfig::default())
                .unwrap_or_default()
                .iter()
                .map(|reach| reach.entity_type.is_none())
                .collect::<Vec<_>>()
        };
        assert_eq!(widened(true), [true, true, true, false, false]);
        assert_eq!(widened(false), [true, true, false, false, false]);
    }

    #[test]
    fn hunters_only_throw_their_prey() -> Result<(), &'static str> {
        let hunter = |prey| {
            EntityReach::Unaudited(Box::new(UnauditedReach {
                prey: Some(prey),
                strikes: cube(0.0, 6.0),
                ..unaudited(&EntityType::WOLF, 0.0, 32.0)
            }))
        };
        let body = |prey, x: f64| {
            let reports = vec![hunter(prey), audited(x)];
            let reaches = resolve(reports, &EntityIslandsConfig::default())
                .ok_or("unexpected serial fallback")?;
            Ok::<_, &'static str>(reaches[1].body.max.x - x)
        };
        let pig = TargetMatch::Type(&EntityType::PIG);
        let thrown = body(pig, 3.0)?;
        assert!(thrown > body(TargetMatch::Type(&EntityType::SHEEP), 3.0)?);
        // Too far away to be hit in this tick.
        assert!(thrown > body(pig, 24.0)?);
        Ok(())
    }

    #[tokio::test]
    async fn packet_observers_use_the_world_entity_tick_gate()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = test_support::server(&folder).await?;
        assert!(!plugins_observe_entity_ticks(&server.plugin_manager, &[]));
        server
            .plugin_manager
            .register_blocking::<PacketSentEvent, _>(
                Arc::new(IgnoreEvent),
                EventPriority::Normal,
                None,
            );
        assert!(plugins_observe_entity_ticks(&server.plugin_manager, &[]));
        server.stop();
        server.shutdown().await;
        Ok(())
    }

    #[test]
    fn block_physics_listener_requires_serial_passive_writes() {
        use crate::plugin::{BoxFuture, EventRwHandler, api::events::EventPriority};
        use std::sync::Arc;

        struct PhysicsHandler;
        impl EventRwHandler<BlockPhysicsEvent> for PhysicsHandler {
            fn handle<'a>(
                &'a self,
                _server: &'a Arc<crate::server::Server>,
                _event: &'a mut BlockPhysicsEvent,
            ) -> BoxFuture<'a, ()> {
                Box::pin(std::future::ready(()))
            }
        }

        let plugins = PluginManager::new(Vec::new());
        assert!(!plugins_observe_passive_block_writes(&plugins));
        plugins.register_blocking::<BlockPhysicsEvent, _>(
            Arc::new(PhysicsHandler),
            EventPriority::Normal,
            None,
        );
        assert!(plugins_observe_passive_block_writes(&plugins));
    }

    #[test]
    fn useless_plans_get_rarer_until_enough_entities_change() {
        fn ticks_until_plan(schedule: &mut Schedule, entity_count: usize) -> usize {
            (1..=MAX_SERIAL_PROBE_INTERVAL as usize)
                .find(|_| schedule.should_plan(entity_count))
                .unwrap_or_default()
        }

        let mut schedule = Schedule::default();
        assert!(!schedule.should_plan(1));
        assert!(schedule.should_plan(64));
        assert!(!schedule.record_plan(64));
        for ticks in [1, 2, 4, 8, 16, 32, 64, 128, 256, 320, 320] {
            assert_eq!(ticks_until_plan(&mut schedule, 65), ticks);
            assert!(!schedule.record_plan(49));
        }
        assert!(schedule.should_plan(75));
        assert!(!schedule.record_plan(75));
        assert_eq!(ticks_until_plan(&mut schedule, 75), 1);
        assert!(schedule.record_plan(55));
        assert!(schedule.should_plan(75));
        assert!(!schedule.should_plan(1));
    }

    #[test]
    fn incremental_grid_queries_match_all_inserted_boxes() -> Result<(), &'static str> {
        let mut grid = Grid::default();
        let mut query = Query::new(128);
        let mut budget = PlanningBudget::default();
        for slot in 0..128 {
            let min = if slot < 32 {
                Vector3::new(
                    f64::from(slot % 8) * 0.5 - 8.0,
                    f64::from(slot % 3) * 16.0,
                    f64::from(slot / 8) * 0.5 - 8.0,
                )
            } else {
                Vector3::new(
                    f64::from(slot % 19) * 4.0 - 36.0,
                    f64::from(slot % 5) * 16.0,
                    f64::from(slot / 19) * 4.0 - 16.0,
                )
            };
            let size = if slot == 0 {
                4.25
            } else if slot < 32 {
                0.25
            } else {
                [0.0, 0.25, 4.0, 4.25, 17.0][slot as usize % 5]
            };
            let mut body = BoundingBox::new(min, min + Vector3::new(size, 2.0, size));
            if slot % 9 == 0 {
                body.min.y = f64::NEG_INFINITY;
                body.max.y = f64::INFINITY;
            }
            grid.insert(slot as usize, body, &mut budget)
                .ok_or("grid budget exhausted")?;
            for area in [body, body.expand(16.0, 0.0, 16.0)] {
                let expected: Vec<_> = grid
                    .boxes
                    .iter()
                    .enumerate()
                    .filter_map(|(slot, body)| overlaps(&area, body).then_some(slot))
                    .collect();
                let mut found = Vec::new();
                grid.for_each_overlapping(&mut query, &area, &mut budget, |slot| found.push(slot))
                    .ok_or("query budget exhausted")?;
                found.sort_unstable();
                assert_eq!(found, expected);
            }
        }
        Ok(())
    }

    #[tokio::test]
    async fn detonating_tnt_preserves_world_tick_order() -> Result<(), Box<dyn std::error::Error>> {
        use crate::entity::{Entity, tnt::TNTEntity};
        use puffkin_nbt::compound::NbtCompound;

        let folder = tempfile::tempdir()?;
        let world = crate::test_support::world(&folder);
        let tnt = TNTEntity::new(
            Entity::new(
                world.clone(),
                Vector3::new(0.0, 64.0, 0.0),
                &EntityType::TNT,
            ),
            TNTEntity::DEFAULT_POWER,
            TNTEntity::DEFAULT_FUSE,
        );
        let config = EntityIslandsConfig::default();
        for fuse in [2, 1, 0] {
            let mut nbt = NbtCompound::new();
            nbt.put_short("fuse", fuse);
            nbt.put_float("explosion_power", 128.0);
            tnt.read_custom_nbt(&nbt);
            let reaches = resolve(vec![EntityReach::of(&tnt, &config)], &config);
            if fuse <= 1 {
                assert!(reaches.is_none());
                continue;
            }
            let reaches = reaches.ok_or("unexpected serial fallback")?;
            let nodes = [
                (tnt.get_entity().entity_id, reaches[0].clone()),
                node(-1, 150.0, 0.0),
                node(-2, 400.0, 0.0),
            ];
            assert_eq!(in_order(&nodes, &[], &[]), []);
        }
        world.level.shutdown().await;
        Ok(())
    }

    fn assert_box(actual: &BoundingBox, expected: &BoundingBox) {
        assert_eq!((actual.min, actual.max), (expected.min, expected.max));
    }

    fn audited(x: f64) -> EntityReach {
        EntityReach::Audited(audited_reach(x))
    }

    fn audited_reach(x: f64) -> AuditedReach {
        AuditedReach {
            id: 1,
            entity_type: &EntityType::PIG,
            bounding_box: cube(x, 1.0),
            motion: (0.25, 0.5),
            entities: 0.0,
            only_pushes: false,
            searches: Vec::new(),
            players: 0.0,
            block_reads: 0.0,
            route: None,
            changes_blocks: false,
            global: false,
            links: Vec::new(),
            watched: Vec::new(),
            strikes_back: false,
            alerts_others: false,
            when_hurt: None,
        }
    }

    #[tokio::test]
    async fn large_contact_scans_request_serial_ticking() -> Result<(), Box<dyn std::error::Error>>
    {
        let folder = tempfile::tempdir()?;
        let world = crate::test_support::world(&folder);
        let mut reach = audited_reach(0.0);
        for motion in [8.0, f64::INFINITY, f64::NAN] {
            reach.motion = (motion, motion);
            reach.global = false;
            reach.scan_contact_blocks(&world);
            assert!(reach.global);
            assert!(
                resolve(
                    vec![EntityReach::Audited(reach.clone())],
                    &EntityIslandsConfig::default()
                )
                .is_none()
            );
        }
        world.level.shutdown().await;
        Ok(())
    }

    #[test]
    fn broad_queries_find_everything_within_the_budget() -> Result<(), &'static str> {
        let mut grid = Grid::default();
        let mut budget = PlanningBudget::default();
        for slot in 0..64 {
            grid.insert(slot, cube((slot % 8) as f64 * 0.5, 0.25), &mut budget)
                .ok_or("insertion refused")?;
        }
        grid.insert(64, cube(900.0, 1.0), &mut budget)
            .ok_or("distant insertion refused")?;
        assert!(grid.refined);
        let mut query = Query::new(65);
        let area = cube(0.0, 1.0).expand(1000.0, 0.0, 1000.0);
        let spent = budget.spent();
        let mut found = Vec::new();
        grid.for_each_overlapping(&mut query, &area, &mut budget, |slot| found.push(slot))
            .ok_or("query refused")?;
        assert_eq!(found, (0..65).collect::<Vec<_>>());
        assert!(budget.spent() - spent < 65, "empty cells must not count");
        budget.remaining = 0;
        assert!(
            grid.for_each_overlapping(&mut query, &area, &mut budget, |_| {})
                .is_none()
        );
        Ok(())
    }

    #[tokio::test]
    async fn unbounded_write_queries_leave_pruning_results_unused()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let world = crate::test_support::world(&folder);
        world.level.loaded_chunks.insert(
            Vector2::new(0, 0),
            puffkin_world::chunk::ChunkData::empty_sync(0, 0),
        );
        let mut reaches = vec![node(0, 1.0, 0.0).1, node(1, 32.0, 0.0).1];
        reaches[0].block_writes = Some(reaches[0].body);
        reaches[1].block_writes = Some(reaches[1].body.expand(f64::INFINITY, 0.0, f64::INFINITY));
        assert!(
            prune_block_writes(
                &world,
                &mut reaches,
                &[BlockWriteCheck::Contact, BlockWriteCheck::Anything],
                &[],
            )
            .is_none()
        );
        assert!(reaches.iter().all(|reach| reach.block_writes.is_some()));
        world.level.shutdown().await;
        Ok(())
    }

    #[test]
    fn only_earlier_pushers_grow_current_turn() -> Result<(), &'static str> {
        let alone = resolve(vec![audited(0.0)], &EntityIslandsConfig::default())
            .ok_or("unexpected serial fallback")?;
        assert_box(&alone[0].body, &cube(0.0, 1.0).expand(0.25, 0.5, 0.25));
        let crowded = resolve(
            vec![audited(0.0), audited(0.0), audited(0.0)],
            &EntityIslandsConfig::default(),
        )
        .ok_or("unexpected serial fallback")?;
        assert_box(&crowded[0].body, &alone[0].body);
        assert!(crowded[1].body.min.x < crowded[0].body.min.x);
        assert!(crowded[2].body.min.x < crowded[1].body.min.x);
        assert!(crowded[2].body.max.x > crowded[1].body.max.x);
        Ok(())
    }

    #[test]
    fn unaudited_neighbours_can_throw_audited_entities_around() -> Result<(), &'static str> {
        let zombie = EntityReach::Unaudited(unaudited(&EntityType::ZOMBIE, 10.0, 10.0).into());
        let reaches = resolve(
            vec![audited(0.0), zombie, audited(40.0)],
            &EntityIslandsConfig::default(),
        )
        .ok_or("unexpected serial fallback")?;
        // The zombie can both hit and push it.
        let thrown = EntityIslandsConfig::default().knockback_reach + PUSH_SPEED;
        assert_box(
            &reaches[0].body,
            &cube(0.0, 1.0).expand(0.25 + thrown, 0.5 + thrown, 0.25 + thrown),
        );
        assert!(reaches[0].block_writes.is_some());
        assert_box(&reaches[2].body, &cube(40.0, 1.0).expand(0.25, 0.5, 0.25));
        Ok(())
    }

    #[tokio::test]
    async fn only_placed_blocks_keep_contact_writes() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let world = crate::test_support::world(&folder);
        for x in 0..=4 {
            world.level.loaded_chunks.insert(
                Vector2::new(x, 0),
                puffkin_world::chunk::ChunkData::empty_sync(x, 0),
            );
        }
        // Everybody writes where the one before is.
        let mut reaches: Vec<_> = [10.0, 20.0, 30.0, 40.0, 50.0]
            .into_iter()
            .map(|x| {
                let mut reach = node(0, x, 0.0).1;
                reach.block_writes = Some(cube(x - 10.0, 1.0));
                reach
            })
            .collect();
        let (body, reads) = (reaches[1].body, reaches[1].block_reads);
        prune_block_writes(
            &world,
            &mut reaches,
            &[
                BlockWriteCheck::Contact,
                BlockWriteCheck::Contact,
                BlockWriteCheck::NoContactBlocks,
                BlockWriteCheck::Contact,
                BlockWriteCheck::Anything,
            ],
            &[],
        )
        .ok_or("unexpected pruning budget exhaustion")?;
        let writes: Vec<_> = reaches
            .iter()
            .map(|reach| reach.block_writes.is_some())
            .collect();
        assert_eq!(writes, [false, false, true, true, true]);
        assert_box(&reaches[1].body, &body);
        assert_box(&reaches[1].block_reads, &reads);
        world.level.shutdown().await;
        Ok(())
    }

    #[tokio::test]
    async fn final_contact_region_keeps_hazards_and_missing_chunks_conservative()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let world = crate::test_support::world(&folder);
        let chunk = puffkin_world::chunk::ChunkData::empty_sync(0, 0);
        world
            .level
            .loaded_chunks
            .insert(Vector2::new(0, 0), chunk.clone());
        let mut reach = node(0, 10.0, 0.0).1;
        reach.body = BoundingBox::new(Vector3::new(10.0, 64.0, 1.0), Vector3::new(18.0, 65.0, 2.0));
        reach.block_writes = Some(reach.body.expand(
            BLOCK_UPDATE_REACH,
            BLOCK_UPDATE_REACH,
            BLOCK_UPDATE_REACH,
        ));
        let original = reach.clone();
        prune_block_writes(
            &world,
            std::slice::from_mut(&mut reach),
            &[BlockWriteCheck::Contact],
            &[],
        )
        .ok_or("unexpected pruning budget exhaustion")?;
        assert!(reach.block_writes.is_some());
        let neighbor = puffkin_world::chunk::ChunkData::empty_sync(1, 0);
        world
            .level
            .loaded_chunks
            .insert(Vector2::new(1, 0), neighbor.clone());
        neighbor.set_block_absolute_y(1, 63, 1, Block::STONE_PRESSURE_PLATE.default_state.id);
        prune_block_writes(
            &world,
            std::slice::from_mut(&mut reach),
            &[BlockWriteCheck::Contact],
            &[],
        )
        .ok_or("unexpected pruning budget exhaustion")?;
        assert!(reach.block_writes.is_some());
        neighbor.set_block_absolute_y(1, 63, 1, Block::AIR.default_state.id);
        prune_block_writes(
            &world,
            std::slice::from_mut(&mut reach),
            &[BlockWriteCheck::Contact],
            &[],
        )
        .ok_or("unexpected pruning budget exhaustion")?;
        assert!(reach.block_writes.is_none());
        assert_box(&reach.body, &original.body);
        world.level.shutdown().await;
        Ok(())
    }

    #[tokio::test]
    async fn chest_cart_writes_only_bridge_elevated_readers_when_a_contact_block_is_near()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::entity::Entity;
        use crate::entity::vehicle::minecart::{AbstractMinecart, MinecartType};

        let folder = tempfile::tempdir()?;
        let world = crate::test_support::world(&folder);
        let chunk = puffkin_world::chunk::ChunkData::empty_sync(0, 0);
        // The cart's contact area is its whole body, which spans the neighbouring chunks.
        for x in -1..=1 {
            for z in -1..=1 {
                let neighbour = if x == 0 && z == 0 {
                    chunk.clone()
                } else {
                    puffkin_world::chunk::ChunkData::empty_sync(x, z)
                };
                world
                    .level
                    .loaded_chunks
                    .insert(Vector2::new(x, z), neighbour);
            }
        }
        let pos = BlockPos::new(8, 40, 8);
        let cart = AbstractMinecart::new(
            world.clone(),
            Vector3::new(8.5, 40.0, 8.5),
            MinecartType::Chest,
        );
        let config = EntityIslandsConfig::default();
        let custom = Entity::new(
            world.clone(),
            cart.get_entity().pos.load(),
            &EntityType::CHEST_MINECART,
        );
        assert!(matches!(
            EntityReach::of(&custom, &config).block_write_check(&custom),
            BlockWriteCheck::Anything
        ));
        let report = EntityReach::of(&cart, &config);
        assert!(matches!(report, EntityReach::Unaudited(_)));
        let check = report.block_write_check(&cart);
        let mut reader = node(1, 8.0, 0.0).1;
        reader.body =
            BoundingBox::new(Vector3::new(8.0, 200.0, 8.0), Vector3::new(9.0, 201.0, 9.0));
        reader.entities = reader.body;
        reader.players = reader.body;
        reader.block_reads = reader.body;
        reader.block_reads.min.y = f64::NEG_INFINITY;
        reader.block_reads.max.y = f64::INFINITY;
        let mut original = resolve(vec![report], &config).ok_or("unexpected serial fallback")?;
        original.push(reader);
        let waiting = |reaches: &[TickReach]| {
            let nodes: Vec<_> = reaches
                .iter()
                .cloned()
                .enumerate()
                .map(|(id, reach)| (id as i32, reach))
                .collect();
            in_order(&nodes, &[], &[])
        };
        assert_eq!(waiting(&original), [(0, 1)]);
        let prune = |reaches: &mut [TickReach]| {
            prune_block_writes(&world, reaches, &[check, BlockWriteCheck::Anything], &[])
                .ok_or("unexpected pruning budget exhaustion")
        };
        let mut reaches = original.clone();
        prune(&mut reaches)?;
        assert_eq!(waiting(&reaches), []);
        assert_box(&reaches[0].body, &original[0].body);
        assert_box(&reaches[0].entities, &original[0].entities);
        assert_box(&reaches[0].block_reads, &original[0].block_reads);

        chunk.set_block_absolute_y(8, 39, 8, Block::DETECTOR_RAIL.default_state.id);
        let mut reaches = original.clone();
        prune(&mut reaches)?;
        assert_eq!(waiting(&reaches), [(0, 1)]);

        chunk.set_block_absolute_y(8, 39, 8, Block::AIR.default_state.id);
        let mut reaches = original.clone();
        let mut writer = node(2, 100.0, 0.0).1;
        writer.block_writes = Some(BoundingBox::from_block(&pos.down()));
        reaches.push(writer);
        prune_block_writes(
            &world,
            &mut reaches,
            &[check, BlockWriteCheck::Anything, BlockWriteCheck::Anything],
            &[],
        )
        .ok_or("unexpected pruning budget exhaustion")?;
        assert!(reaches[0].block_writes.is_some());

        world.level.loaded_chunks.remove(&Vector2::new(0, 0));
        let mut reaches = original;
        prune(&mut reaches)?;
        assert!(reaches[0].block_writes.is_some());
        world.level.shutdown().await;
        Ok(())
    }
}
