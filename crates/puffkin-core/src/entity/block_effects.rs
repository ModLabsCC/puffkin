//! What the blocks on an entity's way do to it (vanilla `Entity.applyEffectsFromBlocks`).

use crate::block::common::fire;
use std::{
    cell::OnceCell,
    mem::take,
    sync::{Arc, atomic::Ordering::Relaxed},
};

use puffkin_data::{
    Block, BlockState,
    fluid::Fluid,
    tag::{self, Taggable},
};
use puffkin_util::math::{
    block_traversal::{axis_step_order, for_each_block_intersected_between},
    boundingbox::BoundingBox,
    position::BlockPos,
    vector3::Vector3,
};
use rustc_hash::FxHashSet;

use super::{Entity, EntityBase};
use crate::{
    server::Server,
    world::{World, surroundings::BlocksInBox},
};

/// How many moves of one tick are remembered. Older ones are joined.
const MAX_MOVEMENTS_PER_TICK: usize = 100;
/// How many steps of a move are checked before only its end counts.
const MAX_MOVEMENT_STEPS: i32 = 16;
/// Above this squared distance the entity still moved after its last recorded move.
const UNRECORDED_MOVEMENT_SQUARED: f64 = 9.999_999_4e-11f32 as f64;
/// How far a box is shrunk, so touching a block's side is not inside it.
const INSIDE_MARGIN: f64 = 1.0e-5f32 as f64;
/// A longer move counts as passing through every block on its way.
const FAR_MOVEMENT_SQUARED: f64 = 0.999_990_000_000_252_6 * 0.999_990_000_000_252_6;

/// One move of an entity (vanilla `Entity.Movement`).
#[derive(Clone, Copy, Debug)]
pub struct Movement {
    from: Vector3<f64>,
    to: Vector3<f64>,
    /// The requested move, if its axes were resolved one after the other.
    requested: Option<Vector3<f64>>,
}

impl Movement {
    const fn direct(from: Vector3<f64>, to: Vector3<f64>) -> Self {
        Self {
            from,
            to,
            requested: None,
        }
    }
}

/// The moves of the current tick and the ones whose blocks were last checked.
#[derive(Default)]
pub struct RecordedMovements {
    this_tick: Vec<Movement>,
    last: Vec<Movement>,
}

/// Effects of blocks that are applied in this order within a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InsideBlockEffectType {
    Freeze,
    ClearFreeze,
    FireIgnite,
    LavaIgnite,
    Extinguish,
}

impl InsideBlockEffectType {
    const APPLY_ORDER: [Self; 5] = [
        Self::Freeze,
        Self::ClearFreeze,
        Self::FireIgnite,
        Self::LavaIgnite,
        Self::Extinguish,
    ];

    fn apply(self, caller: &dyn EntityBase) {
        let entity = caller.get_entity();
        match self {
            Self::Freeze => {
                entity.is_in_powder_snow.store(true, Relaxed);
                entity.freeze_for_ticks(caller, 1);
            }
            Self::ClearFreeze => entity.set_frozen_ticks(0),
            Self::FireIgnite => fire::fire_ignite(caller),
            Self::LavaIgnite => caller.set_on_fire_for(15.0),
            Self::Extinguish => entity.extinguish(),
        }
    }
}

type EntityEffect = Box<dyn FnOnce(&dyn EntityBase)>;

enum CollectedEffect {
    Type(InsideBlockEffectType),
    Run(EntityEffect),
}

/// Collects what the blocks on the way do and applies it at the end, step by step (vanilla
/// `InsideBlockEffectApplier.StepBasedCollector`).
#[derive(Default)]
pub struct InsideBlockEffects {
    in_step: [bool; InsideBlockEffectType::APPLY_ORDER.len()],
    before: [Vec<EntityEffect>; InsideBlockEffectType::APPLY_ORDER.len()],
    after: [Vec<EntityEffect>; InsideBlockEffectType::APPLY_ORDER.len()],
    collected: Vec<CollectedEffect>,
    last_step: Option<i32>,
    /// Whether the last block does nothing to entities inside it.
    ignored: bool,
}

impl InsideBlockEffects {
    /// The block does nothing to entities inside it.
    pub const fn ignore(&mut self) {
        self.ignored = true;
    }

    /// Runs the reaction of a block. Returns whether it has one.
    pub(crate) fn collect(&mut self, react: impl FnOnce(&mut Self)) -> bool {
        self.ignored = false;
        react(self);
        !self.ignored
    }

