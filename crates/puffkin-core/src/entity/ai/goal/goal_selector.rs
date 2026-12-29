use crate::entity::ai::goal::{
    Controls, Goal, GoalReach, IdleReach, MobState, PrioritizedGoal, StartRoll,
};
use crate::entity::mob::Mob;
use crossbeam::atomic::AtomicCell;
use std::any::TypeId;
use std::ops::Deref;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, TryLockError};

#[derive(Clone, Copy, PartialEq, Eq)]
enum BorrowKind {
    Callback,
    Reach,
}

struct GoalSlot {
    value: Option<PrioritizedGoal>,
    borrowed: Option<BorrowKind>,
    /// Threads that wait for the goal to come back.
    waiting: u32,
}

/// Mark of the goals that found no free one. It stays set.
const SHARED_MARK: u64 = 1 << 63;

struct RegisteredGoal {
    /// Bit in [`GoalSelector::running`].
    mark: u64,
    type_id: TypeId,
    priority: u8,
    registered: AtomicBool,
    running: AtomicBool,
    controls: AtomicCell<Controls>,
    goal: Mutex<GoalSlot>,
    available: Condvar,
}

struct BorrowedGoal<'a> {
    entry: &'a RegisteredGoal,
    value: Option<PrioritizedGoal>,
}

impl Drop for BorrowedGoal<'_> {
    fn drop(&mut self) {
        let mut slot = self
            .entry
            .goal
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        slot.value = self.value.take();
        slot.borrowed = None;
        // On Linux this is a system call even if nobody waits, and every goal comes by here
        // several times per tick.
        if slot.waiting > 0 {
            self.entry.available.notify_all();
        }
    }
}

impl RegisteredGoal {
    fn is_running(&self) -> bool {
        self.registered.load(Relaxed) && self.running.load(Relaxed)
    }

    fn wait_until_available<'a>(
        &self,
        mut slot: MutexGuard<'a, GoalSlot>,
    ) -> MutexGuard<'a, GoalSlot> {
        slot.waiting += 1;
        slot = self
            .available
            .wait(slot)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        slot.waiting -= 1;
        slot
    }

    fn borrow(&self, kind: BorrowKind) -> Option<BorrowedGoal<'_>> {
        let mut slot = if kind == BorrowKind::Reach {
            match self.goal.try_lock() {
                Ok(slot) => slot,
                Err(TryLockError::Poisoned(error)) => error.into_inner(),
                Err(TryLockError::WouldBlock) => return None,
            }
        } else {
            self.goal
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        };
        while slot.borrowed.is_some() {
            if kind == BorrowKind::Reach {
                return None;
            }
            slot = self.wait_until_available(slot);
        }
        if !self.registered.load(Relaxed) {
            return None;
        }
        let value = slot.value.take()?;
        slot.borrowed = Some(kind);
        Some(BorrowedGoal {
            entry: self,
            value: Some(value),
        })
    }

    fn finish_retirement(&self, mob: &dyn Mob) {
        let mut slot = self
            .goal
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        loop {
            match slot.borrowed {
                // The gameplay callback completes its own stop after returning.
                Some(BorrowKind::Callback) => return,
                // Reporting must not invoke gameplay callbacks, including stop.
                Some(BorrowKind::Reach) => {
                    slot = self.wait_until_available(slot);
                }
                None => break,
            }
        }
        let retired = slot.value.take();
        drop(slot);
        if let Some(mut goal) = retired {
            goal.stop(mob);
        }
    }
}

/// A goal, next to what often tells that it has nothing to do. Reading the goals of thousands of
/// mobs from memory takes longer than asking them.
#[derive(Clone)]
struct Registration {
    mark: u64,
    start_condition: Option<MobState>,
    start_roll: Option<StartRoll>,
    priority: u8,
    /// Its controls when it was registered. See [`GoalSelector::controls_vary`].
    initial_controls: Controls,
    goal: Arc<RegisteredGoal>,
}

impl Deref for Registration {
    type Target = Arc<RegisteredGoal>;

    fn deref(&self) -> &Self::Target {
        &self.goal
    }
}

/// What the goals can reach while they do not run.
struct IdleGoals {
    reach: GoalReach,
    /// Goals that have to be asked if the mob is in such a state.
    unless: Vec<(MobState, u64)>,
    /// Goals that always have to be asked.
    asked: u64,
}

#[derive(Default)]
struct GoalRegistry {
    goals_by_control: [Option<Arc<RegisteredGoal>>; 4],
    #[expect(
        clippy::rc_buffer,
        reason = "Arc::make_mut grows and retains registrations in place."
    )]
    goals: Arc<Vec<Registration>>,
    /// `None` until somebody needs it for the current goals.
    idle: Option<IdleGoals>,
    next_mark: u32,
}

impl GoalRegistry {
    /// `None` if a goal is busy.
    fn idle_goals(&mut self) -> Option<&IdleGoals> {
        if self.idle.is_none() {
            let mut idle = IdleGoals {
                reach: GoalReach::default(),
                unless: Vec::new(),
                asked: 0,
            };
            for entry in self.goals.iter() {
                let borrowed = entry.borrow(BorrowKind::Reach)?;
                match borrowed.value.as_ref()?.idle_reach() {
                    Some(IdleReach { reach, unless }) => {
                        idle.reach.add(&reach);
                        idle.unless.extend(unless.map(|state| (state, entry.mark)));
                    }
                    None => idle.asked |= entry.mark,
                }
            }
            self.idle = Some(idle);
        }
        self.idle.as_ref()
    }

