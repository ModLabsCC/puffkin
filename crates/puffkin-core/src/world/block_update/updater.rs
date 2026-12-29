//! The update queue, vanilla `CollectingNeighborUpdater`.
//!
//! Updates queued while one runs go before its older siblings (depth first). The stacks live
//! per thread and keep their capacity, so a cascade doesn't allocate once warm. Entries name
//! their world by slot instead of holding an `Arc` each.

use std::cell::{Cell, RefCell};
use std::sync::{Arc, atomic::Ordering};

use arc_swap::{ArcSwap, Cache};

use puffkin_data::{Block, BlockDirection, BlockId, BlockStateId};
use puffkin_util::math::position::BlockPos;
use puffkin_world::world::BlockFlags;
use tracing::error;

use super::settled::Settled;
use crate::plugin::{
    HandlerMap,
    api::events::{Payload, block::block_physics::BlockPhysicsEvent},
};
use crate::world::World;

/// Default limit for Vanilla for updating neighbors
const MAX_CHAINED_UPDATES: usize = 1_000_000;

/// Vanilla `Block.UPDATE_LIMIT`: how deep shape updates may cause further shape updates.
pub const UPDATE_LIMIT: u16 = 512;

/// Positions derived from a direction aren't stored, to keep the queue small.
#[derive(Clone, Copy)]
enum UpdateKind {
    Neighbor {
        source_position: BlockPos,
        /// Direction from the source to the updated block; `None` updates the source itself.
        direction: Option<BlockDirection>,
        source_block: BlockId,
    },
    Shape {
        position: BlockPos,
        /// Direction to the neighbor whose shape changed.
        direction: BlockDirection,
        neighbor_state_id: BlockStateId,
        flags: BlockFlags,
        update_limit: u16,
    },
}

impl UpdateKind {
    fn position(&self) -> BlockPos {
        match *self {
            Self::Neighbor {
                source_position,
                direction,
                ..
            } => direction.map_or(source_position, |direction| {
                source_position.offset(direction.to_offset())
            }),
            Self::Shape { position, .. } => position,
        }
    }
}

/// Identity of the world an update belongs to.
trait SameWorld {
    fn same_world(&self, other: &Self) -> bool;
}

impl SameWorld for Arc<World> {
    fn same_world(&self, other: &Self) -> bool {
        Self::ptr_eq(self, other)
    }
}

#[derive(Clone, Copy)]
struct QueuedUpdate {
    /// Index into `UpdateStack::worlds`; 0 is the world that started the cascade.
    world: u8,
    kind: UpdateKind,
}

// Two entries per cache line.
const _: () = assert!(size_of::<QueuedUpdate>() <= 32);

struct UpdateStack<W> {
    worlds: Vec<W>,
    remaining: Vec<QueuedUpdate>,
    staged: Vec<QueuedUpdate>,
    submitted: usize,
    limit: usize,
    gave_up: bool,
    running: bool,
    /// In the world that started the cascade.
    settled: Settled,
}

impl<W: Clone + SameWorld> UpdateStack<W> {
    const fn new(limit: usize) -> Self {
        Self {
            worlds: Vec::new(),
            remaining: Vec::new(),
            staged: Vec::new(),
            submitted: 0,
            limit,
            gave_up: false,
            running: false,
            settled: Settled::new(),
        }
    }

    /// `None` once a cascade touches more worlds than a slot can name.
    fn world_slot(&mut self, world: &W) -> Option<u8> {
        if let Some(slot) = self.worlds.iter().position(|known| known.same_world(world)) {
            return u8::try_from(slot).ok();
        }
        let slot = u8::try_from(self.worlds.len()).ok()?;
        self.worlds.push(world.clone());
        Some(slot)
    }

    fn stage(&mut self, world: &W, mut kinds: impl Iterator<Item = UpdateKind>) {
        let Some(world) = self.world_slot(world) else {
            if let Some(kind) = kinds.next() {
                error!(
                    "block updates reached more than {} worlds in one cascade, updates at {} have been skipped",
                    u8::MAX as usize + 1,
                    kind.position()
                );
            }
            return;
        };
        for kind in kinds {
            if self.submitted >= self.limit {
                if !self.gave_up {
                    self.gave_up = true;
                    error!(
                        "block updates chained beyond {}, updates starting at {} have been skipped",
                        self.limit,
                        kind.position()
                    );
                }
                return;
            }
            self.submitted += 1;
            self.staged.push(QueuedUpdate { world, kind });
        }
    }

