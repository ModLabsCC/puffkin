//! Block updates: neighbor updates, shape updates and the queue they run through.
//!
//! Vanilla `NeighborUpdater`, `CollectingNeighborUpdater` and the update half of
//! `Level.setBlock`.
//!
//! TODO: replay periodic observer clocks and rings instead of running each step. Only
//! behaviour-identical if nothing outside the clock writes into its region, the replay takes
//! the same global tick orders, every block change still reaches clients and every output
//! update still leaves the region, and no plugin listens to block physics. Decide from the
//! `redstone_observer_clock_bench` gametest.

mod settled;
mod updater;

use std::sync::{Arc, atomic::Ordering};

use puffkin_data::fluid::Fluid;
use puffkin_data::{Block, BlockDirection, BlockStateId, block_properties::is_air};
use puffkin_util::math::position::BlockPos;
use puffkin_world::world::BlockFlags;

use super::{World, surroundings::Surroundings};
use crate::block::OnNeighborUpdateArgs;
use crate::plugin::api::events::{Payload, block::block_physics::BlockPhysicsEvent};

impl World {
    /// Whether a plugin listens to `BlockPhysicsEvent`, as of the start of the scheduled ticks.
    /// Then no neighbour update may be skipped, not even one that does nothing.
    pub fn neighbor_updates_observed(&self) -> bool {
        self.neighbor_updates_observed.load(Ordering::Relaxed)
    }

    pub(super) fn look_for_neighbor_update_listeners(&self) {
        let observed = self.server.upgrade().is_some_and(|server| {
            server
                .plugin_manager
                .handlers
                .load()
                .get(BlockPhysicsEvent::get_name_static())
                .is_some_and(|handlers| !handlers.is_empty())
        });
        self.neighbor_updates_observed
            .store(observed, Ordering::Relaxed);
    }

    pub(super) fn update_block_neighbors(
        self: &Arc<Self>,
        position: &BlockPos,
        replaced_block_state_id: BlockStateId,
        block_state_id: BlockStateId,
        flags: BlockFlags,
    ) {
        let old_block = Block::from_state_id(replaced_block_state_id);
        let new_block = Block::from_state_id(block_state_id);
        if flags.contains(BlockFlags::NOTIFY_NEIGHBORS) {
            self.update_neighbors_at(position, old_block, None);
            if block_state_id.has_analog_output_signal() {
                self.update_neighbour_for_output_signal(position, new_block);
            }
        }

        // Vanilla `Level.setBlock`: no shape updates past the update limit.
        if !flags.contains(BlockFlags::UPDATE_KNOWN_SHAPE) && updater::shape_limit() > 0 {
            let mut neighbour_update_flags = flags;
            neighbour_update_flags.remove(BlockFlags::NOTIFY_NEIGHBORS);
            neighbour_update_flags.remove(BlockFlags::SKIP_DROPS);
            self.block_registry.prepare(
                self,
                position,
                old_block,
                replaced_block_state_id,
                neighbour_update_flags,
            );
            self.block_registry
                .update_neighbors(self, position, neighbour_update_flags);
            self.block_registry.prepare(
                self,
                position,
                new_block,
                block_state_id,
                neighbour_update_flags,
            );
        }
    }

    /// Updates neighboring blocks of a block with a specified source block
    pub fn update_neighbors_at(
        self: &Arc<Self>,
        block_pos: &BlockPos,
        source_block: &Block,
        except: Option<BlockDirection>,
    ) {
        updater::update_neighbors_at(self, block_pos, source_block, except);
    }

    /// Updates neighboring blocks of a block
    pub fn update_neighbors(
        self: &Arc<Self>,
        block_pos: &BlockPos,
        except: Option<BlockDirection>,
    ) {
        let source_block = self.get_block(block_pos);
        self.update_neighbors_at(block_pos, source_block, except);
    }

    pub fn update_neighbor(self: &Arc<Self>, neighbor_block_pos: &BlockPos, source_block: &Block) {
        updater::update_neighbor(self, neighbor_block_pos, source_block);
    }

    fn execute_neighbor_update(
        self: &Arc<Self>,
        position: &BlockPos,
        source_position: &BlockPos,
        source_block: &Block,
    ) {
        let (block, state_id) = self.get_block_and_state_id(position);

        // Build the event only for listeners; this runs for every neighbor update.
        let has_listeners = updater::physics_listeners(&self.plugin_handlers);
        if has_listeners && let Some(server) = self.server.upgrade() {
            let event = server.plugin_manager.fire_blocking(
                &server,
                BlockPhysicsEvent::new(self.clone(), *position, *source_position),
            );
            if event.cancelled {
                return;
            }
        }

        let puffkin_block = self.block_registry.get_puffkin_block(block.id);
        let puffkin_fluid = Fluid::from_state_id(state_id)
            .and_then(|fluid| Some((fluid, self.block_registry.get_puffkin_fluid(fluid.id)?)));
        // A listener can have replaced the block.
        if !has_listeners && puffkin_block.is_none() && puffkin_fluid.is_none() {
            updater::settle(self, position);
        }

        if let Some(puffkin_block) = puffkin_block {
            puffkin_block.on_neighbor_update(OnNeighborUpdateArgs {
                world: self,
                block,
                position,
                source_block,
                notify: false,
            });
        }

        if let Some((fluid, puffkin_fluid)) = puffkin_fluid {
            puffkin_fluid.on_neighbor_update(self, fluid, position, false);
        }
    }

