//! The world's non-player entity list.
//!
//! Readers get an immutable snapshot, as with an `ArcSwap<Vec<_>>`. Spawns and removals are
//! queued and applied to the entity index at once; the next reader folds them into the list
//! with a single copy.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

use arc_swap::{ArcSwap, Guard};
use rustc_hash::{FxHashMap, FxHashSet};

use super::entity_index::EntityIndex;
use crate::entity::EntityBase;

pub type Registry = Vec<Arc<dyn EntityBase>>;

enum Change {
    Push(Arc<dyn EntityBase>),
    /// Every entity with this id queued or listed before the change.
    Remove(i32),
}

/// What a fold took out of the list. Drop it after unlocking: an entity's `Drop` can take
/// other locks.
type Retired = (Arc<Registry>, Vec<Change>);

#[derive(Default)]
pub struct EntityList {
    published: ArcSwap<Registry>,
    /// Changes not yet in `published`, oldest first. Held while publishing, so a change
    /// and its index update are never split by a fold.
    pending: Mutex<Vec<Change>>,
    dirty: AtomicBool,
    /// Bumped by every change to the logical list (published plus pending). The entity
    /// index records the version it describes.
    version: AtomicU64,
}

impl EntityList {
    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Change>> {
        self.pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The current list, with every queued spawn and removal applied.
    pub fn load(&self) -> Guard<Arc<Registry>> {
        if self.dirty.load(Ordering::Acquire) {
            let retired = self.fold(&mut self.lock());
            drop(retired);
        }
        self.published.load()
    }

    /// Like [`Self::load`], as an owned `Arc`.
    pub fn load_full(&self) -> Arc<Registry> {
        Guard::into_inner(self.load())
    }

    /// The current list and the version it has, read together.
    pub(super) fn snapshot(&self) -> (Arc<Registry>, u64) {
        let mut pending = self.lock();
        let retired = self.fold(&mut pending);
        let snapshot = (
            self.published.load_full(),
            self.version.load(Ordering::Acquire),
        );
        drop(pending);
        drop(retired);
        snapshot
    }

    pub(super) fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    /// Replaces the whole list, dropping queued changes.
    pub fn store(&self, entities: Arc<Registry>) {
        let mut pending = self.lock();
        let queued = std::mem::take(&mut *pending);
        // Published first: a reader that still sees `dirty` waits on the lock.
        let retired = (self.published.swap(entities), queued);
        self.dirty.store(false, Ordering::Release);
        self.version.fetch_add(1, Ordering::AcqRel);
        drop(pending);
        drop(retired);
    }

    /// Replaces the list with `update(list)`. The entity index rebuilds on its next query.
    pub fn rcu(&self, update: impl FnOnce(&Arc<Registry>) -> Registry) {
        let mut pending = self.lock();
        let folded = self.fold(&mut pending);
        let next = update(&self.published.load_full());
        let replaced = self.published.swap(Arc::new(next));
        self.version.fetch_add(1, Ordering::AcqRel);
        drop(pending);
        drop((folded, replaced));
    }

    /// Appends `entity` and indexes it.
    pub(crate) fn push(&self, entity: Arc<dyn EntityBase>, index: &EntityIndex) {
        let mut pending = self.lock();
        let version = self.version.load(Ordering::Acquire);
        // Before the index shows the change, so whoever finds it there also reads it here.
        self.dirty.store(true, Ordering::Release);
        index.pushed(version, &entity);
        pending.push(Change::Push(entity));
        self.version.store(version + 1, Ordering::Release);
    }

    /// Takes every entity with `entity_id` out of the list and the index.
    pub(crate) fn remove(&self, entity_id: i32, index: &EntityIndex) {
        let mut pending = self.lock();
        let version = self.version.load(Ordering::Acquire);
        self.dirty.store(true, Ordering::Release);
        index.removed(version, entity_id);
        pending.push(Change::Remove(entity_id));
        self.version.store(version + 1, Ordering::Release);
    }

    /// Folds the queued changes into the published list with one copy.
    fn fold(&self, pending: &mut Vec<Change>) -> Option<Retired> {
        if pending.is_empty() {
            return None;
        }
        let changes = std::mem::take(pending);
        let next = apply(&self.published.load(), &changes);
        let replaced = self.published.swap(Arc::new(next));
        self.dirty.store(false, Ordering::Release);
        Some((replaced, changes))
    }
}

/// `list` with `changes` applied in order.
fn apply(list: &Registry, changes: &[Change]) -> Registry {
    let mut next = Vec::with_capacity(list.len() + changes.len());
    next.extend_from_slice(list);
    // Ids removed by some change, and the positions pushed after their last removal.
    let mut removed: FxHashSet<i32> = FxHashSet::default();
    let mut kept: FxHashMap<i32, Vec<usize>> = FxHashMap::default();
    for change in changes {
        match change {
            Change::Push(entity) => {
                let id = entity.get_entity().entity_id;
                if removed.contains(&id) {
                    kept.entry(id).or_default().push(next.len());
                }
                next.push(entity.clone());
            }
            Change::Remove(id) => {
                removed.insert(*id);
                kept.remove(id);
            }
        }
    }
    if removed.is_empty() {
        return next;
    }
    let mut position = 0;
    next.retain(|entity| {
        let id = entity.get_entity().entity_id;
        let keep = !removed.contains(&id)
            || kept
                .get(&id)
                .is_some_and(|positions| positions.contains(&position));
        position += 1;
        keep
    });
    next
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use puffkin_data::entity::EntityType;
    use puffkin_util::math::{boundingbox::BoundingBox, vector3::Vector3};

    use crate::entity::{EntityBase, r#type::from_type};
    use crate::test_support::world;

    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            self.0 >> 33
        }
    }

