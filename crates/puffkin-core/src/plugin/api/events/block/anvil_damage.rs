use std::sync::Arc;

use puffkin_data::BlockStateId;
use puffkin_macros::{Event, cancellable};
use puffkin_util::math::position::BlockPos;

use crate::{entity::player::Player, world::World};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnvilDamageCause {
    /// Somebody took an item out of it.
    Used,
    /// It fell, whether or not it hit somebody.
    Fell,
}

/// An event that occurs right before an anvil gets damaged. Most uses don't damage it.
///
/// If it's cancelled, the anvil stays as it is.
#[cancellable]
#[derive(Event, Clone)]
pub struct AnvilDamageEvent {
    pub world: Arc<World>,

    /// Where the anvil stands, or where it is while it falls.
    pub block_pos: BlockPos,

    pub old_state_id: BlockStateId,

    /// What the anvil becomes, which is air if it breaks.
    pub new_state_id: BlockStateId,

    /// Who used it. `None` for one that fell.
    pub player: Option<Arc<Player>>,

    pub cause: AnvilDamageCause,
}

impl AnvilDamageEvent {
    #[must_use]
    pub const fn new(
        world: Arc<World>,
        block_pos: BlockPos,
        old_state_id: BlockStateId,
        new_state_id: BlockStateId,
        player: Option<Arc<Player>>,
        cause: AnvilDamageCause,
    ) -> Self {
        Self {
            world,
            block_pos,
            old_state_id,
            new_state_id,
            player,
            cause,
            cancelled: false,
        }
    }
}
