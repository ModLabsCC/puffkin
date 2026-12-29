//! Lets a mannequin walk with the path finding and the movement of mobs.

use std::sync::{
    Arc, Mutex, MutexGuard, PoisonError, Weak,
    atomic::{AtomicBool, Ordering::Relaxed},
};

use crossbeam::queue::SegQueue;
use puffkin_util::math::{position::BlockPos, vector3::Vector3, yaw_towards};
use tokio::sync::oneshot;
use uuid::Uuid;

use super::MannequinEntity;
use crate::{
    block::common::doors,
    entity::{
        Entity, EntityBase,
        ai::{
            control::move_control::MoveControl,
            pathfinder::{GroundPathNavigation, PathNavigationTrait, node::PathType, path::Path},
        },
    },
    world::World,
};

/// How far one search looks for a way. A place further away takes several.
const SEARCH_RANGE: f32 = 48.0;
const TICKS_BETWEEN_SEARCHES: u32 = 20;
/// How often it may get stuck on the way to a place before it gives up.
const MAX_FAILURES: u32 = 3;

/// Vanilla `Abilities.walkingSpeed`.
const WALKING_SPEED: f64 = 0.1;
/// Vanilla `LivingEntity.INPUT_FRICTION`, which slows a player down as well.
const INPUT: f64 = 0.98;
/// How much faster it is while somebody it follows is far ahead.
const CATCH_UP_SPEED: f64 = 1.3;
const CATCH_UP_DISTANCE: f64 = 4.0;
/// Somebody it follows can go this much further before it starts again.
const FOLLOW_SLACK: f64 = 1.5;

/// The end of a path is the middle of a block. From here on it goes straight to the exact place.
const LAST_LEG: f64 = 1.5;
const LAST_STEP: f64 = 0.25;
const MAX_LAST_LEG_TICKS: u32 = 20;
/// A path to a place in the air ends on the ground below it.
const MAX_HEIGHT_ABOVE_PATH: f64 = 1.5;

/// `DoorInteractGoal` opens a door within this distance.
const DOOR_REACH: f64 = 1.5;
const DOOR_PASSED: f64 = 1.2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalkEnd {
    Arrived,
    /// It is as close as it can get.
    Blocked,
    /// It got another order, or it or the one it followed is gone.
    Stopped,
}

pub enum Destination {
    Place(Vector3<f64>),
    /// Goes on until it is stopped, and stays this many blocks away.
    Entity(Arc<dyn EntityBase>, f64),
}

pub struct WalkOrder {
    pub destination: Destination,
    /// 1 is the speed of a player who walks.
    pub speed: f64,
    /// Whether it waits until [`MannequinEntity::pause_walking`] lets it go.
    pub is_paused: bool,
    /// It does not leave this radius around a block, and does not swim there.
    pub area: Option<(BlockPos, f64)>,
}

impl WalkOrder {
    /// Whether the one it follows is gone.
    fn is_over(&self, world: &World) -> bool {
        let Destination::Entity(followed, _) = &self.destination else {
            return false;
        };
        let followed = followed.get_entity();
        followed.is_removed() || followed.world.load().uuid != world.uuid
    }
}

#[derive(Default)]
pub(super) struct Walker {
    walk: Mutex<Option<Walk>>,
    is_paused: AtomicBool,
    is_moving: AtomicBool,
    changed_blocks: SegQueue<BlockPos>,
    /// Whether blocks changed while it stood still.
    has_old_path: AtomicBool,
}

struct Walk {
    world: Uuid,
    order: Option<(WalkOrder, oneshot::Sender<WalkEnd>)>,
    navigation: GroundPathNavigation,
    /// Where the last step ended. It is somewhere else after a teleport.
    position: Vector3<f64>,
    /// Whether the last path led to the place.
    is_last_leg: bool,
    /// The distance to the place at the end of the last path.
    closest: f32,
    failures: u32,
    ticks_until_search: u32,
    last_leg_ticks: u32,
    is_close_enough: bool,
    opened_door: Option<BlockPos>,
}

