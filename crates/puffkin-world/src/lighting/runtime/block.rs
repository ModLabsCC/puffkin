//! Block light. Vanilla `BlockLightEngine`.

use super::{Increase, LayerQueues, visit_neighbors};
use crate::lighting::chunk_access::ChunkCursor;
use crate::lighting::decayed;
use crate::lighting::occlusion;
use crate::lighting::provider::BlockLightProvider;
use puffkin_data::BlockDirection;
use puffkin_util::math::position::BlockPos;

/// What a decrease step leaves to do at a neighbour.
#[derive(Clone, Copy)]
struct Darkened {
    decrease: Option<u8>,
    increase: Option<Increase>,
}

impl LayerQueues {
    pub(super) fn propagate_block_light_decrease(
        &mut self,
        cursor: &mut ChunkCursor,
        pos: &BlockPos,
        removed_light_level: u8,
    ) {
        let darkened = visit_neighbors(
            cursor,
            pos,
            // `None` is unloaded or out of range, not dark. A fabricated 0 passes the guard below,
            // darkening the loaded cross-border neighbours from a source that was never read.
            // Only propagate decrease if this position hasn't already been reset to 0
            // This prevents positions that were intentionally set to 0 from propagating light
            |own| {
                let (chunk, cell) = own?;
                let current_level = chunk.stored_level::<BlockLightProvider>(cell)?;
                (current_level == 0 && removed_light_level > 0).then_some(())
            },
            // This position was already darkened, so propagate the darkness to neighbors
            |chunk, cell, dir, ()| {
                let neighbor_light = chunk.level::<BlockLightProvider>(cell);
                if neighbor_light == 0 {
                    return None;
                }
                let state_id = chunk.state_id(cell);
                if occlusion::face_occludes(state_id, dir.opposite()) {
                    return None;
                }
                let neighbor_state = state_id.to_state();
                if neighbor_light > decayed(removed_light_level, neighbor_state.opacity) {
                    // Brighter light from another source, re-propagate from it
                    return Some(Darkened {
                        decrease: None,
                        increase: Some(Increase::stored(neighbor_light)),
                    });
                }
                // Vanilla: zero it even when it emits, or the removed light it
                // passed on would stay behind. Its own emission comes back after.
                let neighbor_luminance = neighbor_state.luminance;
                chunk.set_level::<BlockLightProvider>(cell, 0);
                Some(Darkened {
                    decrease: (neighbor_luminance < neighbor_light).then_some(neighbor_light),
                    increase: (neighbor_luminance > 0)
                        .then_some(Increase::emission(neighbor_luminance)),
                })
            },
        );
        for (dir, step) in BlockDirection::all().into_iter().zip(darkened) {
            let Some(step) = step else { continue };
            let neighbor_pos = pos.offset(dir.to_offset());
            if let Some(level) = step.decrease {
                self.decrease.push_back((neighbor_pos, level));
            }
            if let Some(entry) = step.increase {
                self.increase.push_back((neighbor_pos, entry));
            }
        }
    }

    /// Vanilla `BlockLightEngine.checkNode`.
    pub(super) fn check_block_node(
        &mut self,
        cursor: &mut ChunkCursor,
        pos: BlockPos,
        state: &'static puffkin_data::BlockState,
    ) {
        // An unloaded chunk keeps the previous behaviour on purpose: it reads as void air,
        // so nothing is written and the neighbour pass below still runs.
        let current_light = cursor
            .resolve(&pos)
            .and_then(|(chunk, cell)| ChunkCursor::block_light_at(chunk, cell))
            .unwrap_or(0);
        let expected_light = state.luminance;

        // Vanilla `BlockLightEngine.checkNode`. Zero, not the emission: light from elsewhere
        // can still reach this cell, and the decrease pulls it back in from the neighbours.
        if expected_light < current_light {
            cursor.set_block_light(&pos, 0);
            self.decrease.push_back((pos, current_light));
        } else {
            self.pull_block_light_in(cursor, pos, expected_light);
        }
        if expected_light > 0 {
            self.increase
                .push_back((pos, Increase::emission(expected_light)));
        }
    }

    /// Vanilla `PULL_LIGHT_IN_ENTRY`: brighter neighbours spread into the cell again.
    fn pull_block_light_in(&mut self, cursor: &mut ChunkCursor, pos: BlockPos, current_light: u8) {
        for dir in BlockDirection::all() {
            let neighbor_pos = pos.offset(dir.to_offset());
            if let Some(neighbor_light) = cursor.block_light(&neighbor_pos)
                && neighbor_light > current_light + 1
            {
                self.increase
                    .push_back((neighbor_pos, Increase::stored(neighbor_light)));
            }
        }
    }
}
