use puffkin_util::random::RandomSource;

use crate::entity::EntityBase;
use crate::entity::ai::target_predicate::TargetPredicate;

use super::memory::{MemoryModuleId, types};
use super::{BrainTick, VisibilityContext};

pub const DEFAULT_SCAN_RATE: i32 = 20;
/// How far away brains look for items, no matter how far the mob follows somebody.
pub const ITEM_SEARCH_RANGE: f64 = 32.0;

pub trait Sensor: Send + Sync {
    fn requires(&self) -> &'static [MemoryModuleId];
    fn do_tick(&mut self, tick: &mut BrainTick<'_>);
}

/// A kind of sensor. The constants for all of them are in `puffkin-mobs`.
#[derive(Clone, Copy, Debug)]
pub struct SensorType {
    pub name: &'static str,
    pub scan_rate: i32,
    pub create: fn() -> Box<dyn Sensor>,
}

impl SensorType {
    #[must_use]
    pub const fn new(name: &'static str, create: fn() -> Box<dyn Sensor>) -> Self {
        Self::with_scan_rate(name, DEFAULT_SCAN_RATE, create)
    }

    #[must_use]
    pub const fn with_scan_rate(
        name: &'static str,
        scan_rate: i32,
        create: fn() -> Box<dyn Sensor>,
    ) -> Self {
        Self {
            name,
            scan_rate,
            create,
        }
    }
}

pub struct SensorEntry {
    ty: SensorType,
    sensor: Box<dyn Sensor>,
    scan_rate: i32,
    time_to_tick: i64,
}

impl SensorEntry {
    pub fn new(ty: SensorType, random: &RandomSource) -> Self {
        let scan_rate = ty.scan_rate;
        Self {
            ty,
            sensor: (ty.create)(),
            scan_rate,
            time_to_tick: i64::from(random.next_bounded_i32(scan_rate)),
        }
    }

    #[must_use]
    pub const fn sensor_type(&self) -> SensorType {
        self.ty
    }

    #[must_use]
    pub fn requires(&self) -> &'static [MemoryModuleId] {
        self.sensor.requires()
    }

    pub fn tick(&mut self, tick: &mut BrainTick<'_>) {
        self.time_to_tick -= 1;
        if self.time_to_tick <= 0 {
            self.time_to_tick = i64::from(self.scan_rate);
            self.sensor.do_tick(tick);
        }
    }
}

pub fn is_living_alive(entity: &dyn EntityBase) -> bool {
    entity
        .get_living_entity()
        .is_some_and(|living| living.entity.is_alive() && !living.is_dead_or_dying())
}

fn is_current_attack_target(ctx: &VisibilityContext<'_>, target: &dyn EntityBase) -> bool {
    ctx.state
        .get(types::ATTACK_TARGET)
        .is_some_and(|current| current.get_entity().entity_id == target.get_entity().entity_id)
}

// Vanilla's `ignoreInvisibilityTesting` drops the visibility-percent range scaling, which is
// `use_distance_scaling_factor` here, not the line of sight check.
fn targeting_predicate(
    ctx: &VisibilityContext<'_>,
    target: &dyn EntityBase,
    attackable: bool,
) -> TargetPredicate {
    let predicate = if attackable {
        TargetPredicate::create_attackable()
    } else {
        TargetPredicate::create_non_attackable()
    }
    .set_base_max_distance(ctx.follow_range);
    if is_current_attack_target(ctx, target) {
        predicate.ignore_distance_scaling_factor()
    } else {
        predicate
    }
}

#[must_use]
pub fn is_entity_targetable(ctx: &VisibilityContext<'_>, target: &dyn EntityBase) -> bool {
    targeting_predicate(ctx, target, false).test(ctx.world, Some(ctx.mob), target)
}

#[must_use]
pub fn is_entity_attackable(ctx: &VisibilityContext<'_>, target: &dyn EntityBase) -> bool {
    targeting_predicate(ctx, target, true).test_with_alliance(
        ctx.world,
        Some(ctx.mob),
        target,
        |tester, target| is_allied(ctx, tester, target),
    )
}

fn is_allied(
    ctx: &VisibilityContext<'_>,
    tester: &dyn EntityBase,
    target: &dyn EntityBase,
) -> bool {
    tester.get_entity().entity_id == target.get_entity().entity_id
        || ctx
            .mob
            .mob_considers_entity_as_ally(target, Some(ctx.state))
            .unwrap_or_else(|| tester.considers_entity_as_ally(target))
        || target.considers_entity_as_ally(tester)
}

#[must_use]
pub fn is_entity_attackable_ignoring_line_of_sight(
    ctx: &VisibilityContext<'_>,
    target: &dyn EntityBase,
) -> bool {
    targeting_predicate(ctx, target, true)
        .ignore_visibility()
        .test_with_alliance(ctx.world, Some(ctx.mob), target, |tester, target| {
            is_allied(ctx, tester, target)
        })
}

pub fn remember_positives<T>(
    invocations: i32,
    predicate: impl Fn(&T) -> bool,
) -> impl FnMut(&T) -> bool {
    let mut positives_left = 0;
    move |value| {
        if predicate(value) {
            positives_left = invocations;
            true
        } else {
            positives_left -= 1;
            positives_left >= 0
        }
    }
}
