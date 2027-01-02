//! Paths through a world
//!
//! ```rust,ignore
//! let path = PathFinder::new().reach(1).find(&world, player_position, (120.5, 70.0, -8.5)).await;
//! if let Some(path) = path.filter(|path| path.arrives) {
//!     tell(format!("{:.0} blocks from here", path.length(player_position)));
//!     Particles::dust(0xffd24a).show(&world, &Shape::places(path.places));
//! }
//! ```

use crate::{
    World,
    common::Position,
    host::path_finding::{self, PathOptions},
};

/// Finds the shortest way from one place to another with the rules of mobs: around walls, over steps
/// and through doors
///
/// Without changes, that is for somebody of the size of a player
#[derive(Clone, Copy, Debug)]
#[must_use = "it only looks for a path once `find` is called"]
pub struct PathFinder(PathOptions);

impl Default for PathFinder {
    fn default() -> Self {
        Self::new()
    }
}

impl PathFinder {
    pub const fn new() -> Self {
        Self(PathOptions {
            width: 0.6,
            height: 1.8,
            max_fall: 3,
            opens_doors: true,
            swims: true,
            reach: 1,
            most_blocks: 20_000,
        })
    }

    /// How wide and high it is, in blocks
    pub const fn size(mut self, width: f64, height: f64) -> Self {
        (self.0.width, self.0.height) = (width, height);
        self
    }

    /// How many blocks it drops at once. Without this, 3
    pub const fn max_fall(mut self, blocks: u32) -> Self {
        self.0.max_fall = blocks;
        self
    }

    /// Whether it goes through closed doors of wood. Without this, it does
    pub const fn opens_doors(mut self, opens: bool) -> Self {
        self.0.opens_doors = opens;
        self
    }

    /// Whether it swims. Without this, it does, but rather walks around
    pub const fn swims(mut self, swims: bool) -> Self {
        self.0.swims = swims;
        self
    }

    /// How many blocks away from the destination is close enough. Without this, 1
    pub const fn reach(mut self, blocks: u32) -> Self {
        self.0.reach = blocks;
        self
    }

    /// It gives up after it has looked at this many blocks. Without this, 20,000, which is enough for a
    /// few hundred blocks over open ground. A mob that follows somebody needs about 1,000
    pub const fn most_blocks(mut self, blocks: u32) -> Self {
        self.0.most_blocks = blocks;
        self
    }

    /// Looks for it beside the ticks of the server, so the blocks can change meanwhile
    ///
    /// None if there is no ground at the start. Chunks that are not loaded count as empty
    pub async fn find(
        self,
        world: &World,
        start: Position,
        destination: Position,
    ) -> Option<FoundPath> {
        let found = path_finding::find_path(world, start, destination, self.0).await?;
        Some(FoundPath {
            places: found.places,
            arrives: found.arrives,
        })
    }
}

/// What a [`PathFinder`] found
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FoundPath {
    /// Where to go one after the other, each in a straight line from the last one
    ///
    /// The place where it begins is missing
    pub places: Vec<Position>,
    /// Whether it gets there. Otherwise it ends as close as it can
    pub arrives: bool,
}

impl FoundPath {
    /// How many blocks that are from the place where it begins
    #[must_use]
    pub fn length(&self, start: Position) -> f64 {
        let legs = self.places.iter().scan(start, |from, to| {
            let (x, y, z) = std::mem::replace(from, *to);
            Some((to.0 - x).hypot(to.1 - y).hypot(to.2 - z))
        });
        legs.sum()
    }
}