    fn release_controls(&mut self, keep: impl Fn(&RegisteredGoal) -> bool) {
        for owner in &mut self.goals_by_control {
            if owner.as_ref().is_some_and(|entry| !keep(entry)) {
                *owner = None;
            }
        }
    }
}

/// Priority of the goal that owns each control, if any.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Owners(u64);

impl Owners {
    /// One more than the largest priority.
    const BITS: usize = 16;

    fn of(registry: &GoalRegistry) -> Self {
        let owners = registry.goals_by_control.iter().enumerate();
        Self(owners.fold(0, |owners, (index, owner)| {
            let priority = owner
                .as_ref()
                .map_or(0, |owner| u64::from(owner.priority) + 1);
            owners | priority << (index * Self::BITS)
        }))
    }

    fn priority(self, control: Controls) -> Option<u8> {
        ((self.0 >> (control.idx() * Self::BITS)) as u16)
            .checked_sub(1)
            .map(|priority| priority as u8)
    }
}

/// Owns registrations and completes lifecycle callbacks outside the registry lock.
#[derive(Default)]
pub struct GoalSelector {
    /// Marks of the goals that may run. Most goals do not, and looking at each one takes long.
    running: AtomicU64,
    /// Marks of the goals that were removed, also while somebody still goes through them.
    removed: AtomicU64,
    /// [`Owners`] of the controls in the registry.
    owners: AtomicU64,
    disabled_controls: AtomicCell<Controls>,
    /// Whether a goal has other controls than when it was registered.
    controls_vary: AtomicBool,
    registry: Mutex<GoalRegistry>,
    execution: Mutex<()>,
}