    pub const fn apply(&mut self, effect: InsideBlockEffectType) {
        self.in_step[effect as usize] = true;
    }

    pub fn run_before(
        &mut self,
        effect: InsideBlockEffectType,
        run: impl FnOnce(&dyn EntityBase) + 'static,
    ) {
        self.before[effect as usize].push(Box::new(run));
    }

    pub fn run_after(
        &mut self,
        effect: InsideBlockEffectType,
        run: impl FnOnce(&dyn EntityBase) + 'static,
    ) {
        self.after[effect as usize].push(Box::new(run));
    }

    fn advance_step(&mut self, step: i32) {
        if self.last_step != Some(step) {
            self.last_step = Some(step);
            self.finish_step();
        }
    }

    fn finish_step(&mut self) {
        for effect in InsideBlockEffectType::APPLY_ORDER {
            let index = effect as usize;
            let before = take(&mut self.before[index]);
            self.collected
                .extend(before.into_iter().map(CollectedEffect::Run));
            if take(&mut self.in_step[index]) {
                self.collected.push(CollectedEffect::Type(effect));
            }
            let after = take(&mut self.after[index]);
            self.collected
                .extend(after.into_iter().map(CollectedEffect::Run));
        }
    }

    fn apply_to(mut self, entity: &dyn EntityBase) {
        self.finish_step();
        for effect in self.collected {
            if !is_alive(entity) {
                break;
            }
            match effect {
                CollectedEffect::Type(effect) => effect.apply(entity),
                CollectedEffect::Run(run) => run(entity),
            }
        }
    }
}

pub(super) fn is_alive(entity: &dyn EntityBase) -> bool {
    entity.get_living_entity().map_or_else(
        || entity.get_entity().is_alive(),
        super::living::LivingEntity::is_alive,
    )
}

/// The check of the blocks on an entity's way.
struct InsideBlockWalk<'a> {
    entity: &'a Entity,
    caller: &'a dyn EntityBase,
    world: &'a Arc<World>,
    server: OnceCell<Option<Arc<Server>>>,
    /// The blocks on the way, until the reaction of one could have changed them.
    blocks: Option<BlocksInBox<'a>>,
    /// The entity's box as if it stood at the origin.
    box_at_origin: BoundingBox,
    visited: FxHashSet<BlockPos>,
    effects: InsideBlockEffects,
    /// Whether a block or fluid had a reaction.
    reacted: bool,
}

impl InsideBlockWalk<'_> {
    /// Checks the blocks from one position to another. Returns the number of steps.
    fn check(&mut self, from: Vector3<f64>, to: Vector3<f64>, max_steps: i32) -> i32 {
        let box_at_target = self.box_at_origin.shift(to).contract_all(INSIDE_MARGIN);
        let mut last_step = 0;
        for_each_block_intersected_between(from, to, &box_at_target, |pos, step| {
            if step >= max_steps || !is_alive(self.caller) {
                return false;
            }
            last_step = step;
            self.visit(pos, step, from, to, &box_at_target);
            true
        });
        last_step + 1
    }

    fn visit(
        &mut self,
        pos: BlockPos,
        step: i32,
        from: Vector3<f64>,
        to: Vector3<f64>,
        box_at_target: &BoundingBox,
    ) {
        let state_id = self.blocks.as_ref().map_or_else(
            || self.world.get_block_state_id(&pos),
            |blocks| blocks.get(&pos),
        );
        let (block, state) = BlockState::from_id_with_block(state_id);
        if state.is_air() {
            return;
        }
        let registry = &self.world.block_registry;
        let shape =
            registry.get_inside_collision_shape(block, self.world, state, &pos, self.caller);
        let touches = |shape: &BoundingBox| {
            self.box_at_origin
                .shift(from)
                .collided_along_vector(to - from, shape)
        };
        let shape_in_world = shape.at_pos(pos);
        let inside_block = shape == BoundingBox::full_block() || touches(&shape_in_world);
        let (fluid, fluid_state) = Fluid::fluid_state_of(state.id);
        let inside_fluid = fluid.id != Fluid::EMPTY.id && {
            let height = self.world.get_fluid_height(&pos, fluid, &fluid_state);
            let mut fluid_box = BoundingBox::from_block(&pos);
            fluid_box.max.y = fluid_box.min.y + f64::from(height);
            touches(&fluid_box)
        };
        if !(inside_block || inside_fluid) || !self.visited.insert(pos) {
            return;
        }

        if inside_block {
            let is_precise = from.squared_distance_to_vec(&to) > FAR_MOVEMENT_SQUARED
                || box_at_target.intersects(&BoundingBox::from_block(&pos));
            self.effects.advance_step(step);
            let server = self.server.get_or_init(|| self.world.server.upgrade());
            if let Some(server) = server {
                self.reacted |= registry.on_entity_collision(
                    block,
                    self.world,
                    self.caller,
                    &pos,
                    state,
                    server,
                    &mut self.effects,
                    is_precise,
                );
            }
            self.caller
                .on_inside_block(block, state, &|| passes_through(&shape_in_world, from, to));
            self.blocks = None;
        }
        if inside_fluid {
            self.reacted = true;
            self.effects.advance_step(step);
            if fluid.matches_type(&Fluid::WATER) {
                self.entity.touched_water_while_moving.store(true, Relaxed);
            }
            registry.on_entity_collision_fluid(fluid, &mut self.effects);
        }
    }
}