struct Heading {
    position: Vector3<f64>,
    speed: f64,
}

/// The mannequins of a world that walk.
#[derive(Default)]
pub struct Walkers(Mutex<Vec<Weak<MannequinEntity>>>);

impl Walkers {
    fn lock(&self) -> MutexGuard<'_, Vec<Weak<MannequinEntity>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn add(&self, mannequin: &Weak<MannequinEntity>) {
        let mut walkers = self.lock();
        if !walkers.iter().any(|walker| walker.ptr_eq(mannequin)) {
            walkers.push(mannequin.clone());
        }
    }

    pub(crate) fn tick(&self, world: &Arc<World>) {
        let walkers = self.lock().clone();
        if walkers.is_empty() {
            return;
        }
        for mannequin in walkers.iter().filter_map(Weak::upgrade) {
            mannequin.tick_walk(world);
        }
        self.lock().retain(|walker| {
            (walker.upgrade()).is_some_and(|mannequin| {
                (mannequin.walker.lock().as_ref()).is_some_and(|walk| walk.world == world.uuid)
            })
        });
    }

    /// As mobs hear of a block that may be in the way now.
    pub(crate) fn on_block_changed(&self, position: BlockPos) {
        for mannequin in self.lock().iter().filter_map(Weak::upgrade) {
            let walker = &mannequin.walker;
            if walker.is_moving() {
                walker.changed_blocks.push(position);
            } else {
                walker.has_old_path.store(true, Relaxed);
            }
        }
    }
}

impl Walker {
    fn lock(&self) -> MutexGuard<'_, Option<Walk>> {
        self.walk.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn is_moving(&self) -> bool {
        self.is_moving.load(Relaxed)
    }
}

impl Walk {
    fn new(world: Uuid, position: Vector3<f64>) -> Self {
        let mut navigation = GroundPathNavigation::new();
        navigation.set_can_float(true);
        navigation.set_can_open_doors(true);
        navigation.set_required_path_length(SEARCH_RANGE);
        Self {
            world,
            order: None,
            navigation,
            position,
            is_last_leg: false,
            closest: f32::MAX,
            failures: 0,
            ticks_until_search: 0,
            last_leg_ticks: 0,
            is_close_enough: false,
            opened_door: None,
        }
    }

    fn start(&mut self, order: WalkOrder, end: oneshot::Sender<WalkEnd>) {
        // One that strolls around stays dry. Everyone else swims if no other way is as short.
        let water = if order.area.is_some() { -1.0 } else { 8.0 };
        (self.navigation).set_pathfinding_malus(PathType::Water, water);
        let limit = order.area.map(|(home, radius)| (home, radius * radius));
        self.navigation.set_home_distance_limit(limit);
        self.order = Some((order, end));
        self.is_close_enough = false;
        self.search_again();
        self.failures = 0;
        self.ticks_until_search = 0;
    }

    fn search_again(&mut self) {
        self.navigation.stop();
        self.is_last_leg = false;
        self.last_leg_ticks = 0;
        self.closest = f32::MAX;
    }

    fn end(&mut self, end: WalkEnd) {
        self.navigation.stop();
        if let Some((_, sender)) = self.order.take() {
            // The plugin may be gone.
            let _ = sender.send(end);
        }
    }

    /// Where it goes in this tick, if anywhere.
    fn heading(&mut self, mannequin: &MannequinEntity) -> Option<Heading> {
        let position = mannequin.get_entity().pos.load();
        if self.position.squared_distance_to_vec(&position) > 1.0 {
            self.search_again();
        }
        let (order, _) = self.order.as_ref()?;
        let speed = order.speed;
        match &order.destination {
            Destination::Place(place) => {
                let place = *place;
                (self.towards(mannequin, place)).map(|position| Heading { position, speed })
            }
            Destination::Entity(followed, distance) => {
                let (place, distance) = (followed.get_entity().pos.load(), *distance);
                let ahead = (place - position).length();
                let slack = if self.is_close_enough {
                    FOLLOW_SLACK
                } else {
                    0.0
                };
                self.is_close_enough = ahead <= distance + slack;
                if self.is_close_enough {
                    self.search_again();
                    return None;
                }
                let is_far = ahead > distance + CATCH_UP_DISTANCE;
                let speed = speed * if is_far { CATCH_UP_SPEED } else { 1.0 };
                (self.after(mannequin, place)).map(|position| Heading { position, speed })
            }
        }
    }