impl GoalSelector {
    pub fn add_goal<G: Goal + 'static>(&self, priority: u8, goal: Box<G>) {
        let goal = PrioritizedGoal::new(TypeId::of::<G>(), priority, goal);
        let mut registry = Self::lock(self);
        let mark = 1u64.checked_shl(registry.next_mark).unwrap_or(SHARED_MARK);
        if mark == SHARED_MARK {
            self.running.fetch_or(mark, Relaxed);
        }
        registry.next_mark = registry.next_mark.saturating_add(1);
        registry.idle = None;
        let (start_condition, start_roll) = (goal.start_condition(), goal.start_roll());
        let controls = goal.controls();
        let goal = Arc::new(RegisteredGoal {
            mark,
            type_id: goal.type_id,
            priority,
            registered: AtomicBool::new(true),
            running: AtomicBool::new(false),
            controls: AtomicCell::new(controls),
            goal: Mutex::new(GoalSlot {
                value: Some(goal),
                borrowed: None,
                waiting: 0,
            }),
            available: Condvar::new(),
        });
        Arc::make_mut(&mut registry.goals).push(Registration {
            mark,
            start_condition,
            start_roll,
            priority,
            initial_controls: controls,
            goal,
        });
    }

    /// Whether `entry` may run. Only looks at the goal if so.
    fn may_run(&self, entry: &Registration) -> bool {
        self.running.load(Relaxed) & entry.mark != 0 && entry.is_running()
    }

    fn set_running(&self, entry: &RegisteredGoal, running: bool) {
        if entry.running.load(Relaxed) == running {
            return;
        }
        entry.running.store(running, Relaxed);
        if running {
            self.running.fetch_or(entry.mark, Relaxed);
        } else if entry.mark != SHARED_MARK {
            self.running.fetch_and(!entry.mark, Relaxed);
        }
    }

    pub fn remove_goal<G: Goal + 'static>(&self, mob: &dyn Mob) {
        self.remove_goal_by_type_id(TypeId::of::<G>(), mob);
    }

    pub fn remove_goal_by_type_id(&self, type_id: TypeId, mob: &dyn Mob) {
        for entry in self.retire_matching(|entry| entry.type_id == type_id) {
            entry.finish_retirement(mob);
        }
    }

    pub fn clear(&self, mob: &dyn Mob) {
        for entry in self.retire_matching(|_| true) {
            entry.finish_retirement(mob);
        }
    }

    fn retire_matching(
        &self,
        mut matches: impl FnMut(&RegisteredGoal) -> bool,
    ) -> Vec<Arc<RegisteredGoal>> {
        let mut registry = Self::lock(self);
        registry.idle = None;
        let mut retired = Vec::new();
        Arc::make_mut(&mut registry.goals).retain(|entry| {
            if !matches(entry) {
                return true;
            }
            entry.registered.store(false, Relaxed);
            self.removed.fetch_or(entry.mark, Relaxed);
            self.set_running(entry, false);
            retired.push(entry.goal.clone());
            false
        });
        self.release_controls(&mut registry, |entry| entry.registered.load(Relaxed));
        retired
    }

    fn release_controls(
        &self,
        registry: &mut GoalRegistry,
        keep: impl Fn(&RegisteredGoal) -> bool,
    ) {
        registry.release_controls(keep);
        self.publish_owners(registry);
    }

    fn publish_owners(&self, registry: &GoalRegistry) {
        self.owners.store(Owners::of(registry).0, Relaxed);
    }

    fn uses_any(controls: Controls, disabled: Controls) -> bool {
        Controls::ITER
            .into_iter()
            .any(|control| controls.get(control) && disabled.get(control))
    }

    fn lock(selector: &Self) -> MutexGuard<'_, GoalRegistry> {
        selector
            .registry
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[expect(
        clippy::rc_buffer,
        reason = "Snapshots share the growable registration list."
    )]
    fn snapshot(selector: &Self) -> Arc<Vec<Registration>> {
        Self::lock(selector).goals.clone()
    }

    /// Adds the reach of every registered goal; `None` if one is unaudited or busy.
    pub fn tick_reach(selector: &Self, mob: &dyn Mob, reach: &mut GoalReach) -> Option<()> {
        let (goals, asked) = {
            let mut registry = Self::lock(selector);
            let idle = registry.idle_goals()?;
            reach.add(&idle.reach);
            let asked = idle
                .unless
                .iter()
                .filter(|(state, _)| state(mob))
                .fold(idle.asked, |asked, (_, mark)| asked | mark)
                | selector.running.load(Relaxed);
            if asked == 0 {
                return Some(());
            }
            (registry.goals.clone(), asked)
        };
        for entry in goals.iter().filter(|entry| entry.mark & asked != 0) {
            if !entry.registered.load(Relaxed) {
                continue;
            }
            let borrowed = entry.borrow(BorrowKind::Reach)?;
            let goal = borrowed.value.as_ref()?;
            let report = goal.tick_reach(mob, goal.running);
            drop(borrowed);
            if !entry.registered.load(Relaxed) {
                return None;
            }
            reach.add(&report?);
        }
        Some(())
    }

    /// [`Self::candidate`] for a goal whose controls are free. Only looks at the goal if its mark
    /// does not tell.
    fn may_start(&self, entry: &Registration) -> bool {
        let marks = self.running.load(Relaxed) | self.removed.load(Relaxed);
        (marks & entry.mark == 0 && !self.controls_vary.load(Relaxed)) || self.candidate(entry)
    }

    fn candidate(&self, entry: &RegisteredGoal) -> bool {
        entry.registered.load(Relaxed)
            && !entry.running.load(Relaxed)
            && !Self::uses_any(entry.controls.load(), self.disabled_controls.load())
    }

    // Retiring a borrowed goal removes its registration immediately. Only that
    // goal's stop waits for its current callback; other stops remain synchronous.
    fn call<R>(
        selector: &Self,
        entry: &RegisteredGoal,
        mob: &dyn Mob,
        running: Option<bool>,
        callback: impl FnOnce(&mut PrioritizedGoal) -> R,
    ) -> Option<R> {
        let Some(mut borrowed) = entry.borrow(BorrowKind::Callback) else {
            if !entry.registered.load(Relaxed) {
                entry.finish_retirement(mob);
            }
            return None;
        };
        let eligible = entry.registered.load(Relaxed)
            && match running {
                Some(true) => {
                    let state = Self::lock(selector);
                    selector.candidate(entry)
                        && Controls::ITER.into_iter().all(|control| {
                            !entry.controls.load().get(control)
                                || state.goals_by_control[control.idx()]
                                    .as_ref()
                                    .is_some_and(|owner| std::ptr::eq(owner.as_ref(), entry))
                        })
                }
                Some(false) => entry.running.load(Relaxed),
                None => true,
            };
        let result = if eligible {
            borrowed.value.as_mut().map(|goal| {
                if let Some(running) = running {
                    selector.set_running(entry, running);
                }
                let result = callback(goal);
                let controls = goal.controls();
                if entry.controls.load() != controls {
                    entry.controls.store(controls);
                    selector.controls_vary.store(true, Relaxed);
                }
                selector.set_running(entry, goal.running);
                result
            })
        } else {
            None
        };
        drop(borrowed);
        mob.get_mob_entity().process_navigation_updates();
        if !entry.registered.load(Relaxed) {
            entry.finish_retirement(mob);
            return None;
        }
        result
    }

    fn can_replace_all(selector: &Self, entry: &Registration, mob: &dyn Mob) -> bool {
        let controls = if selector.controls_vary.load(Relaxed) {
            entry.controls.load()
        } else {
            entry.initial_controls
        };
        if Self::uses_any(controls, selector.disabled_controls.load()) {
            return false;
        }
        let owners = Owners(selector.owners.load(Relaxed));
        let mut owners = Controls::ITER
            .into_iter()
            .filter(|control| controls.get(*control))
            .filter_map(|control| owners.priority(control))
            .peekable();
        if owners.peek().is_none() {
            return selector.may_start(entry);
        }
        if owners.any(|owner| owner <= entry.priority) {
            return false;
        }
        for control in Controls::ITER {
            let owner = {
                let state = Self::lock(selector);
                if !selector.candidate(entry) {
                    return false;
                }
                if !entry.controls.load().get(control) {
                    continue;
                }
                state.goals_by_control[control.idx()].clone()
            };
            if let Some(owner) = owner {
                if owner.priority <= entry.priority {
                    return false;
                }
                let can_stop = Self::call(selector, &owner, mob, None, |goal| goal.can_stop());
                let state = Self::lock(selector);
                if !selector.candidate(entry) {
                    return false;
                }
                if state.goals_by_control[control.idx()]
                    .as_ref()
                    .is_some_and(|current| Arc::ptr_eq(current, &owner))
                    && can_stop != Some(true)
                {
                    return false;
                }
            }
        }
        true
    }

    /// Runs one selector pass. Scheduler entry points must not be called from callbacks.
    pub fn tick(selector: &Self, mob: &dyn Mob) {
        let _execution = selector
            .execution
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut entries = Self::snapshot(selector);
        if selector.running.load(Relaxed) != 0 {
            for entry in entries.iter() {
                if selector.may_run(entry)
                    && (Self::uses_any(entry.controls.load(), selector.disabled_controls.load())
                        || Self::call(selector, entry, mob, None, |goal| goal.should_continue(mob))
                            == Some(false))
                {
                    Self::call(selector, entry, mob, Some(false), |goal| goal.stop(mob));
                }
            }
            entries = Self::snapshot(selector);
        }
        if Owners(selector.owners.load(Relaxed)) != Owners::default() {
            let mut registry = Self::lock(selector);
            selector.release_controls(&mut registry, RegisteredGoal::is_running);
        }
        for entry in entries.iter() {
            if selector.may_run(entry) {
                continue;
            }
            if entry.start_condition.is_some_and(|starts| !starts(mob)) {
                mob.get_mob_entity().process_navigation_updates();
                continue;
            }
            if !Self::can_replace_all(selector, entry, mob) {
                continue;
            }
            if entry.start_roll.is_some_and(|roll| !roll.is_won(mob)) {
                mob.get_mob_entity().process_navigation_updates();
                continue;
            }
            let can_start = Self::call(selector, entry, mob, None, |goal| {
                if entry.start_roll.is_some() {
                    goal.can_start_after_roll(mob)
                } else {
                    goal.can_start(mob)
                }
            });
            if can_start != Some(true) || !Self::can_replace_all(selector, entry, mob) {
                continue;
            }
            for control in Controls::ITER {
                let owner = {
                    let state = Self::lock(selector);
                    if !selector.candidate(entry) {
                        break;
                    }
                    if !entry.controls.load().get(control) {
                        continue;
                    }
                    state.goals_by_control[control.idx()].clone()
                };
                if let Some(owner) = owner {
                    Self::call(selector, &owner, mob, Some(false), |goal| goal.stop(mob));
                }
            }
            let can_start = {
                let mut state = Self::lock(selector);
                if selector.candidate(entry) {
                    for control in Controls::ITER {
                        if entry.controls.load().get(control) {
                            state.goals_by_control[control.idx()] = Some(entry.goal.clone());
                        }
                    }
                    selector.publish_owners(&state);
                    true
                } else {
                    false
                }
            };
            if can_start {
                Self::call(selector, entry, mob, Some(true), |goal| goal.start(mob));
            }
        }
        Self::tick_running(selector, mob, true);
    }

    pub fn tick_goals(selector: &Self, mob: &dyn Mob, tick_all: bool) {
        if selector.running.load(Relaxed) == 0 {
            return;
        }
        let _execution = selector
            .execution
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Self::tick_running(selector, mob, tick_all);
    }

    fn tick_running(selector: &Self, mob: &dyn Mob, tick_all: bool) {
        if selector.running.load(Relaxed) == 0 {
            return;
        }
        let entries = Self::snapshot(selector);
        for entry in entries.iter() {
            if selector.may_run(entry) {
                Self::call(selector, entry, mob, None, |goal| {
                    if goal.running && (tick_all || goal.should_run_every_tick()) {
                        goal.tick(mob);
                    }
                });
            }
        }
    }

    /// Whether a registered goal of type `G` is running.
    pub fn is_running<G: Goal + 'static>(&self) -> bool {
        let type_id = TypeId::of::<G>();
        Self::lock(self)
            .goals
            .iter()
            .any(|entry| entry.type_id == type_id && entry.running.load(Relaxed))
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        Self::lock(self).goals.is_empty()
    }

    pub fn disable_control(&self, control: Controls) {
        self.set_control_enabled(control, false);
    }

    pub fn enable_control(&self, control: Controls) {
        self.set_control_enabled(control, true);
    }

    pub fn set_control_enabled(&self, control: Controls, enabled: bool) {
        if self.disabled_controls.load().get(control) != enabled {
            return;
        }
        let _registry = Self::lock(self);
        let mut disabled = self.disabled_controls.load();
        disabled.set(control, !enabled);
        self.disabled_controls.store(disabled);
    }
}
#[cfg(test)]
mod tests {
    use std::sync::Weak;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use puffkin_data::attributes::Attributes;
    use puffkin_data::entity::EntityType;
    use puffkin_data::item::Item;
    use puffkin_util::math::vector3::Vector3;