/// The lowest and the highest corner of the blocks that a box touches on these moves, which are
/// all that [`InsideBlockWalk::check`] visits.
fn blocks_on_the_way(
    box_at_origin: &BoundingBox,
    movements: &[Movement],
) -> Option<(BlockPos, BlockPos)> {
    // The box is shrunk by as much as the walk can look past it, unless that turns it inside out.
    let size = box_at_origin.max - box_at_origin.min;
    let is_thin = size.x.min(size.y).min(size.z) < 2.0 * INSIDE_MARGIN;
    let margin = if is_thin { 2.0 * INSIDE_MARGIN } else { 0.0 };
    let box_at_origin = box_at_origin.contract_all(-margin);
    let way = movements
        .iter()
        .map(|movement| {
            let (from, to) = (movement.from, movement.to);
            box_at_origin.shift(from).minmax(&box_at_origin.shift(to))
        })
        .reduce(|way, bounds| way.minmax(&bounds))?;
    Some((
        BlockPos::floored_v(way.min),
        BlockPos(BlockPos::ceiled_v(way.max).0.sub_raw(1, 1, 1)),
    ))
}

/// Whether the segment passes through `shape` (vanilla `VoxelShape.clip`).
#[must_use]
pub fn passes_through(shape: &BoundingBox, from: Vector3<f64>, to: Vector3<f64>) -> bool {
    let travel = to - from;
    travel.length_squared() >= 1.0e-7
        && (shape.contains(from + travel * 0.001) || shape.clip(from, to).is_some())
}

impl Entity {
    /// Vanilla `Entity.onInsideBlock`.
    pub(super) fn reset_fall_distance_inside(
        &self,
        block: &Block,
        center_inside: &dyn Fn() -> bool,
    ) {
        if block.has_tag(&tag::Block::MINECRAFT_FALL_DAMAGE_RESETTING) && center_inside() {
            self.fall_distance.store(0.0);
        }
    }

    /// Remembers a move from the current position for [`Self::apply_effects_from_blocks`].
    /// `requested` is the move before collisions.
    pub fn record_movement(&self, movement: Vector3<f64>, requested: Vector3<f64>) {
        const MIN_MOVEMENT_SQUARED: f64 = 1.0e-7;
        let length = movement.length_squared();
        if length <= MIN_MOVEMENT_SQUARED
            && requested.length_squared() - length >= MIN_MOVEMENT_SQUARED
        {
            return;
        }
        let from = self.pos.load();
        let movements = &mut self.lock_movements().this_tick;
        if movements.len() >= MAX_MOVEMENTS_PER_TICK {
            let first = movements.remove(0);
            movements[0] = Movement::direct(first.from, movements[0].to);
        }
        movements.push(Movement {
            from,
            to: from + movement,
            requested: Some(requested),
        });
    }

    /// Forgets the last move, whose blocks were already checked or which was undone.
    pub fn remove_latest_movement_recording(&self) {
        self.lock_movements().this_tick.pop();
    }

    /// Forgets the moves of this tick, for an entity that was put somewhere else: the blocks on
    /// the way there do not count.
    pub fn forget_movement(&self) {
        self.last_pos.store(self.pos.load());
        self.clear_movement_this_tick();
    }

    pub fn clear_movement_this_tick(&self) {
        self.lock_movements().this_tick.clear();
    }

