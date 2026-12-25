use std::sync::{Arc, atomic::Ordering};

use puffkin_data::game_event::GameEvent;
use puffkin_util::math::position::BlockPos;

use crate::{
    block::{common::chests, entities::BlockEntity},
    world::World,
};

pub use puffkin_inventory::ViewerCountTracker;

pub trait ViewerCountTrackerExt {
    fn update_viewer_count<T>(&self, entity: &T, world: &Arc<World>, position: &BlockPos)
    where
        T: BlockEntity + ViewerCountListener + 'static;
}

impl ViewerCountTrackerExt for ViewerCountTracker {
    fn update_viewer_count<T>(&self, entity: &T, world: &Arc<World>, position: &BlockPos)
    where
        T: BlockEntity + ViewerCountListener + 'static,
    {
        let current = self.current.load(Ordering::Relaxed);
        let old = self.old.swap(current, Ordering::Relaxed);
        if old != current {
            // TODO: vanilla passes the player who opened or closed it to both game events.
            match (old, current) {
                (n, 0) if n > 0 => {
                    entity.on_container_close(world, position);
                    world.emit_game_event(
                        GameEvent::ContainerClose.name(),
                        position.to_centered_f64(),
                    );
                }
                (0, n) if n > 0 => {
                    entity.on_container_open(world, position);
                    world.emit_game_event(
                        GameEvent::ContainerOpen.name(),
                        position.to_centered_f64(),
                    );
                }
                _ => {}
            }

            entity.on_viewer_count_update(world, position, old, current);
        }
    }
}

/// Lets the container at `position` react at once to somebody who opened or closed it, instead of
/// in its next tick. Covers both halves of a double chest.
pub fn update_container_viewers(world: &Arc<World>, position: &BlockPos) {
    let (block, state_id) = world.get_block_and_state_id(position);
    for half in chests::halves(world, block, position, state_id) {
        if let Some(block_entity) = world.get_block_entity(&half) {
            block_entity.update_viewers(world);
        }
    }
}

pub trait ViewerCountListener: Send + Sync {
    fn on_container_open(&self, _world: &Arc<World>, _position: &BlockPos) {}

    fn on_container_close(&self, _world: &Arc<World>, _position: &BlockPos) {}

    fn on_viewer_count_update(
        &self,
        _world: &Arc<World>,
        _position: &BlockPos,
        _old: u16,
        _new: u16,
    ) {
    }
}