    fn towards(
        &mut self,
        mannequin: &MannequinEntity,
        place: Vector3<f64>,
    ) -> Option<Vector3<f64>> {
        let living = &mannequin.living_entity;
        if self.navigation.is_in_progress() {
            let path = self.navigation.get_path();
            let leads_there = path.is_some_and(Path::can_reach);
            let end = path.and_then(Path::get_end_node).map(|node| node.pos);
            if let Some(next) = self.navigation.tick(living) {
                return Some(next.position);
            }
            let position = living.entity.pos.load();
            let is_at_end = end.is_some_and(|end| {
                (end.to_centered_f64() - position).horizontal_length() < LAST_LEG
            });
            self.is_last_leg = is_at_end && leads_there;
            if !is_at_end {
                self.failures += 1;
                self.closest = f32::MAX;
                self.ticks_until_search = TICKS_BETWEEN_SEARCHES;
            }
        }
        if self.is_last_leg {
            return self.last_leg(mannequin, place);
        }
        if self.failures >= MAX_FAILURES {
            self.end(WalkEnd::Blocked);
            return None;
        }
        if self.ticks_until_search > 0 {
            self.ticks_until_search -= 1;
            return None;
        }
        let path = self.navigation.create_path(living, place, 0);
        let rest = path.as_ref().map_or(f32::MAX, Path::get_dist_to_target);
        let is_closer = rest < self.closest;
        self.closest = rest;
        if !is_closer || !self.navigation.move_to_path(path, 1.0, living) {
            // It may stand on the block of the place already.
            self.is_last_leg = rest == 0.0;
            if !self.is_last_leg {
                self.end(WalkEnd::Blocked);
            }
            return None;
        }
        self.navigation.tick(living).map(|next| next.position)
    }

    fn last_leg(
        &mut self,
        mannequin: &MannequinEntity,
        place: Vector3<f64>,
    ) -> Option<Vector3<f64>> {
        let entity = mannequin.get_entity();
        let rest = place - entity.pos.load();
        self.last_leg_ticks += 1;
        if rest.horizontal_length() > LAST_STEP && self.last_leg_ticks < MAX_LAST_LEG_TICKS {
            return Some(place - Vector3::new(0.0, rest.y, 0.0));
        }
        if rest.horizontal_length() <= LAST_STEP {
            entity.move_entity(mannequin, Vector3::new(rest.x, 0.0, rest.z));
        }
        self.end(if rest.y.abs() > MAX_HEIGHT_ABOVE_PATH {
            WalkEnd::Blocked
        } else {
            WalkEnd::Arrived
        });
        None
    }

    fn after(&mut self, mannequin: &MannequinEntity, place: Vector3<f64>) -> Option<Vector3<f64>> {
        let living = &mannequin.living_entity;
        self.ticks_until_search = self.ticks_until_search.saturating_sub(1);
        if self.ticks_until_search == 0 {
            self.ticks_until_search = TICKS_BETWEEN_SEARCHES / 2;
            let path = self.navigation.create_path(living, place, 1);
            self.navigation.move_to_path(path, 1.0, living);
        }
        self.navigation.tick(living).map(|next| next.position)
    }

    fn renew_path(&mut self, mannequin: &MannequinEntity) {
        let living = &mannequin.living_entity;
        let mut is_old = mannequin.walker.has_old_path.swap(false, Relaxed);
        while let Some(position) = mannequin.walker.changed_blocks.pop() {
            is_old |= self.navigation.should_recompute_path(living, position);
        }
        if is_old {
            self.navigation.recompute_path(living);
        }
    }