    fn promote_staged(&mut self) {
        // pass in newly submitted updates to be run before older siblings
        if !self.staged.is_empty() {
            self.remaining.extend(self.staged.drain(..).rev());
        }
    }

    fn next(&mut self) -> Option<QueuedUpdate> {
        self.promote_staged();
        self.remaining.pop()
    }

    /// Ends the cascade but keeps the buffers.
    fn reset(&mut self) {
        self.worlds.clear();
        self.remaining.clear();
        self.staged.clear();
        self.submitted = 0;
        self.gave_up = false;
        self.running = false;
    }
}

impl UpdateStack<Arc<World>> {
    /// The next update that can do something.
    fn next_effective(&mut self, root: &World) -> Option<QueuedUpdate> {
        loop {
            let update = self.next()?;
            let is_settled = update.world == 0
                && matches!(update.kind, UpdateKind::Neighbor { .. })
                && self.settled.contains(
                    &update.kind.position(),
                    root.block_changes.load(Ordering::Acquire),
                )
                && !physics_listeners(&root.plugin_handlers);
            if !is_settled {
                return Some(update);
            }
        }
    }

    /// The settled positions, if this cascade started in `world`.
    fn settled_in(&mut self, world: &World) -> Option<&mut Settled> {
        let root = self.worlds.first()?;
        (self.running && std::ptr::eq(Arc::as_ptr(root), world)).then_some(&mut self.settled)
    }
}

// allow each Rayon worker to drain its cascade
thread_local! {
    static PENDING_UPDATES: RefCell<UpdateStack<Arc<World>>> =
        const { RefCell::new(UpdateStack::new(MAX_CHAINED_UPDATES)) };
    /// Shape update limit of the update running on this thread.
    static SHAPE_LIMIT: Cell<u16> = const { Cell::new(UPDATE_LIMIT) };
    /// The cascade's view of the plugin handlers, for `physics_listeners`.
    static PHYSICS_LISTENERS: RefCell<Option<PhysicsListeners>> = const { RefCell::new(None) };
}

/// Caches whether `BlockPhysicsEvent` has listeners until the handler map changes, so each
/// update costs one atomic load instead of a map lookup.
struct PhysicsListeners {
    handlers: Cache<Arc<ArcSwap<HandlerMap>>, Arc<HandlerMap>>,
    /// The map `listening` was read from. The cache holds it until it has the next one, so its
    /// address can't be reused.
    seen: *const HandlerMap,
    listening: bool,
}

struct CascadeGuard;

impl Drop for CascadeGuard {
    fn drop(&mut self) {
        // Thread locals may already be gone while the thread exits.
        if PENDING_UPDATES
            .try_with(|pending| pending.borrow_mut().reset())
            .is_ok()
        {
            SHAPE_LIMIT.set(UPDATE_LIMIT);
            PHYSICS_LISTENERS.set(None);
        }
    }
}

/// Whether a plugin listens for `BlockPhysicsEvent` right now. A listener registered during
/// the cascade counts from the next update on. Vanilla has no such event.
pub(super) fn physics_listeners(handlers: &Arc<ArcSwap<HandlerMap>>) -> bool {
    PHYSICS_LISTENERS.with_borrow_mut(|cache| {
        // Most cascades are single shape updates, which don't ask.
        let cache = cache.get_or_insert_with(|| PhysicsListeners {
            handlers: Cache::new(Arc::clone(handlers)),
            seen: std::ptr::null(),
            listening: false,
        });
        let current = cache.handlers.load();
        if cache.seen != Arc::as_ptr(current) {
            cache.listening = current
                .get(BlockPhysicsEvent::get_name_static())
                .is_some_and(|handlers| !handlers.is_empty());
            cache.seen = Arc::as_ptr(current);
        }
        cache.listening
    })
}

/// Shape update limit of the block set running now; 0 means no further shape updates.
pub(super) fn shape_limit() -> u16 {
    SHAPE_LIMIT.get()
}

pub(super) fn update_neighbors_at(
    world: &Arc<World>,
    position: &BlockPos,
    source_block: &Block,
    except: Option<BlockDirection>,
) {
    let source_block = source_block.id;
    let source_position = *position;
    submit(
        world,
        BlockDirection::update_order()
            .into_iter()
            .filter(|direction| except != Some(*direction))
            .map(|direction| UpdateKind::Neighbor {
                source_position,
                direction: Some(direction),
                source_block,
            }),
    );
}

