use crate::{
    entity::player::Player,
    world::{World, areas::Area},
};
use puffkin_macros::Event;
use std::sync::Arc;

/// An event that occurs when a player enters or leaves an area.
#[derive(Event, Clone)]
pub struct PlayerCrossAreaEvent {
    /// The player who crossed the border.
    pub player: Arc<Player>,

    /// The world of the area, which the player can have left.
    pub world: Arc<World>,

    /// The area with the border.
    pub area: Arc<Area>,

    /// Whether the player is in the area now.
    pub entered: bool,
}