    use super::*;
    use crate::entity::ai::goal::{
        active_target::ActiveTargetGoal, breed::BreedGoal, escape_danger::EscapeDangerGoal,
        follow_parent::FollowParentGoal, look_around::RandomLookAroundGoal,
        look_at_entity::LookAtEntityGoal, revenge::RevengeGoal, swim::SwimGoal, tempt::TemptGoal,
        wander_around::WanderAroundGoal,
    };
    use crate::entity::{Entity, mob::MobEntity};
    use crate::test_support::{HANG_TIMEOUT, world};
    use crate::world::World;

    struct ProbeMob(MobEntity);

    impl Mob for ProbeMob {
        fn get_mob_entity(&self) -> &MobEntity {
            &self.0
        }
    }

    fn probe(folder: &tempfile::TempDir) -> (Arc<World>, ProbeMob) {
        let world = world(folder);
        let mob = ProbeMob(MobEntity::new(Entity::new(
            world.clone(),
            Vector3::new(0.0, 64.0, 0.0),
            &EntityType::ZOMBIE,
        )));
        (world, mob)
    }

    #[derive(Default)]
    struct Counts {
        starts: AtomicUsize,
        ticks: AtomicUsize,
        stops: AtomicUsize,
    }

    struct CountGoal {
        counts: Arc<Counts>,
        enabled: Option<Arc<AtomicBool>>,
        controls: Controls,
        clear_on_stop: bool,
    }