pub(super) fn update_neighbor(world: &Arc<World>, position: &BlockPos, source_block: &Block) {
    submit(
        world,
        std::iter::once(UpdateKind::Neighbor {
            source_position: *position,
            direction: None,
            source_block: source_block.id,
        }),
    );
}

pub(super) fn update_shape(
    world: &Arc<World>,
    position: &BlockPos,
    direction: BlockDirection,
    flags: BlockFlags,
) {
    let neighbor_position = position.offset(direction.to_offset());
    // captures the source state when an update is submitted
    let neighbor_state_id = world.get_block_state_id(&neighbor_position);
    submit(
        world,
        std::iter::once(UpdateKind::Shape {
            position: *position,
            direction,
            neighbor_state_id,
            flags,
            update_limit: shape_limit().saturating_sub(1),
        }),
    );
}

fn submit(world: &Arc<World>, mut updates: impl Iterator<Item = UpdateKind>) {
    let first = PENDING_UPDATES.with(|pending| {
        let mut stack = pending.borrow_mut();
        if stack.running {
            stack.stage(world, updates);
            return None;
        }
        // Most cascades are a single update, which needs no queue.
        let first = updates.next()?;
        stack.running = true;
        stack.submitted = 1;
        let changes = world.block_changes.load(Ordering::Acquire);
        stack.settled.restart(changes);
        stack.stage(world, updates);
        // What the first update causes comes before its siblings.
        stack.promote_staged();
        Some(first)
    });
    if let Some(first) = first {
        let _guard = CascadeGuard;
        execute(world, first);
        run_cascade(world);
    }
}

/// Another neighbour update at `position` does nothing until a block near it changes.
pub(super) fn settle(world: &World, position: &BlockPos) {
    PENDING_UPDATES.with_borrow_mut(|stack| {
        if let Some(settled) = stack.settled_in(world) {
            settled.insert(position, world.block_changes.load(Ordering::Acquire));
        }
    });
}

/// The block at `position` changed when `before` blocks of the world had changed already.
pub(super) fn block_changed(world: &World, position: &BlockPos, before: u64) {
    PENDING_UPDATES.with_borrow_mut(|stack| {
        if let Some(settled) = stack.settled_in(world) {
            settled.block_changed(position, before);
        }
    });
}

fn run_cascade(root: &Arc<World>) {
    while let Some(update) =
        PENDING_UPDATES.with(|pending| pending.borrow_mut().next_effective(root))
    {
        if update.world == 0 {
            execute(root, update.kind);
        } else {
            // Another dimension; rare, so clone its handle for the call.
            let world = PENDING_UPDATES.with(|pending| {
                pending
                    .borrow()
                    .worlds
                    .get(usize::from(update.world))
                    .cloned()
            });
            if let Some(world) = world {
                execute(&world, update.kind);
            }
        }
    }
}

