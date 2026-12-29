use std::{
    future::Future,
    hash::{BuildHasher, RandomState},
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
    },
    task::{Context, Poll},
    time::Duration,
};

use super::{SpawnedNpc, State};
use crate::{
    Entity,
    common::Position,
    host::walking::{self, WalkArea, WalkEnd, WalkOptions},
    registry::lock,
    scheduler,
    slot::Slot,
};

/// Without a pause, it would search for a way again and again
const BLOCKED_PAUSE: Duration = Duration::from_secs(1);
const WANDER_PAUSE: Duration = Duration::from_secs(3);
/// How often one in the world looks whether its chunk is loaded again
const RELOAD_PAUSE: Duration = Duration::from_secs(2);

/// Places that an [`Npc`](super::Npc) walks to one after the other
///
/// ```rust,ignore
/// Route::new([(0.5, 64.0, 0.5), (12.5, 64.0, 0.5), (12.5, 64.0, 9.5)])
///     .pause(Duration::from_secs(4))
///     .repeat()
/// ```
///
/// It leaves out a place that it cannot reach
#[derive(Clone, Debug)]
#[must_use = "a route is only used once an NPC walks it"]
pub struct Route {
    way: Way,
    pause: Duration,
}

#[derive(Clone, Debug)]
enum Way {
    Once(Vec<Position>),
    Repeat(Vec<Position>),
    BackAndForth(Vec<Position>),
    Around(Position, f64),
}

impl Route {
    pub fn new(places: impl IntoIterator<Item = Position>) -> Self {
        Self {
            way: Way::Once(places.into_iter().collect()),
            pause: Duration::ZERO,
        }
    }

    /// Random places that are at most this many blocks away from the center
    ///
    /// The NPC never leaves that circle and does not swim. It stands around for a few seconds at
    /// each place
    pub const fn around(center: Position, radius: f64) -> Self {
        Self {
            way: Way::Around(center, radius),
            pause: WANDER_PAUSE,
        }
    }

    /// How long it stays at each place. For random ones, that is only about right
    pub const fn pause(mut self, pause: Duration) -> Self {
        self.pause = pause;
        self
    }

    /// Goes from the last place to the first one and starts again
    pub fn repeat(mut self) -> Self {
        self.way = match self.way {
            Way::Once(places) | Way::BackAndForth(places) => Way::Repeat(places),
            way => way,
        };
        self
    }

    /// Goes back the same way from the last place and starts again
    pub fn back_and_forth(mut self) -> Self {
        self.way = match self.way {
            Way::Once(places) | Way::Repeat(places) => Way::BackAndForth(places),
            way => way,
        };
        self
    }

    fn place(&self, step: usize) -> Option<Position> {
        match &self.way {
            Way::Once(places) => places.get(step).copied(),
            Way::Repeat(places) => places.get(step % places.len().max(1)).copied(),
            Way::BackAndForth(places) => {
                let last = places.len().saturating_sub(1);
                let step = step % (2 * last).max(1);
                places.get(step.min(2 * last - step.min(2 * last))).copied()
            }
            Way::Around((x, y, z), radius) => {
                // The root spreads the places evenly
                let distance = radius * random().sqrt();
                let angle = random() * std::f64::consts::TAU;
                Some((x + distance * angle.cos(), *y, z + distance * angle.sin()))
            }
        }
    }

    fn pause_after(&self, end: WalkEnd) -> Duration {
        let pause = match self.way {
            Way::Around(..) => self.pause.mul_f64(0.5 + random()),
            _ => self.pause,
        };
        if end == WalkEnd::Blocked {
            pause.max(BLOCKED_PAUSE)
        } else {
            pause
        }
    }

    const fn area(&self) -> Option<WalkArea> {
        match self.way {
            Way::Around(center, radius) => Some(WalkArea { center, radius }),
            _ => None,
        }
    }
}

/// From 0 to 1
fn random() -> f64 {
    f64::from(RandomState::new().hash_one(0) as u32) / f64::from(u32::MAX)
}

/// The way that an [`SpawnedNpc`] is on
///
/// Await it to know how it ended. The NPC walks just the same if you do not
pub struct Walk(Arc<Slot<WalkEnd>>);

impl Future for Walk {
    type Output = WalkEnd;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<WalkEnd> {
        self.0.poll(context)
    }
}

pub(super) struct Walking {
    pub speed: f64,
    current: Mutex<Option<Arc<Slot<WalkEnd>>>>,
    is_paused: AtomicBool,
    /// How many players it says its lines to
    talks: AtomicU32,
    /// How many closures of a click run that have not sent it anywhere
    clicks: AtomicU32,
    /// How many ways it had so far
    ways: AtomicU32,
}

impl Walking {
    pub const fn new(speed: f64) -> Self {
        Self {
            speed,
            current: Mutex::new(None),
            is_paused: AtomicBool::new(false),
            talks: AtomicU32::new(0),
            clicks: AtomicU32::new(0),
            ways: AtomicU32::new(0),
        }
    }