    /// Opens a wooden door that it bumps into and closes it again behind it.
    fn use_doors(&mut self, entity: &Entity, world: &Arc<World>) {
        let position = entity.pos.load();
        let distance = |door: &BlockPos| (door.to_centered_f64() - position).horizontal_length();
        let path = self.navigation.get_path();
        let mut ahead = path.into_iter().flat_map(|path| {
            let next = path.get_next_node_index();
            (next..=next + 1).filter_map(|index| path.get_node_pos(index))
        });
        if let Some(door) = self.opened_door {
            if distance(&door) > DOOR_PASSED && !ahead.any(|node| node == door) {
                doors::set_open(world, &door, false);
                self.opened_door = None;
            }
            return;
        }
        if !entity.horizontal_collision.load(Relaxed) {
            return;
        }
        let door = ahead.find(|node| {
            distance(node) <= DOOR_REACH
                && doors::is_wooden_door(world, node)
                && !doors::is_open(world, node)
        });
        if let Some(door) = door {
            doors::set_open(world, &door, true);
            self.opened_door = Some(door);
        }
    }
}

impl MannequinEntity {
    /// Walks while players see it. The order before this one ends, and so does this one when nobody
    /// waits for its end any more.
    pub fn walk(&self, order: WalkOrder) -> oneshot::Receiver<WalkEnd> {
        let entity = self.get_entity();
        let world = entity.world.load();
        let (end, ended) = oneshot::channel();
        self.pause_walking(order.is_paused);
        let mut walk = self.walker.lock();
        walk.take_if(|walk| walk.world != world.uuid);
        walk.get_or_insert_with(|| Walk::new(world.uuid, entity.pos.load()))
            .start(order, end);
        drop(walk);
        world.walkers.add(&self.this);
        ended
    }

    pub fn stop_walking(&self) {
        if let Some(walk) = &mut *self.walker.lock() {
            walk.end(WalkEnd::Stopped);
        }
    }

    /// Lets it stand still until it goes on with the same order.
    pub fn pause_walking(&self, is_paused: bool) {
        self.walker.is_paused.store(is_paused, Relaxed);
    }

    #[must_use]
    pub fn is_walking(&self) -> bool {
        self.walker.is_moving()
    }

    fn tick_walk(&self, world: &Arc<World>) {
        let entity = self.get_entity();
        let mut state = self.walker.lock();
        let Some(walk) = &mut *state else {
            return;
        };
        if entity.is_removed() || walk.world != entity.world.load().uuid {
            self.walker.is_moving.store(false, Relaxed);
            *state = None;
            return;
        }
        if (walk.order.as_ref()).is_some_and(|(order, end)| end.is_closed() || order.is_over(world))
        {
            walk.end(WalkEnd::Stopped);
        }
        if !(world.entity_tracker).is_tracked_by_any_player(entity.entity_id) {
            self.stand_still();
            return;
        }
        let has_footing = entity.on_ground.load(Relaxed) || entity.is_in_liquid();
        let heading = if !self.walker.is_paused.load(Relaxed)
            && (has_footing || walk.navigation.is_in_progress())
        {
            walk.renew_path(self);
            walk.heading(self)
        } else {
            None
        };
        if heading.is_none() && has_footing {
            self.stand_still();
            walk.use_doors(entity, world);
            if walk.order.is_none() && walk.opened_door.is_none() {
                *state = None;
            }
            return;
        }
        self.walker.is_moving.store(true, Relaxed);
        self.step(heading.as_ref());
        walk.position = entity.pos.load();
        walk.use_doors(entity, world);
        if walk.position.y < f64::from(world.get_bottom_y()) {
            walk.end(WalkEnd::Blocked);
            self.stand_still();
            *state = None;
        }
    }