    fn lock_movements(&self) -> std::sync::MutexGuard<'_, RecordedMovements> {
        self.movements
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Applies the effects of every block the entity passed through this tick. Returns whether
    /// one of them, or the block below, reacted.
    pub fn apply_effects_from_blocks(&self, caller: &dyn EntityBase) -> bool {
        let position = self.pos.load();
        {
            let mut recorded = self.lock_movements();
            let RecordedMovements { this_tick, last } = &mut *recorded;
            std::mem::swap(this_tick, last);
            this_tick.clear();
            let reached = last.last().map(|movement| movement.to);
            if reached.is_none_or(|reached| {
                reached.squared_distance_to_vec(&position) > UNRECORDED_MOVEMENT_SQUARED
            }) {
                let from = reached.unwrap_or_else(|| self.last_pos.load());
                last.push(Movement::direct(from, position));
            }
        };
        self.apply_effects_from_blocks_for_last_movements(caller)
    }

    /// Applies the effects of the blocks from the last check again, for a resting entity.
    pub fn apply_effects_from_blocks_for_last_movements(&self, caller: &dyn EntityBase) -> bool {
        let movements = std::mem::take(&mut self.lock_movements().last);
        let reacted = self.apply_effects_of_blocks_along(caller, &movements, true);
        self.lock_movements().last = movements;
        reacted
    }

    /// Applies the effects of the blocks on a straight way.
    pub fn apply_effects_from_blocks_between(
        &self,
        caller: &dyn EntityBase,
        from: Vector3<f64>,
        to: Vector3<f64>,
        accumulate_fall_distance: bool,
    ) {
        self.apply_effects_of_blocks_along(
            caller,
            &[Movement::direct(from, to)],
            accumulate_fall_distance,
        );
    }

    fn apply_effects_of_blocks_along(
        &self,
        caller: &dyn EntityBase,
        movements: &[Movement],
        accumulate_fall_distance: bool,
    ) -> bool {
        if !caller.is_affected_by_blocks() {
            return true;
        }
        let world = self.world.load();
        let on_pos = self.get_on_pos_legacy();
        let (on_block, on_state) = world.get_block_and_state(&on_pos);
        let mut reacted = self.on_ground.load(Relaxed)
            && world
                .block_registry
                .on_entity_step(on_block, &world, caller, &on_pos, on_state);

        let was_on_fire = caller.is_on_fire();
        let was_freezing = self.get_frozen_ticks() > 0;
        let previous_fire_ticks = self.fire_ticks.load(Relaxed);
        let box_at_origin = self.bounding_box.load().shift(self.pos.load() * -1.0);
        if let Some((min, max)) = blocks_on_the_way(&box_at_origin, movements) {
            let blocks = world.read_box(min, max);
            if !blocks.is_air() {
                let inside =
                    self.check_inside_blocks(caller, &world, box_at_origin, blocks, movements);
                reacted |= inside.reacted;
                inside.effects.apply_to(caller);
            }
        }

        if accumulate_fall_distance && !caller.is_client_authoritative() {
            let fallen = movements
                .iter()
                .map(|movement| movement.to.y - movement.from.y)
                .sum();
            let on_ground = self.on_ground.load(Relaxed);
            self.update_fall_distance_and_check_fall_damage(
                caller, fallen, on_ground, on_state, &on_pos,
            );
        }

        if self.is_in_rain() {
            self.extinguish();
        }
        let is_on_fire = caller.is_on_fire();
        if was_on_fire && !is_on_fire || was_freezing && self.get_frozen_ticks() == 0 {
            caller.play_extinguished_sound();
        }
        let ignited = self.fire_ticks.load(Relaxed) > previous_fire_ticks;
        if !is_on_fire && !ignited {
            self.fire_ticks.store(-caller.fire_immune_ticks(), Relaxed);
        }
        reacted
    }