    fn stands_still(&self) -> bool {
        self.is_paused.load(Relaxed)
            || self.talks.load(Relaxed) > 0
            || self.clicks.load(Relaxed) > 0
    }

    fn begin(&self, stop: Stop) {
        match stop {
            Stop::Talk => self.talks.fetch_add(1, Relaxed),
            Stop::Click(_) => self.clicks.fetch_add(1, Relaxed),
        };
    }

    fn end(&self, stop: Stop) {
        match stop {
            Stop::Talk => {
                self.talks.fetch_sub(1, Relaxed);
            }
            Stop::Click(way) if way == self.ways.load(Relaxed) => {
                self.clicks.fetch_sub(1, Relaxed);
            }
            Stop::Click(_) => {}
        }
    }

    /// The closure of a click may wait until this way ends, so it has to start
    fn leave_clicks(&self) {
        self.ways.fetch_add(1, Relaxed);
        self.clicks.store(0, Relaxed);
    }

    fn is_current(&self, walk: &Arc<Slot<WalkEnd>>) -> bool {
        (lock(&self.current).as_ref()).is_some_and(|current| Arc::ptr_eq(current, walk))
    }

    /// Ends the walk before
    fn replace(&self, walk: Option<Arc<Slot<WalkEnd>>>) -> bool {
        let before = std::mem::replace(&mut *lock(&self.current), walk);
        let was_walking = before.is_some();
        if let Some(before) = before {
            before.fill(WalkEnd::Stopped);
        }
        was_walking
    }
}

/// Why it stands still
#[derive(Clone, Copy)]
enum Stop {
    Talk,
    /// The number of the last way before the click
    Click(u32),
}

/// It stands still for as long as this exists
pub(super) struct Standing(Arc<State>, Stop);

impl Standing {
    pub fn talk(npc: &SpawnedNpc) -> Self {
        Self::new(npc, Stop::Talk)
    }

    /// Until the closure of the click sends it somewhere
    pub fn click(npc: &SpawnedNpc) -> Self {
        Self::new(npc, Stop::Click(npc.0.walking.ways.load(Relaxed)))
    }

    fn new(npc: &SpawnedNpc, stop: Stop) -> Self {
        npc.0.change_walking(|walking| walking.begin(stop));
        Self(Arc::clone(&npc.0), stop)
    }
}

impl Drop for Standing {
    fn drop(&mut self) {
        self.0.change_walking(|walking| walking.end(self.1));
    }
}

impl State {
    fn change_walking(&self, change: impl FnOnce(&Walking)) {
        let before = self.walking.stands_still();
        change(&self.walking);
        let stands_still = self.walking.stands_still();
        if before != stands_still && lock(&self.walking.current).is_some() {
            walking::set_paused(&self.entity(), stands_still);
        }
    }
}

enum Goal {
    Place(Position, Option<WalkArea>),
    Entity(Arc<Entity>, f64),
}

/// # Walking
#[expect(
    clippy::must_use_candidate,
    reason = "it walks as well if nobody waits for it"
)]
impl SpawnedNpc {
    /// Walks to a place in the same world
    ///
    /// ```rust,ignore
    /// if guide.walk_to((20.5, 64.0, 3.5)).await == WalkEnd::Arrived {
    ///     guide.talk_to(&player);
    /// }
    /// ```
    ///
    /// Something new that it has to do, such as another call of this, ends the way before
    pub fn walk_to(&self, position: Position) -> Walk {
        self.walk(Route::new([position]))
    }

    /// Walks a route. It ends as the way to the last place does, if it has a last one
    pub fn walk(&self, route: Route) -> Walk {
        let npc = self.clone();
        self.start(async move |walk| {
            let mut end = WalkEnd::Arrived;
            let mut step = 0;
            while let Some(place) = route.place(step) {
                if step > 0 {
                    let pause = route.pause_after(end);
                    if !pause.is_zero() {
                        scheduler::wait(pause).await;
                    }
                }
                end = npc.go(&Goal::Place(place, route.area()), &walk).await;
                if end == WalkEnd::Stopped {
                    break;
                }
                step += 1;
            }
            end
        })
    }

    /// Strolls around where it stands now, see [`Route::around`]
    pub fn wander(&self, radius: f64) -> Walk {
        self.walk(Route::around(self.entity().get_position(), radius))
    }

    /// Walks behind an entity and stays about this many blocks away
    ///
    /// ```rust,ignore
    /// dog.follow(player.as_entity(), 3.0);
    /// ```
    ///
    /// It ends when the entity is gone or in another world. A player has to be found again after
    /// they died
    pub fn follow(&self, entity: impl Into<Arc<Entity>>, distance: f64) -> Walk {
        let npc = self.clone();
        let goal = Goal::Entity(entity.into(), distance);
        self.start(async move |walk| npc.go(&goal, &walk).await)
    }

    /// Ends what it does and lets it stand still
    pub fn stop_walking(&self) {
        if self.0.walking.replace(None) {
            walking::stop(&self.entity());
        }
    }

