use crate::entity::EntityBase;
use crate::entity::ai::target_match::TargetMatch;
use crate::entity::mob::Mob;
use std::{any::TypeId, ops::BitOr, ptr, sync::Weak};

pub mod active_target;
pub mod avoid_entity;
pub mod breed;
pub mod escape_danger;
pub mod follow_owner;
pub mod follow_parent;
pub mod goal_selector;
pub mod look_around;
pub mod look_at_entity;
pub mod melee_attack;
pub mod random_stand;
pub mod random_swimming;
pub mod revenge;
pub mod run_around_like_crazy;
pub mod swim;
pub mod tempt;
pub mod track_target;
pub mod try_find_water;
pub mod wander_around;
pub mod zombie_attack;

#[must_use]
pub const fn to_goal_ticks(server_ticks: i32) -> i32 {
    -(-server_ticks).div_euclid(2)
}

pub trait Goal: Send + Sync {
    /// How should the `Goal` initially start?
    fn can_start(&mut self, _mob: &dyn Mob) -> bool {
        false
    }

    /// A state without which [`Self::can_start`] returns `false` and does nothing else, not even
    /// draw a random number. Saves asking the goal.
    fn start_condition(&self) -> Option<MobState> {
        None
    }

    /// The random number that [`Self::can_start`] draws before anything else that matters. Most
    /// mobs lose it most of the time, so the selector draws it before it reads the goal, and then
    /// asks [`Self::can_start_after_roll`].
    fn start_roll(&self) -> Option<StartRoll> {
        None
    }

    /// The rest of [`Self::can_start`]. Belongs to [`Self::start_roll`].
    fn can_start_after_roll(&mut self, mob: &dyn Mob) -> bool {
        self.can_start(mob)
    }

    /// When it's started, how should it continue to run?
    fn should_continue(&mut self, mob: &dyn Mob) -> bool {
        self.can_start(mob)
    }

    /// Call when goal start
    fn start(&mut self, _mob: &dyn Mob) {}

    /// Call when goal stop
    fn stop(&mut self, _mob: &dyn Mob) {}

    /// If the `Goal` is running, this gets called every tick.
    fn tick(&mut self, _mob: &dyn Mob) {}

    fn should_run_every_tick(&self) -> bool {
        false
    }

    fn can_stop(&self) -> bool {
        true
    }

    fn get_tick_count(&self, ticks: i32) -> i32 {
        if self.should_run_every_tick() {
            ticks
        } else {
            to_goal_ticks(ticks)
        }
    }

    fn controls(&self) -> Controls {
        Controls::empty()
    }

    /// What the goal can touch outside its mob next tick, or `None` if unaudited.
    /// See `world::entity_islands`.
    fn tick_reach(&self, _mob: &dyn Mob, _running: bool) -> Option<GoalReach> {
        None
    }

    /// [`Self::tick_reach`] while the goal does not run, or `None` if that depends on the state of
    /// the goal. Most goals of most mobs are idle, and asking each one takes long.
    fn idle_reach(&self) -> Option<IdleReach> {
        None
    }
}

/// See [`Goal::start_roll`].
#[derive(Clone, Copy)]
pub enum StartRoll {
    /// Won once in so many times.
    OneIn(i32),
    /// Won with this probability.
    Chance(f32),
}

impl StartRoll {
    pub fn is_won(self, mob: &dyn Mob) -> bool {
        match self {
            Self::OneIn(bound) => mob.get_random().next_bounded_i32(bound) == 0,
            Self::Chance(chance) => mob.get_random().next_f32() < chance,
        }
    }
}

/// A state that a mob can be in. Must not use the goal selectors.
pub type MobState = fn(&dyn Mob) -> bool;

/// What a goal can touch while it does not run.
pub struct IdleReach {
    pub reach: GoalReach,
    /// In this state the goal may reach further, so it has to be asked.
    pub unless: Option<MobState>,
}

impl IdleReach {
    #[must_use]
    pub const fn always(reach: GoalReach) -> Self {
        Self {
            reach,
            unless: None,
        }
    }

    #[must_use]
    pub const fn unless(state: MobState, reach: GoalReach) -> Self {
        Self {
            reach,
            unless: Some(state),
        }
    }
}

