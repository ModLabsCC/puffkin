//! Boxes of any size and at any place that are solid
//!
//! Displays and holograms can show any model, but players and mobs walk through them and arrows fly
//! through them. [`SolidBoxes`] make such a model solid, also where no block fits:
//!
//! ```rust,ignore
//! // A statue that stands on a low pedestal
//! let statue = SolidBoxes::new((100.5, 64.0, 20.5))
//!     .with_box((-1.25, 0.0, -1.25), (1.25, 0.4, 1.25))
//!     .with_box((-0.6, 0.4, -0.3), (0.6, 3.1, 0.3))
//!     .spawn(&world)?;
//! ```
//!
//! Each box has two corners, the one with the smallest and the one with the largest coordinates. They
//! count from the place of the boxes on, so [`SpawnedBoxes::move_to`] moves all of them together
//!
//! # Clicks
//!
//! ```rust,ignore
//! let machine = SolidBoxes::new(position)
//!     .with_box((-1.0, 0.0, -0.5), (1.0, 2.0, 0.5))
//!     .with_box((0.3, 1.0, 0.5), (0.6, 1.3, 0.6))
//!     .on_click(async |player, click| {
//!         if click.index == 1 {
//!             player.send_message("You pressed the button");
//!         }
//!     })
//!     .spawn(&world)?;
//! ```
//!
//! Events such as [`ProjectileHitEvent`](crate::events::ProjectileHitEvent) have an entity ID, and
//! [`SpawnedBoxes::find_box`] says which box it is
//!
//! # What they can't do
//!
//! - They never turn and have no slopes. Build a slope out of steps, players walk up half a block
//! - What stands on them stays where it is when they move. They push nobody, and a player who is in a
//!   box when it appears can walk out of it
//! - Players can't click, place or break what is behind them, because the game takes them for what the
//!   player looks at
//! - Light, sight, explosions and water go through them
//! - Worlds don't save them. They are gone when the plugin unloads, so add them in
//!   [`on_load`](crate::Plugin::on_load) again
//!
//! # How many there can be
//!
//! A box is at least 1/16 of a block long in each direction. The server fills it with cubes that are as
//! large as its shortest side, at most 3 blocks. One box can have 128 of them, and all that belong
//! together 512. For the clients, each cube is an invisible mob
//!
//! So a thin plate takes many. A wall of 8 by 4 blocks takes 32 if it is 1 block thick, and 128 if it is
//! half a block thick. Let a plate reach as deep into the ground or into the model as nobody notices

use std::{sync::Arc, time::Duration};

use crate::{
    Player, Result, World,
    common::Position,
    ext::uuid::UuidKey,
    host::solid_boxes::{SolidBox, SolidBoxes as HostBoxes},
    shown::{self, Action, CLICK_PAUSE, Clicked, Pauses, Shown},
};

/// Solid boxes to be added to a world, see the [module docs](self)
#[must_use = "the boxes are solid once they are spawned"]
pub struct SolidBoxes {
    place: Position,
    boxes: Vec<SolidBox>,
    on_click: Option<Action<BoxClick>>,
    pause: Duration,
}

impl SolidBoxes {
    /// Boxes whose corners count from this place on
    pub fn new(place: Position) -> Self {
        Self {
            place,
            boxes: Vec::new(),
            on_click: None,
            pause: CLICK_PAUSE,
        }
    }

    /// Adds a box between the corner with the smallest and the one with the largest coordinates
    pub fn with_box(mut self, low: Position, high: Position) -> Self {
        self.boxes.push(SolidBox { low, high });
        self
    }

    /// Runs a closure when a player clicks one of the boxes with any button
    ///
    /// The server does not wait for the closure. More clicks of the same player do nothing until it
    /// is done, and neither do those within the [`pause`](Self::pause)
    pub fn on_click(
        mut self,
        on_click: impl AsyncFn(Player, BoxClick) + Send + Sync + 'static,
    ) -> Self {
        self.on_click = Some(shown::action(on_click));
        self
    }

    /// How long a player has to wait after a click until the next one counts. That is half a second
    /// without it
    pub const fn pause(mut self, pause: Duration) -> Self {
        self.pause = pause;
        self
    }

    /// # Errors
    ///
    /// If a box is too small or takes too many cubes, see the [module docs](self)
    pub fn spawn(self, world: &World) -> Result<SpawnedBoxes> {
        let state = Arc::new(State {
            boxes: HostBoxes::add(world, self.place, &self.boxes)?,
            on_click: self.on_click,
            pause: self.pause,
            clicks: Arc::default(),
        });
        if state.on_click.is_some() {
            shown::add(state.clone());
        }
        Ok(SpawnedBoxes(state))
    }
}

/// A click on one of several [`SolidBoxes`]
#[derive(Clone)]
pub struct BoxClick {
    pub boxes: SpawnedBoxes,
    /// Which of them, counted from 0
    pub index: usize,
    /// Whether the player used the button to attack, which is the left one unless they changed it
    pub is_attack: bool,
}

struct State {
    boxes: HostBoxes,
    on_click: Option<Action<BoxClick>>,
    pause: Duration,
    clicks: Arc<Pauses>,
}

impl Shown for State {
    fn click(self: Arc<Self>, clicked: &Clicked) -> bool {
        let Some(index) = self.boxes.find_box(clicked.entity_id) else {
            return false;
        };
        if let Some(on_click) = &self.on_click {
            let click = BoxClick {
                boxes: SpawnedBoxes(Arc::clone(&self)),
                index: index as usize,
                is_attack: clicked.is_attack,
            };
            (self.clicks).run(on_click, clicked.player.clone(), click, self.pause);
        }
        true
    }

    fn update_for(&self, _player: &Player) {}

    fn forget(&self, player: UuidKey) {
        self.clicks.forget(player);
    }
}

/// [`SolidBoxes`] in a world
///
/// They stay solid without it, until the plugin unloads
#[derive(Clone)]
pub struct SpawnedBoxes(Arc<State>);

impl SpawnedBoxes {
    #[must_use]
    pub fn place(&self) -> Position {
        self.0.boxes.get_place()
    }

    /// Puts all of them somewhere else in the same world
    ///
    /// # Errors
    ///
    /// If it is not a place in a world
    pub fn move_to(&self, place: Position) -> Result<()> {
        self.0.boxes.move_to(place)
    }

    /// Replaces all of them, such as when a door of the model opens. Those that stay the same stay
    /// solid all the time
    ///
    /// # Errors
    ///
    /// If a box is too small or takes too many cubes, see the [module docs](self). The boxes from
    /// before stay then
    pub fn set_boxes(&self, boxes: impl IntoIterator<Item = (Position, Position)>) -> Result<()> {
        let boxes = boxes.into_iter();
        let boxes: Vec<_> = boxes.map(|(low, high)| SolidBox { low, high }).collect();
        self.0.boxes.set_boxes(&boxes)
    }

    /// Which of them the ID of an entity in an event belongs to, counted from 0
    #[must_use]
    pub fn find_box(&self, entity_id: i32) -> Option<usize> {
        self.0.boxes.find_box(entity_id).map(|index| index as usize)
    }

    pub fn remove(&self) {
        let shown: Arc<dyn Shown> = self.0.clone();
        shown::remove(&shown);
        self.0.boxes.remove();
    }
}