    fn ids(entities: &[Arc<dyn EntityBase>]) -> Vec<i32> {
        entities.iter().map(|e| e.get_entity().entity_id).collect()
    }

    /// Queued spawns and removals, including an entity removed then added again before the
    /// list is read, give the list a naive copy-per-change model gives, and the index sees
    /// them before the list is folded.
    #[tokio::test]
    async fn queued_changes_match_a_copy_per_change_model() -> Result<(), Box<dyn std::error::Error>>
    {
        let folder = tempfile::tempdir()?;
        let world = world(&folder);
        let everything =
            BoundingBox::new(Vector3::new(-1e6, -1e6, -1e6), Vector3::new(1e6, 1e6, 1e6));
        let mut model: Vec<Arc<dyn EntityBase>> = Vec::new();
        let mut rng = Lcg(42);
        for round in 0..300 {
            for _ in 0..rng.next() % 6 {
                let roll = rng.next() % 10;
                if roll < 5 || model.is_empty() {
                    let pos =
                        Vector3::new((rng.next() % 64) as f64, 64.0, (rng.next() % 64) as f64);
                    let entity = from_type(&EntityType::COW, pos, &world, uuid::Uuid::new_v4());
                    world.add_entity_silent(entity.clone());
                    model.push(entity);
                } else {
                    let victim = model.remove((rng.next() as usize) % model.len());
                    world
                        .entities
                        .remove(victim.get_entity().entity_id, &world.entity_index);
                    // Registered again before anyone reads the list.
                    if roll == 9 {
                        world.entities.push(victim.clone(), &world.entity_index);
                        model.push(victim);
                    }
                }
            }
            // The index answers before the list is folded.
            assert_eq!(ids(&world.get_entities_at_box(&everything)), ids(&model));
            for entity in &model {
                let id = entity.get_entity().entity_id;
                assert!(
                    world.get_entity_by_id(id).is_some(),
                    "round {round}: {id} missing"
                );
            }
            if round % 3 == 0 {
                assert_eq!(ids(&world.entities.load()), ids(&model), "round {round}");
            }
        }
        assert_eq!(ids(&world.entities.load()), ids(&model));
        Ok(())
    }

    /// `store` and `rcu` replace the list; the index follows on its next query.
    #[tokio::test]
    async fn store_and_rcu_reset_the_index() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let world = world(&folder);
        let a = from_type(
            &EntityType::COW,
            Vector3::new(0.0, 64.0, 0.0),
            &world,
            uuid::Uuid::new_v4(),
        );
        let b = from_type(
            &EntityType::COW,
            Vector3::new(2.0, 64.0, 0.0),
            &world,
            uuid::Uuid::new_v4(),
        );
        world.add_entity_silent(a.clone());
        // Queued, then dropped by the store.
        world.add_entity_silent(b.clone());
        world.entities.store(Arc::new(vec![a.clone()]));
        assert!(world.get_entity_by_id(b.get_entity().entity_id).is_none());
        assert_eq!(ids(&world.entities.load()), ids(std::slice::from_ref(&a)));
        world.add_entity_silent(b.clone());
        world
            .entities
            .rcu(|list| list.iter().rev().cloned().collect());
        assert_eq!(ids(&world.entities.load()), ids(&[b.clone(), a.clone()]));
        let everything =
            BoundingBox::new(Vector3::new(-1e6, -1e6, -1e6), Vector3::new(1e6, 1e6, 1e6));
        assert_eq!(ids(&world.get_entities_at_box(&everything)), ids(&[b, a]));
        Ok(())
    }

    /// A spawner and a reader race. Whatever the reader finds through the index is in the
    /// list it reads next.
    #[tokio::test(flavor = "multi_thread")]
    async fn readers_racing_spawns_see_consistent_lists() -> Result<(), Box<dyn std::error::Error>>
    {
        const SPAWNS: usize = 3_000;
        let folder = tempfile::tempdir()?;
        let world = world(&folder);
        let entities: Vec<_> = (0..SPAWNS)
            .map(|i| {
                let pos = Vector3::new((i % 64) as f64, 64.0, (i / 64) as f64);
                from_type(&EntityType::COW, pos, &world, uuid::Uuid::new_v4())
            })
            .collect();
        let ids: Vec<i32> = entities.iter().map(|e| e.get_entity().entity_id).collect();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                for entity in &entities {
                    world.add_entity_silent(entity.clone());
                }
            });
            scope.spawn(|| {
                let mut seen = 0;
                while seen < SPAWNS {
                    if world.get_entity_by_id(ids[seen]).is_some() {
                        let list = world.entities.load();
                        assert!(
                            list.iter().any(|e| e.get_entity().entity_id == ids[seen]),
                            "entity {} found by id but missing from the list",
                            ids[seen]
                        );
                        seen += 1;
                    }
                }
            });
        });
        assert_eq!(world.entities.load().len(), SPAWNS);
        Ok(())
    }
}