    /// Skips the further neighbour updates at `position` in this cascade until a block near it
    /// changes. For an update that did nothing and only looked at `blocks` around `position`.
    pub fn skip_neighbor_updates(&self, position: &BlockPos, blocks: &Surroundings) {
        if !blocks.have_block_entity() {
            updater::settle(self, position);
        }
    }

    /// Has to follow every change of a loaded block.
    pub(super) fn count_block_change(&self, position: &BlockPos) {
        let before = self.block_changes.fetch_add(1, Ordering::AcqRel);
        updater::block_changed(self, position, before);
    }

    pub fn update_neighbour_for_output_signal(
        self: &Arc<Self>,
        pos: &BlockPos,
        changed_block: &Block,
    ) {
        for direction in BlockDirection::horizontal() {
            let mut relative_pos = pos.offset(direction.to_offset());
            if self.is_loaded(&relative_pos) {
                let state = self.get_block_state(&relative_pos);
                if state.id.to_block().works_like(&Block::COMPARATOR) {
                    self.update_neighbor(&relative_pos, changed_block);
                } else if state.is_solid_block() {
                    relative_pos = relative_pos.offset(direction.to_offset());
                    if self.is_loaded(&relative_pos) {
                        let second_state = self.get_block_state(&relative_pos);
                        if second_state.id.to_block().works_like(&Block::COMPARATOR) {
                            self.update_neighbor(&relative_pos, changed_block);
                        }
                    }
                }
            }
        }
    }

    pub fn update_from_neighbor_shapes(
        self: &Arc<Self>,
        state_id: BlockStateId,
        pos: &BlockPos,
    ) -> BlockStateId {
        let mut current_state_id = state_id;
        // Vanilla `Block.updateFromNeighbourShapes`: `UPDATE_SHAPE_ORDER`.
        for direction in BlockDirection::abstract_block_update_order() {
            let block = Block::from_state_id(current_state_id);
            let neighbor_pos = pos.offset(direction.to_offset());
            let neighbor_state_id = self.get_block_state_id(&neighbor_pos);
            current_state_id = self.block_registry.get_state_for_neighbor_update(
                self.as_ref(),
                Some(self),
                block,
                current_state_id,
                pos,
                direction,
                &neighbor_pos,
                neighbor_state_id,
            );
        }
        current_state_id
    }

    pub fn replace_with_state_for_neighbor_update(
        self: &Arc<Self>,
        block_pos: &BlockPos,
        direction: BlockDirection,
        flags: BlockFlags,
    ) {
        updater::update_shape(self, block_pos, direction, flags);
    }

    fn execute_shape_update(
        self: &Arc<Self>,
        block_pos: &BlockPos,
        direction: BlockDirection,
        neighbor_pos: &BlockPos,
        neighbor_state_id: BlockStateId,
        flags: BlockFlags,
    ) {
        let (block, block_state_id) = self.get_block_and_state_id(block_pos);

        if flags.contains(BlockFlags::SKIP_REDSTONE_WIRE_STATE_REPLACEMENT)
            && block.works_like(&Block::REDSTONE_WIRE)
        {
            return;
        }

        let new_state_id = self.block_registry.get_state_for_neighbor_update(
            self.as_ref(),
            Some(self),
            block,
            block_state_id,
            block_pos,
            direction,
            neighbor_pos,
            neighbor_state_id,
        );

        if new_state_id != block_state_id {
            if is_air(new_state_id) {
                // Vanilla `Level.destroyBlock` keeps none of the caller's other flags, so a
                // block a piston knocks off still updates its neighbors.
                let mut break_flags = BlockFlags::NOTIFY_ALL | (flags & BlockFlags::SKIP_DROPS);
                if let Some(server) = self.server.upgrade() {
                    let event = server.plugin_manager.fire_blocking(
                        &server,
                        crate::plugin::api::events::block::block_destroy::BlockDestroyEvent::new(
                            self.clone(),
                            block,
                            *block_pos,
                            !break_flags.contains(BlockFlags::SKIP_DROPS),
                        ),
                    );
                    if event.cancelled {
                        return;
                    }
                    if event.should_drop {
                        break_flags.remove(BlockFlags::SKIP_DROPS);
                    } else {
                        break_flags.insert(BlockFlags::SKIP_DROPS);
                    }
                }
                self.break_block_if_state(block_pos, block_state_id, break_flags, None);
            } else {
                // Vanilla `Block.updateOrDestroy`: nested sets may drop items again.
                self.set_block_state(block_pos, new_state_id, flags - BlockFlags::SKIP_DROPS);
            }
        }
    }
}