/// What a goal can touch in one tick, as distances from the mob's body.
#[derive(Clone, Default, Debug)]
pub struct GoalReach {
    /// Within this it can change entities.
    pub entities: f64,
    /// Within these it only looks for entities. Not covered: reading their velocity.
    pub searches: Vec<(f64, TargetMatch)>,
    /// The same for searches within this many times the mob's follow range.
    pub hunts: Vec<(f64, TargetMatch)>,
    /// Within this it looks for players.
    pub players: f64,
    /// Highest speed modifier it passes to navigation.
    pub speed: f64,
    /// Speed it can jump off with.
    pub leap: f64,
    /// Within this it reads blocks, besides looking for a path.
    pub blocks: f64,
    pub changes_blocks: bool,
    /// It can hit a target that is in melee range and in sight.
    pub attacks: bool,
    /// It goes after whoever hurts it.
    pub strikes_back: bool,
    /// And so do others of its type.
    pub alerts_others: bool,
    /// Entities and players it can change at any distance.
    pub links: Vec<i32>,
    /// Entities and players it can read at any distance.
    pub watched: Vec<i32>,
}

impl GoalReach {
    pub fn add(&mut self, other: &Self) {
        self.entities = self.entities.max(other.entities);
        for (own, added) in [
            (&mut self.searches, &other.searches),
            (&mut self.hunts, &other.hunts),
        ] {
            for &(distance, types) in added {
                match own.iter_mut().find(|(_, known)| *known == types) {
                    Some((known, _)) => *known = known.max(distance),
                    None => own.push((distance, types)),
                }
            }
        }
        self.players = self.players.max(other.players);
        self.speed = self.speed.max(other.speed);
        self.leap = self.leap.max(other.leap);
        self.blocks = self.blocks.max(other.blocks);
        self.changes_blocks |= other.changes_blocks;
        self.attacks |= other.attacks;
        self.strikes_back |= other.strikes_back;
        self.alerts_others |= other.alerts_others;
        self.links.extend(&other.links);
        self.watched.extend(&other.watched);
    }
}