    fn count_goal(counts: Arc<Counts>) -> CountGoal {
        CountGoal {
            counts,
            enabled: None,
            controls: Controls::empty(),
            clear_on_stop: false,
        }
    }

    impl Goal for CountGoal {
        fn can_start(&mut self, _mob: &dyn Mob) -> bool {
            self.enabled
                .as_ref()
                .is_none_or(|enabled| enabled.load(Ordering::Relaxed))
        }
        fn start(&mut self, _mob: &dyn Mob) {
            self.counts.starts.fetch_add(1, Ordering::Relaxed);
        }
        fn tick(&mut self, _mob: &dyn Mob) {
            self.counts.ticks.fetch_add(1, Ordering::Relaxed);
        }
        fn stop(&mut self, mob: &dyn Mob) {
            self.counts.stops.fetch_add(1, Ordering::Relaxed);
            if self.clear_on_stop {
                mob.get_mob_entity().clear_ai_goals(mob);
            }
        }
        fn controls(&self) -> Controls {
            self.controls
        }
    }

    struct ClearGoal {
        events: Arc<Mutex<Vec<&'static str>>>,
        replacement: Option<Arc<Counts>>,
    }

    impl Goal for ClearGoal {
        fn can_start(&mut self, _mob: &dyn Mob) -> bool {
            true
        }
        fn tick(&mut self, mob: &dyn Mob) {
            self.events
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push("tick");
            mob.get_mob_entity().clear_ai_goals(mob);
            if let Some(replacement) = &self.replacement {
                mob.get_mob_entity()
                    .add_goal(0, count_goal(replacement.clone()));
            }
            self.events
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push("return");
        }
        fn stop(&mut self, _mob: &dyn Mob) {
            self.events
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push("stop");
        }
    }

    struct RemoveWhileChecking(Arc<Counts>);

    impl Goal for RemoveWhileChecking {
        fn can_start(&mut self, mob: &dyn Mob) -> bool {
            mob.get_mob_entity().goals_selector.remove_goal::<Self>(mob);
            true
        }
        fn start(&mut self, _mob: &dyn Mob) {
            self.0.starts.fetch_add(1, Ordering::Relaxed);
        }
        fn tick(&mut self, _mob: &dyn Mob) {
            self.0.ticks.fetch_add(1, Ordering::Relaxed);
        }
    }

    struct DisableWhileChecking(Arc<Counts>);

    impl Goal for DisableWhileChecking {
        fn can_start(&mut self, mob: &dyn Mob) -> bool {
            mob.get_mob_entity()
                .goals_selector
                .disable_control(Controls::MOVE);
            true
        }
        fn start(&mut self, _mob: &dyn Mob) {
            self.0.starts.fetch_add(1, Ordering::Relaxed);
        }
        fn controls(&self) -> Controls {
            Controls::MOVE
        }
    }

    #[tokio::test]
    async fn clear_from_a_running_callback_stops_each_goal_once_without_restoring_them()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let (world, mob) = probe(&folder);
        let events = Arc::new(Mutex::new(Vec::new()));
        let other = Arc::new(Counts::default());
        mob.0.add_goal(
            0,
            ClearGoal {
                events: events.clone(),
                replacement: None,
            },
        );
        mob.0.add_goal(1, count_goal(other.clone()));

        mob.0.server_ai_step(&mob, &mob);
        mob.0.server_ai_step(&mob, &mob);
        world.level.shutdown().await;