    /// Vanilla `Entity.checkInsideBlocks`.
    fn check_inside_blocks<'a>(
        &'a self,
        caller: &'a dyn EntityBase,
        world: &'a Arc<World>,
        box_at_origin: BoundingBox,
        blocks: BlocksInBox<'a>,
        movements: &[Movement],
    ) -> InsideBlockWalk<'a> {
        let mut walk = InsideBlockWalk {
            entity: self,
            caller,
            world,
            server: OnceCell::new(),
            blocks: Some(blocks),
            box_at_origin,
            visited: FxHashSet::default(),
            effects: InsideBlockEffects::default(),
            reacted: false,
        };
        for movement in movements {
            let travel = movement.to - movement.from;
            let mut steps_left = MAX_MOVEMENT_STEPS;
            if let Some(requested) = movement.requested
                && travel.length_squared() > 0.0
            {
                let mut from = movement.from;
                for axis in axis_step_order(requested) {
                    let distance = travel.get_axis(axis);
                    if distance != 0.0 {
                        let mut to = from;
                        to.set_axis(axis, from.get_axis(axis) + distance);
                        steps_left -= walk.check(from, to, steps_left);
                        from = to;
                    }
                }
            } else {
                steps_left -= walk.check(movement.from, movement.to, MAX_MOVEMENT_STEPS);
            }
            if steps_left <= 0 {
                walk.check(movement.to, movement.to, 1);
            }
        }
        walk
    }

    /// Vanilla `updateFallDistanceAndCheckFallDamage`.
    pub fn update_fall_distance_and_check_fall_damage(
        &self,
        caller: &dyn EntityBase,
        movement_y: f64,
        on_ground: bool,
        on_state: &'static BlockState,
        on_pos: &BlockPos,
    ) {
        let mut fall_distance = self.fall_distance.load();
        if movement_y < 0.0 {
            fall_distance -= movement_y;
        }
        self.fall_distance
            .store(fall_distance * self.fluid_fall_distance_multiplier());
        caller.check_fall_damage(caller, on_ground, on_state, on_pos);
    }

    /// Vanilla `EntityFluidInteraction.getFallDistanceMultiplier`.
    fn fluid_fall_distance_multiplier(&self) -> f64 {
        const LAVA_FALL_DISTANCE_MULTIPLIER: f64 = 0.5;
        if self.touched_water_while_moving.load(Relaxed) || self.water_height.load() > 0.0 {
            0.0
        } else if self.lava_height.load() > 0.0 {
            LAVA_FALL_DISTANCE_MULTIPLIER
        } else {
            1.0
        }
    }
}

#[cfg(test)]
mod tests {
    use puffkin_util::random::{RandomImpl, legacy_rand::LegacyRand};

    use super::*;

    /// An entity skips the blocks on its way if they are air, so there must be no others.
    #[test]
    fn a_move_touches_no_other_blocks_than_those_on_the_way() {
        const SIZES: [(f32, f32); 6] = [
            (0.0, 0.0),
            (0.25, 0.25),
            (0.98, 0.98),
            (0.6, 1.8),
            (1.0, 1.0),
            (4.0, 4.0),
        ];
        let mut random = LegacyRand::from_seed(1);
        let mut touched = 0;
        for round in 0..60_000 {
            let (width, height) = SIZES[round % SIZES.len()];
            let (half, height) = (f64::from(width) / 2.0, f64::from(height));
            let origin = if round % 4 == 0 { 29_999_000.0 } else { 0.0 };
            // Boxes that touch the sides of blocks are where rounding would matter.
            let mut side = |size: f64| {
                let block = origin + f64::from(random.next_bounded_i32(5) - 2);
                match random.next_bounded_i32(6) {
                    0 => block,
                    1 => block + size,
                    2 => block - size,
                    3 => block + size + INSIDE_MARGIN,
                    4 => block - size - INSIDE_MARGIN,
                    _ => block + random.next_f64(),
                }
            };
            let from = Vector3::new(side(half), side(height), side(half));
            let to = Vector3::new(side(half), side(height), side(half));
            let box_at_origin = BoundingBox::new(
                Vector3::new(-half, 0.0, -half),
                Vector3::new(half, height, half),
            );
            let movement = Movement::direct(from, to);
            let (min, max) = blocks_on_the_way(&box_at_origin, &[movement]).unwrap();
            let box_at_target = box_at_origin.shift(to).contract_all(INSIDE_MARGIN);
            for_each_block_intersected_between(from, to, &box_at_target, |pos, _| {
                let is_on_the_way = (min.0.x..=max.0.x).contains(&pos.0.x)
                    && (min.0.y..=max.0.y).contains(&pos.0.y)
                    && (min.0.z..=max.0.z).contains(&pos.0.z);
                assert!(
                    is_on_the_way,
                    "{pos:?} from {from:?} to {to:?}, {width} wide"
                );
                touched += 1;
                true
            });
        }
        assert!(touched > 100_000);
    }
}