/// The one entity or player a goal keeps an eye on.
#[must_use]
pub fn watched(target: Option<&Weak<dyn EntityBase>>) -> Vec<i32> {
    target
        .and_then(Weak::upgrade)
        .map(|target| target.get_entity().entity_id)
        .into_iter()
        .collect()
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
// We actually only use the first 4 bits ;)
pub struct Controls(u8);

impl Controls {
    pub const MOVE: Self = Self(1);
    pub const LOOK: Self = Self(2);
    pub const JUMP: Self = Self(4);
    pub const TARGET: Self = Self(8);

    pub const ITER: [Self; 4] = [Self::MOVE, Self::LOOK, Self::JUMP, Self::TARGET];

    #[must_use]
    pub const fn empty() -> Self {
        Self(0)
    }

    #[must_use]
    pub const fn contains(&self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    pub const fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    pub const fn remove(&mut self, other: Self) {
        self.0 &= !other.0;
    }

    pub const fn set(&mut self, control: Self, value: bool) {
        if value {
            self.insert(control);
        } else {
            self.remove(control);
        }
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.0 == 0
    }

    #[must_use]
    pub const fn get(&self, control: Self) -> bool {
        (self.0 & control.0) != 0
    }

    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[must_use]
    pub const fn idx(&self) -> usize {
        self.0.trailing_zeros() as usize
    }
}

impl BitOr for Controls {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self::Output {
        Self(self.0 | rhs.0)
    }
}

pub struct PrioritizedGoal {
    pub goal: Box<dyn Goal>,
    pub running: bool,
    pub priority: u8,
    /// Used to compare goals of the same type.
    /// Always set to `TypeId::of::<G>()` where `G: Goal`.
    type_id: TypeId,
}

impl PrioritizedGoal {
    #[must_use]
    pub fn new(type_id: TypeId, priority: u8, goal: Box<dyn Goal>) -> Self {
        Self {
            goal,
            running: false,
            priority,
            type_id,
        }
    }
}

impl Goal for PrioritizedGoal {
    fn can_start(&mut self, mob: &dyn Mob) -> bool {
        self.goal.can_start(mob)
    }

    fn start_condition(&self) -> Option<MobState> {
        self.goal.start_condition()
    }

    fn start_roll(&self) -> Option<StartRoll> {
        self.goal.start_roll()
    }

    fn can_start_after_roll(&mut self, mob: &dyn Mob) -> bool {
        self.goal.can_start_after_roll(mob)
    }

    fn should_continue(&mut self, mob: &dyn Mob) -> bool {
        self.goal.should_continue(mob)
    }

    fn start(&mut self, mob: &dyn Mob) {
        if !self.running {
            self.running = true;
            self.goal.start(mob);
        }
    }

    fn stop(&mut self, mob: &dyn Mob) {
        if self.running {
            self.running = false;
            self.goal.stop(mob);
        }
    }

    fn tick(&mut self, mob: &dyn Mob) {
        self.goal.tick(mob);
    }

    fn should_run_every_tick(&self) -> bool {
        self.goal.should_run_every_tick()
    }

    fn can_stop(&self) -> bool {
        self.goal.can_stop()
    }

    fn get_tick_count(&self, ticks: i32) -> i32 {
        self.goal.get_tick_count(ticks)
    }

    fn controls(&self) -> Controls {
        self.goal.controls()
    }

    fn tick_reach(&self, mob: &dyn Mob, running: bool) -> Option<GoalReach> {
        self.goal.tick_reach(mob, running)
    }

    fn idle_reach(&self) -> Option<IdleReach> {
        self.goal.idle_reach()
    }
}

#[derive(Clone)]
pub struct ParentHandle<P> {
    ptr: *const P,
}

impl<P> ParentHandle<P> {
    /// This wrapper allows a child struct to hold a reference to its parent
    /// without making the code overly verbose.
    ///
    /// # Safety
    /// - The parent must outlive this handle.
    /// - The parent must be inside a smart pointer; otherwise it
    ///   will move in memory and cause undefined behavior!
    ///
    /// # Example
    /// ```
    /// use puffkin_core::entity::ai::goal::ParentHandle;
    ///
    /// struct Parent {
    ///     child: Child,
    ///     value: i32
    /// }
    ///
    /// struct Child {
    ///     parent: ParentHandle<Parent>,
    /// }
    ///
    /// impl Child {
    ///    fn value(&self) -> i32 {
    ///        self.parent.get().unwrap().value
    ///    }
    /// }
    ///
    /// let mut parent = Box::new(Parent {
    ///     child: Child {parent: ParentHandle::none()},
    ///     value: 7,
    /// });
    /// parent.child.parent = unsafe { ParentHandle::new(&parent) };
    ///
    /// assert_eq!(parent.child.value(), 7);
    /// ```
    pub const unsafe fn new(parent: &P) -> Self {
        Self {
            ptr: ptr::from_ref(parent),
        }
    }

    #[must_use]
    pub const fn from_static(parent: &'static P) -> Self
    where
        P: Sync,
    {
        Self {
            ptr: ptr::from_ref(parent),
        }
    }

    #[must_use]
    /// Creates an empty handle (equivalent to `Option::None`).
    // We can use null as None because we handle it in get.
    pub const fn none() -> Self {
        Self { ptr: ptr::null() }
    }

    #[must_use]
    /// Returns a reference to the parent if available.
    /// This will cause undefined behavior if #Safety rules in new aren't followed
    pub const fn get(&self) -> Option<&P> {
        if self.ptr.is_null() {
            None
        } else {
            // SAFETY: `self.ptr` was initialized from a valid reference in `ParentHandle::new` and outlives `ParentHandle`.
            unsafe { Some(&*self.ptr) }
        }
    }
}

impl<P> Default for ParentHandle<P> {
    fn default() -> Self {
        Self::none()
    }
}

// SAFETY: ParentHandle stores a raw pointer `*const P` to parent goal structures managed within the same AI engine instance.
unsafe impl<P> Sync for ParentHandle<P> {}
// SAFETY: ParentHandle stores a raw pointer `*const P` to parent goal structures managed within the same AI engine instance.
unsafe impl<P> Send for ParentHandle<P> {}