fn execute(world: &Arc<World>, kind: UpdateKind) {
    match kind {
        UpdateKind::Neighbor {
            source_position,
            source_block,
            ..
        } => {
            world.execute_neighbor_update(
                &kind.position(),
                &source_position,
                source_block.to_block(),
            );
        }
        UpdateKind::Shape {
            position,
            direction,
            neighbor_state_id,
            flags,
            update_limit,
        } => {
            let outer = SHAPE_LIMIT.replace(update_limit);
            world.execute_shape_update(
                &position,
                direction,
                &position.offset(direction.to_offset()),
                neighbor_state_id,
                flags,
            );
            SHAPE_LIMIT.set(outer);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex, atomic::Ordering};

    use super::{
        BlockPhysicsEvent, CascadeGuard, MAX_CHAINED_UPDATES, PENDING_UPDATES, PHYSICS_LISTENERS,
        SHAPE_LIMIT, SameWorld, UPDATE_LIMIT, UpdateKind, UpdateStack, physics_listeners, settle,
    };
    use crate::plugin::{BoxFuture, EventPriority, EventRwHandler, PluginManager};
    use crate::server::Server;
    use puffkin_data::{Block, BlockDirection, BlockId, BlockStateId};
    use puffkin_util::math::{position::BlockPos, vector2::Vector2, vector3::Vector3};
    use puffkin_world::{chunk::ChunkData, world::BlockFlags};

    const OVERWORLD: &str = "overworld";
    const NETHER: &str = "nether";

    impl SameWorld for &'static str {
        fn same_world(&self, other: &Self) -> bool {
            self == other
        }
    }

    fn neighbor_at(x: i32) -> UpdateKind {
        UpdateKind::Neighbor {
            source_position: BlockPos(Vector3::new(x, 0, 0)),
            direction: None,
            source_block: BlockId::AIR,
        }
    }

    fn remaining_positions(stack: &UpdateStack<&'static str>) -> Vec<i32> {
        stack
            .remaining
            .iter()
            .map(|update| update.kind.position().0.x)
            .collect()
    }

    fn remaining_worlds(stack: &UpdateStack<&'static str>) -> Vec<&'static str> {
        stack
            .remaining
            .iter()
            .map(|update| stack.worlds[usize::from(update.world)])
            .collect()
    }

    #[test]
    fn staged_updates_are_popped_in_submission_order() {
        let mut stack = UpdateStack::new(MAX_CHAINED_UPDATES);
        stack.stage(
            &OVERWORLD,
            [neighbor_at(1), neighbor_at(2), neighbor_at(3)].into_iter(),
        );
        stack.promote_staged();

        assert_eq!(remaining_positions(&stack), vec![3, 2, 1]);
        assert_eq!(
            stack
                .remaining
                .pop()
                .map(|update| update.kind.position().0.x),
            Some(1)
        );
    }

    #[test]
    fn updates_staged_while_running_are_handled_before_the_rest() {
        let mut stack = UpdateStack::new(MAX_CHAINED_UPDATES);
        stack.stage(&OVERWORLD, [neighbor_at(1), neighbor_at(2)].into_iter());
        stack.promote_staged();
        stack.remaining.pop();

        stack.stage(&OVERWORLD, [neighbor_at(10), neighbor_at(11)].into_iter());
        stack.promote_staged();

        assert_eq!(remaining_positions(&stack), vec![2, 11, 10]);
    }

    #[test]
    fn updates_stay_bound_to_the_world_that_staged_them() {
        let mut stack = UpdateStack::new(MAX_CHAINED_UPDATES);
        stack.stage(&OVERWORLD, [neighbor_at(1), neighbor_at(2)].into_iter());
        stack.promote_staged();

        let first = stack.remaining.pop().map(|update| {
            (
                stack.worlds[usize::from(update.world)],
                update.kind.position().0.x,
            )
        });
        assert_eq!(first, Some((OVERWORLD, 1)));

        stack.stage(&NETHER, std::iter::once(neighbor_at(10)));
        stack.stage(&OVERWORLD, std::iter::once(neighbor_at(11)));
        stack.promote_staged();

        assert_eq!(remaining_positions(&stack), vec![2, 11, 10]);
        assert_eq!(remaining_worlds(&stack), vec![OVERWORLD, OVERWORLD, NETHER]);
        // One handle per world, not per update.
        assert_eq!(stack.worlds, vec![OVERWORLD, NETHER]);
    }

    #[test]
    fn a_physics_listener_registered_mid_cascade_counts_at_once() {
        struct Veto;
        impl EventRwHandler<BlockPhysicsEvent> for Veto {
            fn handle<'a>(
                &'a self,
                _server: &'a Arc<Server>,
                event: &'a mut BlockPhysicsEvent,
            ) -> BoxFuture<'a, ()> {
                Box::pin(async move { event.cancelled = true })
            }
        }

        let manager = PluginManager::new(Vec::new());
        assert!(!physics_listeners(&manager.handlers));
        manager.register_blocking::<BlockPhysicsEvent, _>(
            Arc::new(Veto),
            EventPriority::Normal,
            None,
        );
        assert!(physics_listeners(&manager.handlers));
        PHYSICS_LISTENERS.set(None);
        assert!(!physics_listeners(&PluginManager::new(Vec::new()).handlers));
    }

    /// Plugins write to the chunk themselves and then only call `register_block_change`.
    #[tokio::test]
    async fn a_direct_write_to_a_chunk_brings_skipped_updates_back() {
        let folder = tempfile::tempdir().unwrap();
        let world = crate::test_support::world(&folder);
        let chunk = ChunkData::empty_sync(0, 0);
        world
            .level
            .loaded_chunks
            .insert(Vector2::new(0, 0), chunk.clone());
        let (position, beside) = (BlockPos::new(4, 64, 4), BlockPos::new(5, 64, 4));
        let is_skipped = || {
            PENDING_UPDATES.with_borrow_mut(|stack| {
                let update = UpdateKind::Neighbor {
                    source_position: position,
                    direction: None,
                    source_block: BlockId::AIR,
                };
                stack.stage(&world, std::iter::once(update));
                stack.next_effective(&world).is_none()
            })
        };

        let _guard = CascadeGuard;
        PENDING_UPDATES.with_borrow_mut(|stack| {
            stack.running = true;
            let changes = world.block_changes.load(Ordering::Acquire);
            stack.settled.restart(changes);
        });
        assert!(!is_skipped());
        settle(&world, &position);
        assert!(is_skipped());

        let power = Block::REDSTONE_BLOCK.default_state.id;
        chunk.set_block_absolute_y(5, 64, 4, power);
        world.register_block_change(beside, power);
        assert!(!is_skipped());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn updates_run_before_the_siblings_of_the_one_that_caused_them() {
        /// Causes two more updates at the first and at the third one.
        struct Cause(Mutex<Vec<BlockPos>>);
        impl EventRwHandler<BlockPhysicsEvent> for Cause {
            fn handle<'a>(
                &'a self,
                _server: &'a Arc<Server>,
                event: &'a mut BlockPhysicsEvent,
            ) -> BoxFuture<'a, ()> {
                let position = event.block_pos;
                self.0.lock().unwrap().push(position);
                if position == CENTER.west() || position == CENTER.down() {
                    for above in [10, 20] {
                        event
                            .world
                            .update_neighbor(&position.up_height(above), &Block::AIR);
                    }
                }
                Box::pin(std::future::ready(()))
            }
        }
        const CENTER: BlockPos = BlockPos::new(8, 64, 8);

        let folder = tempfile::tempdir().unwrap();
        let server = crate::test_support::server(&folder).await.unwrap();
        let world = server.worlds.load()[0].clone();
        world
            .level
            .loaded_chunks
            .insert(Vector2::new(0, 0), ChunkData::empty_sync(0, 0));
        let cause = Arc::new(Cause(Mutex::default()));
        server
            .plugin_manager
            .register_blocking(cause.clone(), EventPriority::Normal, None);
        world.update_neighbors_at(&CENTER, &Block::AIR, None);

        let (west, down) = (CENTER.west(), CENTER.down());
        assert_eq!(
            *cause.0.lock().unwrap(),
            [
                west,
                west.up_height(10),
                west.up_height(20),
                CENTER.east(),
                down,
                down.up_height(10),
                down.up_height(20),
                CENTER.up(),
                CENTER.north(),
                CENTER.south(),
            ]
        );
        server.shutdown().await;
    }

    #[test]
    fn updates_past_the_last_world_slot_are_skipped() {
        let names: Vec<&'static str> = (0..=256)
            .map(|i| &*Box::leak(format!("world{i}").into_boxed_str()))
            .collect();
        let mut stack = UpdateStack::new(MAX_CHAINED_UPDATES);
        for (x, name) in (0..).zip(&names) {
            stack.stage(name, std::iter::once(neighbor_at(x)));
        }
        stack.promote_staged();

        // The 257th world gets no slot, so its update can't land in another world.
        assert_eq!(stack.remaining.len(), 256);
        assert!(stack.remaining.iter().all(|update| {
            stack.worlds[usize::from(update.world)] == names[update.kind.position().0.x as usize]
        }));
    }

    #[test]
    fn updates_chained_past_the_budget_are_skipped() {
        let mut stack = UpdateStack::new(2);
        stack.stage(
            &OVERWORLD,
            [neighbor_at(1), neighbor_at(2), neighbor_at(3)].into_iter(),
        );
        stack.stage(
            &OVERWORLD,
            std::iter::once(UpdateKind::Shape {
                position: BlockPos(Vector3::new(4, 0, 0)),
                direction: BlockDirection::Up,
                neighbor_state_id: BlockStateId::AIR,
                flags: BlockFlags::NOTIFY_ALL,
                update_limit: UPDATE_LIMIT,
            }),
        );
        stack.promote_staged();

        assert!(stack.gave_up);
        assert_eq!(remaining_positions(&stack), vec![2, 1]);
    }

    #[test]
    #[expect(clippy::panic, reason = "Checks that unwinding resets the cascade")]
    fn panic_does_not_leave_a_cascade_running() {
        let result = std::panic::catch_unwind(|| {
            PENDING_UPDATES.with(|pending| pending.borrow_mut().running = true);
            SHAPE_LIMIT.set(3);
            let _guard = CascadeGuard;
            panic!("block callback panicked");
        });
        assert!(result.is_err());
        assert!(!PENDING_UPDATES.with(|pending| pending.borrow().running));
        assert_eq!(SHAPE_LIMIT.get(), UPDATE_LIMIT);
    }
}
