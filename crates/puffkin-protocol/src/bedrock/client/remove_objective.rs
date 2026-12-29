// Last verified for v2169

use crate::serial::{PacketRead, PacketWrite};
use puffkin_macros::packet;

/// Removes a scoreboard objective, hiding it from the player's screen.
#[derive(PacketRead, PacketWrite)]
#[packet(106)]
pub struct CRemoveObjective {
    /// Identifier of the active objective to remove.
    pub objective_name: String,
}