    /// Lets it stand still until [`continue_walking`](Self::continue_walking)
    ///
    /// It does so by itself while it says its lines and while the closure of
    /// [`on_click`](super::Npc::on_click) runs, unless that sends it somewhere
    pub fn pause_walking(&self) {
        self.set_paused(true);
    }

    pub fn continue_walking(&self) {
        self.set_paused(false);
    }

    fn set_paused(&self, is_paused: bool) {
        (self.0).change_walking(|walking| walking.is_paused.store(is_paused, Relaxed));
    }

    fn start<F>(&self, way: impl FnOnce(Arc<Slot<WalkEnd>>) -> F) -> Walk
    where
        F: Future<Output = WalkEnd> + 'static,
    {
        let walk = Arc::new(Slot::new());
        self.0.walking.replace(Some(walk.clone()));
        self.0.walking.leave_clicks();
        let (npc, way) = (self.clone(), way(walk.clone()));
        let started = walk.clone();
        scheduler::spawn(async move {
            let end = way.await;
            if npc.0.walking.is_current(&started) {
                *lock(&npc.0.walking.current) = None;
            }
            started.fill(end);
        });
        Walk(walk)
    }

    async fn go(&self, goal: &Goal, walk: &Arc<Slot<WalkEnd>>) -> WalkEnd {
        while self.0.walking.is_current(walk) {
            let entity = self.entity();
            let options = |area| WalkOptions {
                speed: self.0.walking.speed,
                paused: self.0.walking.stands_still(),
                area,
            };
            let end = match goal {
                Goal::Place(place, area) => walking::walk_to(&entity, *place, options(*area)).await,
                Goal::Entity(followed, distance) => {
                    walking::follow(&entity, followed, *distance, options(None)).await
                }
            };
            let end = end.unwrap_or_else(|error| {
                tracing::warn!("The NPC {} cannot walk: {error}", self.id());
                WalkEnd::Stopped
            });
            // The chunk of one in the world may only be unloaded.
            if end != WalkEnd::Stopped || !self.0.is_in_world || entity.is_valid() {
                return end;
            }
            while self.0.walking.is_current(walk) && !self.entity().is_valid() {
                scheduler::wait(RELOAD_PAUSE).await;
            }
        }
        WalkEnd::Stopped
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps(route: &Route, count: usize) -> Vec<f64> {
        (0..count)
            .map_while(|step| route.place(step))
            .map(|(x, ..)| x)
            .collect()
    }

    #[test]
    fn a_route_goes_on_as_it_says() {
        let route = || Route::new([1.0, 2.0, 3.0].map(|x| (x, 0.0, 0.0)));
        assert_eq!(steps(&route(), 8), [1.0, 2.0, 3.0]);
        assert_eq!(steps(&route().repeat(), 5), [1.0, 2.0, 3.0, 1.0, 2.0]);
        assert_eq!(
            steps(&route().back_and_forth(), 7),
            [1.0, 2.0, 3.0, 2.0, 1.0, 2.0, 3.0]
        );
        for (places, count) in [(vec![], 0), (vec![(1.0, 0.0, 0.0)], 3)] {
            let route = Route::new(places);
            assert_eq!(steps(&route.clone().repeat(), 3).len(), count);
            assert_eq!(steps(&route.back_and_forth(), 3).len(), count);
        }
    }

    #[test]
    fn random_places_are_all_over_the_circle_and_not_outside() {
        let route = Route::around((100.0, 64.0, -50.0), 8.0);
        let offsets: Vec<(f64, f64)> = (0..400)
            .filter_map(|step| route.place(step))
            .map(|(x, _, z)| (x - 100.0, z + 50.0))
            .collect();
        assert!(offsets.iter().all(|(x, z)| x.hypot(*z) <= 8.001));
        for (x, z) in [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
            assert!((offsets.iter()).any(|offset| offset.0 * x > 2.0 && offset.1 * z > 2.0));
        }
    }

    #[test]
    fn it_does_not_search_again_at_once_when_it_is_blocked() {
        let route = Route::new([(1.0, 0.0, 0.0)]).repeat();
        assert_eq!(route.pause_after(WalkEnd::Arrived), Duration::ZERO);
        assert_eq!(route.pause_after(WalkEnd::Blocked), BLOCKED_PAUSE);
    }

    #[test]
    fn a_click_stops_it_until_its_closure_sends_it_somewhere() {
        let walking = Walking::new(1.0);
        let click = || Stop::Click(walking.ways.load(Relaxed));
        let (first, second) = (click(), click());
        walking.begin(first);
        walking.begin(second);
        walking.end(first);
        assert!(walking.stands_still());
        walking.leave_clicks();
        assert!(!walking.stands_still());

        // The end of the closure does not count for the click after it
        let third = click();
        walking.begin(third);
        walking.end(second);
        assert!(walking.stands_still());
        walking.end(third);
        assert!(!walking.stands_still());

        // It says its lines before it goes
        walking.begin(Stop::Talk);
        walking.leave_clicks();
        assert!(walking.stands_still());
        walking.end(Stop::Talk);
        assert!(!walking.stands_still());
    }
}