        assert_eq!(
            *events
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            ["tick", "return", "stop"]
        );
        assert_eq!(other.starts.load(Ordering::Relaxed), 1);
        assert_eq!(other.ticks.load(Ordering::Relaxed), 0);
        assert_eq!(other.stops.load(Ordering::Relaxed), 1);
        assert!(GoalSelector::lock(&mob.0.goals_selector).goals.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn replacement_registered_by_a_callback_survives_and_starts_next_pass()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let (world, mob) = probe(&folder);
        let events = Arc::new(Mutex::new(Vec::new()));
        let replacement = Arc::new(Counts::default());
        mob.0.add_goal(
            0,
            ClearGoal {
                events: events.clone(),
                replacement: Some(replacement.clone()),
            },
        );

        mob.0.server_ai_step(&mob, &mob);
        let first_starts = replacement.starts.load(Ordering::Relaxed);
        mob.0.server_ai_step(&mob, &mob);
        world.level.shutdown().await;

        assert_eq!(first_starts, 0);
        assert_eq!(replacement.starts.load(Ordering::Relaxed), 1);
        assert_eq!(replacement.ticks.load(Ordering::Relaxed), 1);
        assert_eq!(
            *events
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            ["tick", "return", "stop"]
        );
        assert_eq!(GoalSelector::lock(&mob.0.goals_selector).goals.len(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn removal_during_can_start_never_starts_the_removed_goal()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let (world, mob) = probe(&folder);
        let removed = Arc::new(Counts::default());
        let other = Arc::new(Counts::default());
        mob.0.add_goal(0, RemoveWhileChecking(removed.clone()));
        mob.0.add_goal(1, count_goal(other.clone()));

        mob.0.server_ai_step(&mob, &mob);
        world.level.shutdown().await;

        assert_eq!(removed.starts.load(Ordering::Relaxed), 0);
        assert_eq!(removed.ticks.load(Ordering::Relaxed), 0);
        assert_eq!(other.ticks.load(Ordering::Relaxed), 1);
        assert_eq!(GoalSelector::lock(&mob.0.goals_selector).goals.len(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn displaced_stop_callback_cannot_restore_a_cleared_candidate()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let (world, mob) = probe(&folder);
        let old = Arc::new(Counts::default());
        let candidate = Arc::new(Counts::default());
        let enabled = Arc::new(AtomicBool::new(false));
        mob.0.add_goal(
            5,
            CountGoal {
                counts: old.clone(),
                enabled: None,
                controls: Controls::MOVE,
                clear_on_stop: true,
            },
        );
        mob.0.add_goal(
            0,
            CountGoal {
                counts: candidate.clone(),
                enabled: Some(enabled.clone()),
                controls: Controls::MOVE,
                clear_on_stop: false,
            },
        );

        mob.0.server_ai_step(&mob, &mob);
        enabled.store(true, Ordering::Relaxed);
        mob.0.server_ai_step(&mob, &mob);
        world.level.shutdown().await;

        assert_eq!(old.stops.load(Ordering::Relaxed), 1);
        assert_eq!(candidate.starts.load(Ordering::Relaxed), 0);
        assert_eq!(candidate.ticks.load(Ordering::Relaxed), 0);
        assert!(GoalSelector::lock(&mob.0.goals_selector).goals.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn controls_disabled_by_can_start_are_rechecked_before_start()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let (world, mob) = probe(&folder);
        let candidate = Arc::new(Counts::default());
        mob.0.add_goal(0, DisableWhileChecking(candidate.clone()));

        mob.0.server_ai_step(&mob, &mob);
        world.level.shutdown().await;

        assert_eq!(candidate.starts.load(Ordering::Relaxed), 0);
        assert_eq!(GoalSelector::lock(&mob.0.goals_selector).goals.len(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn goal_displaced_this_pass_keeps_its_other_controls_locked()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let (world, mob) = probe(&folder);
        let displaced = Arc::new(Counts::default());
        let mover = Arc::new(Counts::default());
        let looker = Arc::new(Counts::default());
        let enabled = Arc::new(AtomicBool::new(false));
        let goal = |priority, counts: &Arc<Counts>, enabled: Option<&Arc<AtomicBool>>, controls| {
            mob.0.add_goal(
                priority,
                CountGoal {
                    counts: counts.clone(),
                    enabled: enabled.cloned(),
                    controls,
                    clear_on_stop: false,
                },
            );
        };
        goal(2, &displaced, None, Controls::MOVE | Controls::LOOK);
        goal(1, &mover, Some(&enabled), Controls::MOVE);
        goal(3, &looker, Some(&enabled), Controls::LOOK);

        mob.0.server_ai_step(&mob, &mob);
        enabled.store(true, Ordering::Relaxed);
        mob.0.server_ai_step(&mob, &mob);
        let looker_starts = looker.starts.load(Ordering::Relaxed);
        mob.0.server_ai_step(&mob, &mob);
        world.level.shutdown().await;

        assert_eq!(displaced.stops.load(Ordering::Relaxed), 1);
        assert_eq!(mover.starts.load(Ordering::Relaxed), 1);
        assert_eq!(looker_starts, 0);
        assert_eq!(looker.starts.load(Ordering::Relaxed), 1);
        Ok(())
    }

    #[tokio::test]
    async fn target_callback_clear_prevents_regular_goals_from_starting()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let (world, mob) = probe(&folder);
        let regular = Arc::new(Counts::default());
        mob.0.add_target_goal(
            0,
            ClearGoal {
                events: Arc::default(),
                replacement: None,
            },
        );
        mob.0.add_goal(0, count_goal(regular.clone()));

        mob.0.server_ai_step(&mob, &mob);
        world.level.shutdown().await;

        assert_eq!(regular.starts.load(Ordering::Relaxed), 0);
        assert_eq!(regular.ticks.load(Ordering::Relaxed), 0);
        Ok(())
    }

    #[tokio::test]
    async fn rejected_callback_finishes_retirement_once() -> Result<(), Box<dyn std::error::Error>>
    {
        let folder = tempfile::tempdir()?;
        let (world, mob) = probe(&folder);
        for running in [None, Some(false), Some(true)] {
            let counts = Arc::new(Counts::default());
            mob.0.add_goal(0, count_goal(counts.clone()));
            mob.0.server_ai_step(&mob, &mob);
            let entry = GoalSelector::lock(&mob.0.goals_selector).goals[0].clone();
            let borrowed = entry
                .borrow(BorrowKind::Callback)
                .ok_or("goal was not available")?;
            // Retire while the payload is borrowed, as when clear races callback entry.
            mob.0.clear_ai_goals(&mob);
            drop(borrowed);

            let mut called = false;
            GoalSelector::call(&mob.0.goals_selector, &entry, &mob, running, |_| {
                called = true;
            });
            GoalSelector::call(&mob.0.goals_selector, &entry, &mob, running, |_| {
                called = true;
            });
            assert!(!called);
            assert_eq!(counts.stops.load(Ordering::Relaxed), 1);
        }
        world.level.shutdown().await;
        Ok(())
    }

    struct BlockingGoal {
        entered: std::sync::mpsc::Sender<()>,
        resume: Mutex<std::sync::mpsc::Receiver<()>>,
        counts: Arc<Counts>,
    }

    struct BlockingReachGoal {
        entered: std::sync::mpsc::Sender<()>,
        resume: Mutex<std::sync::mpsc::Receiver<()>>,
        stopped_on: Arc<Mutex<Vec<std::thread::ThreadId>>>,
    }

    impl Goal for BlockingReachGoal {
        fn can_start(&mut self, _mob: &dyn Mob) -> bool {
            true
        }

        fn tick_reach(&self, _mob: &dyn Mob, _running: bool) -> Option<GoalReach> {
            self.entered.send(()).ok()?;
            self.resume
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .recv_timeout(HANG_TIMEOUT)
                .ok()?;
            Some(GoalReach::default())
        }

        fn stop(&mut self, _mob: &dyn Mob) {
            self.stopped_on
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(std::thread::current().id());
        }
    }

    #[tokio::test]
    async fn clearing_a_reported_goal_stops_it_on_the_removing_thread()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let (world, mob) = probe(&folder);
        let stopped_on = Arc::new(Mutex::new(Vec::new()));
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (resume_tx, resume_rx) = std::sync::mpsc::channel();
        mob.0.add_goal(
            0,
            BlockingReachGoal {
                entered: entered_tx,
                resume: Mutex::new(resume_rx),
                stopped_on: stopped_on.clone(),
            },
        );
        mob.0.server_ai_step(&mob, &mob);
        std::thread::scope(|scope| -> Result<(), Box<dyn std::error::Error>> {
            let report = scope.spawn(|| {
                GoalSelector::tick_reach(&mob.0.goals_selector, &mob, &mut GoalReach::default())
            });
            entered_rx.recv_timeout(HANG_TIMEOUT)?;
            let clear = scope.spawn(|| mob.0.clear_ai_goals(&mob));
            let clear_thread = clear.thread().id();
            let deadline = std::time::Instant::now() + HANG_TIMEOUT;
            while !GoalSelector::lock(&mob.0.goals_selector).goals.is_empty() {
                assert!(std::time::Instant::now() < deadline, "goal was not retired");
                std::thread::yield_now();
            }
            resume_tx.send(())?;
            assert!(report.join().is_ok());
            assert!(clear.join().is_ok());
            assert_eq!(
                *stopped_on
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
                [clear_thread]
            );
            Ok(())
        })?;
        world.level.shutdown().await;
        Ok(())
    }

    impl Goal for BlockingGoal {
        fn can_start(&mut self, _mob: &dyn Mob) -> bool {
            true
        }
        fn tick(&mut self, _mob: &dyn Mob) {
            assert!(self.entered.send(()).is_ok());
            assert!(
                self.resume
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .recv_timeout(HANG_TIMEOUT)
                    .is_ok()
            );
        }
        fn stop(&mut self, _mob: &dyn Mob) {
            self.counts.stops.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[tokio::test]
    async fn concurrent_clear_stops_inflight_goal_on_return_and_keeps_replacement()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let (world, mob) = probe(&folder);
        let counts = Arc::new(Counts::default());
        let replacement = Arc::new(Counts::default());
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (resume_tx, resume_rx) = std::sync::mpsc::channel();
        mob.0.add_goal(
            0,
            BlockingGoal {
                entered: entered_tx,
                resume: Mutex::new(resume_rx),
                counts: counts.clone(),
            },
        );
        std::thread::scope(|scope| -> Result<(), Box<dyn std::error::Error>> {
            let step = scope.spawn(|| mob.0.server_ai_step(&mob, &mob));
            entered_rx.recv_timeout(HANG_TIMEOUT)?;
            mob.0.clear_ai_goals(&mob);
            mob.0.add_goal(0, count_goal(replacement.clone()));
            let stops_before_return = counts.stops.load(Ordering::Relaxed);
            resume_tx.send(())?;
            assert!(step.join().is_ok());
            assert_eq!(stops_before_return, 0);
            Ok(())
        })?;
        mob.0.server_ai_step(&mob, &mob);
        world.level.shutdown().await;

        assert_eq!(counts.stops.load(Ordering::Relaxed), 1);
        assert_eq!(replacement.starts.load(Ordering::Relaxed), 1);
        assert_eq!(replacement.ticks.load(Ordering::Relaxed), 1);
        Ok(())
    }

    type Change = fn(&MobEntity);

    /// The reports of idle goals must not depend on whether the planner asks the goals, and goals
    /// that are passed over must have nothing to do.
    #[tokio::test]
    async fn idle_goals_act_the_same_without_being_asked() -> Result<(), Box<dyn std::error::Error>>
    {
        let folder = tempfile::tempdir()?;
        let (world, mob) = probe(&folder);
        let mut goals: [Box<dyn Goal>; 7] = [
            Box::new(SwimGoal::default()),
            EscapeDangerGoal::new(2.0),
            BreedGoal::new(1.5),
            Box::new(TemptGoal::new(1.25, &[&Item::WHEAT], false)),
            Box::new(FollowParentGoal::new(1.75)),
            Box::new(WanderAroundGoal::new(1.0)),
            Box::new(RevengeGoal::new(true)),
        ];
        let states: [(&str, Change); 5] = [
            ("calm", |_| {}),
            ("baby", |mob| {
                mob.living_entity.entity.age.store(-100, Ordering::Relaxed);
            }),
            ("burning", |mob| {
                mob.living_entity
                    .entity
                    .fire_ticks
                    .store(20, Ordering::Relaxed);
            }),
            ("in love", |mob| {
                mob.living_entity.entity.age.store(0, Ordering::Relaxed);
                mob.love_ticks.store(600, Ordering::Relaxed);
            }),
            ("widely tempted", |mob| {
                mob.living_entity
                    .set_attribute_base(&Attributes::TEMPT_RANGE, 20.0);
            }),
        ];
        for (state, enter) in states {
            enter(&mob.0);
            for (index, goal) in goals.iter_mut().enumerate() {
                if goal.start_condition().is_some_and(|starts| !starts(&mob)) {
                    let random = mob.get_random().state();
                    assert!(
                        !goal.can_start(&mob),
                        "goal {index} of a mob that is {state}"
                    );
                    assert_eq!(mob.get_random().state(), random);
                }
                let idle = goal.idle_reach().ok_or("no idle reach")?;
                if idle.unless.is_some_and(|state| state(&mob)) {
                    continue;
                }
                let asked = goal.tick_reach(&mob, false).ok_or("unaudited")?;
                assert_eq!(
                    format!("{:?}", idle.reach),
                    format!("{asked:?}"),
                    "goal {index} of a mob that is {state}"
                );
            }
        }
        world.level.shutdown().await;
        Ok(())
    }

    /// The selector draws the start roll of a goal itself. That must take the same random numbers
    /// and have the same result as when the goal does it.
    #[tokio::test]
    async fn start_rolls_are_the_ones_of_the_goals() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let (world, mob) = probe(&folder);
        let look_at = |chance| {
            LookAtEntityGoal::new(
                Weak::<ProbeMob>::new(),
                &EntityType::PLAYER,
                8.0,
                chance,
                false,
            )
        };
        let mut goals: [Box<dyn Goal>; 5] = [
            Box::new(RandomLookAroundGoal::default()),
            Box::new(look_at(0.5)),
            Box::new(WanderAroundGoal::with_interval(1.0, 4)),
            Box::new(WanderAroundGoal::water_avoiding(1.0)),
            ActiveTargetGoal::with_default(&mob.0, &EntityType::PLAYER, true),
        ];
        for (index, goal) in goals.iter_mut().enumerate() {
            let roll = goal.start_roll().ok_or("no start roll")?;
            let random = mob.get_random();
            for seed in 0..200 {
                random.set_seed(seed);
                let expected = (goal.can_start(&mob), random.state());
                random.set_seed(seed);
                let starts = roll.is_won(&mob) && goal.can_start_after_roll(&mob);
                assert_eq!(
                    (starts, random.state()),
                    expected,
                    "goal {index}, seed {seed}"
                );
            }
        }
        world.level.shutdown().await;
        Ok(())
    }

    /// A goal can use other controls each time, like the ones of vanilla's `setFlags`.
    #[tokio::test]
    async fn goals_that_change_their_controls_are_blocked_by_the_new_ones()
    -> Result<(), Box<dyn std::error::Error>> {
        struct Switching(Arc<Counts>, Controls);
        impl Goal for Switching {
            fn can_start(&mut self, _mob: &dyn Mob) -> bool {
                self.1 = Controls::LOOK;
                self.0.starts.fetch_add(1, Ordering::Relaxed) > 0
            }
            fn controls(&self) -> Controls {
                self.1
            }
        }
        let folder = tempfile::tempdir()?;
        let (world, mob) = probe(&folder);
        let asked = Arc::new(Counts::default());
        let looker = CountGoal {
            controls: Controls::LOOK,
            ..count_goal(Arc::default())
        };
        mob.0.add_goal(1, Switching(asked.clone(), Controls::MOVE));
        mob.0.add_goal(0, looker);
        for _ in 0..3 {
            GoalSelector::tick(&mob.0.goals_selector, &mob);
        }
        world.level.shutdown().await;

        // Asked once with free controls, then somebody more important looks.
        assert_eq!(asked.starts.load(Ordering::Relaxed), 1);
        assert!(!mob.0.goals_selector.is_running::<Switching>());
        Ok(())
    }

    /// Only goals that run or need the state of the mob are asked.
    #[tokio::test]
    async fn running_goals_are_asked_for_their_reach() -> Result<(), Box<dyn std::error::Error>> {
        struct Reporting;
        impl Goal for Reporting {
            fn can_start(&mut self, _mob: &dyn Mob) -> bool {
                true
            }
            fn tick_reach(&self, _mob: &dyn Mob, running: bool) -> Option<GoalReach> {
                Some(GoalReach {
                    entities: if running { 3.0 } else { 0.0 },
                    ..GoalReach::default()
                })
            }
            fn idle_reach(&self) -> Option<IdleReach> {
                Some(IdleReach::always(GoalReach::default()))
            }
        }
        let folder = tempfile::tempdir()?;
        let (world, mob) = probe(&folder);
        let entities = || {
            let mut reach = GoalReach::default();
            GoalSelector::tick_reach(&mob.0.goals_selector, &mob, &mut reach)?;
            Some(reach.entities)
        };
        mob.0.add_goal(0, Reporting);
        assert_eq!(entities(), Some(0.0));
        GoalSelector::tick(&mob.0.goals_selector, &mob);
        assert_eq!(entities(), Some(3.0));
        mob.0.goals_selector.remove_goal::<Reporting>(&mob);
        assert_eq!(entities(), Some(0.0));
        // More goals over time than there are marks.
        for _ in 0..70 {
            mob.0.add_goal(0, Reporting);
            GoalSelector::tick(&mob.0.goals_selector, &mob);
            assert_eq!(entities(), Some(3.0));
            mob.0.goals_selector.remove_goal::<Reporting>(&mob);
        }
        world.level.shutdown().await;
        Ok(())
    }
}