    fn stand_still(&self) {
        if self.walker.is_moving.swap(false, Relaxed) {
            self.get_entity().velocity.store(Vector3::default());
            self.living_entity.movement_input.store(Vector3::default());
            self.living_entity.jumping.store(false, Relaxed);
        }
    }

    /// One tick of `LivingEntity.aiStep`. It falls if it has nowhere to go.
    fn step(&self, heading: Option<&Heading>) {
        let living = &self.living_entity;
        let entity = &living.entity;
        entity.update_fluid_interaction(self);
        entity.check_zero_velo();

        let floats = entity.water_height.load() > living.get_swim_height()
            || entity.touching_lava.load(Relaxed);
        let mut jumps = floats;
        let input = if let Some(Heading { position, speed }) = heading {
            let offset = *position - entity.pos.load();
            let yaw = yaw_towards(offset.x, offset.z);
            let yaw = MoveControl::rotlerp(entity.yaw.load(), yaw, MoveControl::MAX_TURN);
            entity.set_rotation(yaw, 0.0);
            entity.head_yaw.store(yaw);
            living.set_speed((WALKING_SPEED * speed) as f32);
            jumps |= MoveControl::needs_jump(living, offset);
            INPUT
        } else {
            0.0
        };
        living.movement_input.store(Vector3::new(0.0, 0.0, input));
        living.jumping.store(jumps, Relaxed);
        if floats {
            let velocity = entity.velocity.load();
            (entity.velocity).store(velocity.add_raw(0.0, f64::from(0.04f32), 0.0));
        } else if jumps && entity.on_ground.load(Relaxed) {
            living.jump(self);
        }
        living.travel(self);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use puffkin_data::{
        Block,
        block_properties::{DoubleBlockHalf, HorizontalFacing},
        dimension::Dimension,
        entity::EntityType,
    };
    use puffkin_util::math::vector2::Vector2;
    use puffkin_world::{chunk::ChunkData, world::BlockFlags};
    use tokio::sync::oneshot::error::TryRecvError;

    use super::*;
    use crate::{
        entity::player::Player,
        server::Server,
        test_support::{java_sound_recipient, server},
    };

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const FLOOR: i32 = 63;

    /// A floor with a mannequin that only players see, and one player who sees it.
    struct Stage {
        server: Arc<Server>,
        world: Arc<World>,
        mannequin: Arc<MannequinEntity>,
        viewer: Option<(Arc<Player>, tokio::io::DuplexStream)>,
        _folder: tempfile::TempDir,
    }

    impl Stage {
        async fn new(is_seen: bool) -> Result<Self, Box<dyn std::error::Error>> {
            let folder = tempfile::tempdir()?;
            let server = server(&folder).await?;
            let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
            for x in -1..=5 {
                for z in -1..=1 {
                    let chunk = ChunkData::empty_sync(x, z);
                    for (x, z) in (0..16).flat_map(|x| (0..16).map(move |z| (x, z))) {
                        chunk.set_block_absolute_y(x, FLOOR, z, Block::STONE.default_state.id);
                    }
                    (world.level.loaded_chunks).insert(Vector2::new(x, z), chunk);
                }
            }
            // Changes in other chunks reach nobody.
            let loaded = (world.level.loaded_chunks.iter()).map(|chunk| *chunk.key());
            *(world.active_chunks.write()).unwrap_or_else(PoisonError::into_inner) =
                Arc::new(loaded.collect());
            let start = Vector3::new(0.5, 64.0, 0.5);
            let mannequin =
                MannequinEntity::new(Entity::new(world.clone(), start, &EntityType::MANNEQUIN));
            let entity: Arc<dyn EntityBase> = mannequin.clone();
            entity.get_entity().set_has_no_gravity(true);
            world.show_entity(&entity);
            let mut stage = Self {
                server,
                world,
                mannequin,
                viewer: None,
                _folder: folder,
            };
            if is_seen {
                stage.show()?;
            }
            Ok(stage)
        }

        fn show(&mut self) -> TestResult {
            let (viewer, peer) = java_sound_recipient(&self.server, &self.world, "Viewer")?;
            let id = self.mannequin.get_entity().entity_id;
            let tracked = (self.world.entity_tracker.get_tracked_entity(id)).ok_or("Not shown")?;
            tracked.add_pairing(&viewer);
            self.viewer = Some((viewer, peer));
            Ok(())
        }

        fn set(&self, x: i32, y: i32, z: i32, block: &Block) {
            self.world.set_block_state(
                &BlockPos::new(x, y, z),
                block.default_state.id,
                BlockFlags::NOTIFY_LISTENERS | BlockFlags::UPDATE_KNOWN_SHAPE,
            );
        }

        fn wall(&self, x: i32, z: impl Iterator<Item = i32>) {
            for z in z {
                self.set(x, 64, z, &Block::STONE);
                self.set(x, 65, z, &Block::STONE);
            }
        }

        fn walk_to(&self, x: f64, y: f64, z: f64) -> oneshot::Receiver<WalkEnd> {
            self.mannequin.walk(WalkOrder {
                destination: Destination::Place(Vector3::new(x, y, z)),
                speed: 1.0,
                is_paused: false,
                area: None,
            })
        }

        fn position(&self) -> Vector3<f64> {
            self.mannequin.get_entity().pos.load()
        }

        fn tick(&self, ticks: u32) {
            for _ in 0..ticks {
                let age = &self.world.level_time.published().world_age;
                age.fetch_add(1, Relaxed);
                self.world.walkers.tick(&self.world);
            }
        }

        /// Ticks until the way ends, and calls `each_tick` in between.
        fn finish(
            &self,
            mut end: oneshot::Receiver<WalkEnd>,
            mut each_tick: impl FnMut(Vector3<f64>),
        ) -> Result<(WalkEnd, u32), Box<dyn std::error::Error>> {
            for tick in 0..1200 {
                self.tick(1);
                each_tick(self.position());
                match end.try_recv() {
                    Ok(end) => return Ok((end, tick)),
                    Err(TryRecvError::Empty) => {}
                    Err(TryRecvError::Closed) => return Err("Nobody said how it ended".into()),
                }
            }
            Err(format!("It is still at {:?}", self.position()).into())
        }

        async fn close(self) {
            let _ = tokio::time::timeout(Duration::from_secs(5), self.server.shutdown()).await;
        }
    }

    #[tokio::test]
    async fn it_walks_around_a_wall_to_the_exact_place() -> TestResult {
        let stage = Stage::new(true).await?;
        stage.wall(4, -4..=4);
        let end = stage.walk_to(8.2, 64.0, 0.7);
        let mut last = stage.position();
        let (end, ticks) = stage.finish(end, |position| {
            let step = (position - last).length();
            assert!(step < 0.5, "it jumped {step} blocks to {position:?}");
            last = position;
        })?;
        assert_eq!(end, WalkEnd::Arrived);
        assert_eq!(stage.position(), Vector3::new(8.2, 64.0, 0.7));
        // A player walks 4.3 blocks in a second. The way has about 14.
        assert!((55..100).contains(&ticks), "{ticks}");
        stage.tick(1);
        assert!(!stage.mannequin.is_walking());
        assert!(stage.world.walkers.lock().is_empty());

        // It is there already.
        let end = stage.walk_to(8.4, 64.0, 0.6);
        assert_eq!(stage.finish(end, |_| ())?.0, WalkEnd::Arrived);
        stage.close().await;
        Ok(())
    }

    #[tokio::test]
    async fn it_says_when_it_cannot_get_there() -> TestResult {
        let stage = Stage::new(true).await?;
        for (x, z) in (5..=9).flat_map(|x| (-2..=2).map(move |z| (x, z))) {
            if x == 5 || x == 9 || z == -2 || z == 2 {
                stage.wall(x, z..=z);
            }
        }
        let end = stage.walk_to(7.5, 64.0, 0.5);
        assert_eq!(stage.finish(end, |_| ())?.0, WalkEnd::Blocked);
        let closest = stage.position();
        assert!(closest.x > 3.0, "it is only at {closest:?}");

        let end = stage.walk_to(0.5, 74.0, 0.5);
        assert_eq!(stage.finish(end, |_| ())?.0, WalkEnd::Blocked);
        assert_eq!(stage.position(), Vector3::new(0.5, 64.0, 0.5));
        stage.close().await;
        Ok(())
    }

    #[tokio::test]
    async fn it_takes_steps_and_water_and_far_places() -> TestResult {
        let stage = Stage::new(true).await?;
        for z in -16..32 {
            stage.set(3, 64, z, &Block::STONE);
            stage.set(4, 64, z, &Block::STONE_SLAB);
            for x in 8..=11 {
                stage.set(x, FLOOR - 1, z, &Block::STONE);
                stage.set(x, FLOOR, z, &Block::WATER);
            }
        }
        let end = stage.walk_to(80.5, 64.0, 3.5);
        let mut highest = f64::MIN;
        let (end, _) = stage.finish(end, |position| highest = highest.max(position.y))?;
        assert_eq!(end, WalkEnd::Arrived);
        assert!(highest >= 65.0, "it never got higher than {highest}");
        assert_eq!(stage.position(), Vector3::new(80.5, 64.0, 3.5));
        stage.close().await;
        Ok(())
    }

    #[tokio::test]
    async fn it_waits_until_someone_sees_it() -> TestResult {
        let mut stage = Stage::new(false).await?;
        let start = stage.position();
        let end = stage.walk_to(3.5, 64.0, 0.5);
        stage.tick(40);
        assert_eq!(stage.position(), start);
        assert!(!stage.mannequin.is_walking());
        stage.show()?;
        assert_eq!(stage.finish(end, |_| ())?.0, WalkEnd::Arrived);
        stage.close().await;
        Ok(())
    }

    #[tokio::test]
    async fn it_can_be_paused_stopped_and_sent_elsewhere() -> TestResult {
        let stage = Stage::new(true).await?;
        let mut first = stage.walk_to(20.5, 64.0, 0.5);
        stage.tick(20);
        assert!(stage.mannequin.is_walking());
        stage.mannequin.pause_walking(true);
        stage.tick(20);
        let paused = stage.position();
        assert!(!stage.mannequin.is_walking());
        stage.tick(20);
        assert_eq!(stage.position(), paused);
        assert_eq!(first.try_recv(), Err(TryRecvError::Empty));

        // A wall that comes meanwhile
        let wall = paused.x as i32 + 3;
        stage.wall(wall, -3..=3);
        assert!(stage.mannequin.walker.changed_blocks.is_empty());
        stage.mannequin.pause_walking(false);
        stage.tick(20);
        assert!(stage.position().z.abs() > 1.0, "it goes to the wall");
        stage.tick(40);
        assert!(stage.position().x > f64::from(wall));
        let mut second = stage.walk_to(0.5, 64.0, 0.5);
        assert!(first.try_recv().is_err(), "the first order has to end");
        stage.tick(20);
        stage.mannequin.stop_walking();
        assert_eq!(second.try_recv(), Ok(WalkEnd::Stopped));
        stage.tick(2);
        assert!(!stage.mannequin.is_walking());

        // A plugin that is unloaded does not wait any more.
        drop(stage.walk_to(20.5, 64.0, 0.5));
        let before = stage.position();
        stage.tick(2);
        assert_eq!(stage.position(), before);
        assert!(stage.world.walkers.lock().is_empty());

        let mut third = stage.walk_to(20.5, 64.0, 0.5);
        stage.mannequin.get_entity().remove();
        stage.tick(1);
        assert_eq!(third.try_recv(), Err(TryRecvError::Closed));
        assert!(stage.world.walkers.lock().is_empty());
        stage.close().await;
        Ok(())
    }

    #[tokio::test]
    async fn it_follows_at_a_distance() -> TestResult {
        let stage = Stage::new(true).await?;
        let place = Vector3::new(10.5, 64.0, 0.5);
        let followed = MannequinEntity::new(Entity::new(
            stage.world.clone(),
            place,
            &EntityType::MANNEQUIN,
        ));
        let mut end = stage.mannequin.walk(WalkOrder {
            destination: Destination::Entity(followed.clone(), 3.0),
            speed: 1.0,
            is_paused: false,
            area: None,
        });
        let distance = || {
            let ahead = followed.get_entity().pos.load() - stage.position();
            ahead.length()
        };
        stage.tick(100);
        assert!((1.5..=3.0).contains(&distance()), "{}", distance());
        let rest = stage.position();
        followed.get_entity().set_pos(place.add_raw(1.0, 0.0, 0.0));
        stage.tick(20);
        assert_eq!(stage.position(), rest, "a small step is no reason to move");
        followed.get_entity().set_pos(place.add_raw(12.0, 0.0, 0.0));
        stage.tick(100);
        assert!((1.5..=3.0).contains(&distance()), "{}", distance());
        assert_eq!(end.try_recv(), Err(TryRecvError::Empty));
        followed.get_entity().remove();
        stage.tick(1);
        assert_eq!(end.try_recv(), Ok(WalkEnd::Stopped));
        stage.close().await;
        Ok(())
    }

    #[tokio::test]
    async fn it_stays_in_its_area_and_out_of_water() -> TestResult {
        let stage = Stage::new(true).await?;
        let order = || WalkOrder {
            destination: Destination::Place(Vector3::new(5.5, 64.0, 0.5)),
            speed: 1.0,
            is_paused: false,
            area: Some((BlockPos::new(0, 64, 0), 7.0)),
        };
        stage.wall(3, -9..=9);
        let end = stage.mannequin.walk(order());
        let (end, _) = stage.finish(end, |position| {
            assert!(
                position.horizontal_length() < 8.5,
                "it went to {position:?}"
            );
        })?;
        assert_eq!(end, WalkEnd::Blocked);

        for z in -9..=9 {
            stage.set(3, 64, z, &Block::AIR);
            stage.set(3, 65, z, &Block::AIR);
            stage.set(3, FLOOR, z, &Block::WATER);
            stage.set(3, FLOOR - 1, z, &Block::STONE);
        }
        let end = stage.mannequin.walk(order());
        let (end, _) = stage.finish(end, |position| {
            assert!(position.y > 63.9, "it swims at {position:?}");
        })?;
        assert_eq!(end, WalkEnd::Blocked);
        stage.close().await;
        Ok(())
    }

    #[tokio::test]
    async fn it_opens_doors_and_closes_them_behind_it() -> TestResult {
        let stage = Stage::new(true).await?;
        stage.wall(4, (-14..=30).filter(|z| *z != 0));
        let door = BlockPos::new(4, 64, 0);
        let mut properties = doors::DoorProperties::default(&Block::OAK_DOOR);
        properties.facing = HorizontalFacing::East;
        for (position, half) in [
            (door, DoubleBlockHalf::Lower),
            (door.up(), DoubleBlockHalf::Upper),
        ] {
            properties.half = half;
            stage.world.set_block_state(
                &position,
                properties.to_state_id(&Block::OAK_DOOR),
                BlockFlags::SKIP_BLOCK_ADDED_CALLBACK | BlockFlags::UPDATE_KNOWN_SHAPE,
            );
        }
        let end = stage.walk_to(9.5, 64.0, 0.5);
        let mut was_open = false;
        let (end, _) = stage.finish(end, |_| was_open |= doors::is_open(&stage.world, &door))?;
        assert_eq!(end, WalkEnd::Arrived);
        assert!(was_open && !doors::is_open(&stage.world, &door));
        stage.close().await;
        Ok(())
    }
}
