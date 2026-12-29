//! Parts of a world with their own rules
//!
//! ```rust,ignore
//! Area::blocks("spawn", (-50, 0, -50), (50, 200, 50))
//!     .deny([rule::BUILD, rule::BREAK, rule::PVP])
//!     .permission("lobby.build")
//!     .add_to(&world)?;
//!
//! areas::on_enter(async |crossing| {
//!     if crossing.area.get_name() == "spawn" {
//!         crossing.player.show_actionbar("<green>You are safe here".into());
//!     }
//! });
//! ```
//!
//! The server itself checks the rules and who crosses a border. It only calls the plugin when
//! somebody does, also for thousands of areas
//!
//! # Entering and leaving
//!
//! A player enters an area on foot, in a vehicle, with a teleport, when they join and when the area
//! is new, and leaves it in the same ways. They leave the smaller one of two areas first and enter it
//! last
//!
//! # Rules
//!
//! An area only decides about the rules that it [allows](Area::allow) or [denies](Area::deny).
//! Where several overlap, the one with the highest [order](Area::order) decides, and the smallest
//! one of those. So a plot in a protected town only has to allow building
//!
//! Every plugin can have rules of its own, which [`is_allowed`] answers. The server follows those
//! in [`rule`]
//!
//! # After a restart
//!
//! An area is gone when the plugin unloads. The world keeps a [`saved`](Area::saved) one, which has
//! its effect again as soon as the plugin runs

use std::sync::{Arc, Mutex};

use crate::{
    Particles, Player, Result, Shape, World,
    common::{BlockPos, Position},
    events,
    host::{areas as host, uuid::Uuid},
    registry::lock,
    runtime, scheduler,
};

/// The rules that the server follows. In a plugin of your own, a rule can have any other name
pub mod rule {
    /// Placing blocks, and items that change blocks or put something there, such as a boat
    pub const BUILD: &str = "build";
    /// Breaking blocks, also with an explosion, and things such as paintings and minecarts
    pub const BREAK: &str = "break";
    /// Clicks on blocks and entities, such as doors, chests and villagers
    pub const USE: &str = "use";
    /// Players who hurt each other. It counts where each of the two is
    pub const PVP: &str = "pvp";
    /// Everything that hurts a player
    pub const DAMAGE: &str = "damage";
    /// Mobs that appear by themselves
    pub const MOBS: &str = "mobs";
}

/// Far above and below every world
const FULL_HEIGHT: f64 = 100_000.0;
const BORDER_COLOR: u32 = 0xff_40_40;
const BORDER_SIZE: f32 = 1.5;
/// Particles are not visible from further away
const BORDER_DISTANCE: f64 = 24.0;
const TICKS_BETWEEN_BORDERS: u64 = 10;

/// A part of a world with its own rules, see the [module docs](self)
///
/// It is a description. Changes have an effect once it is [added](Self::add_to) again
#[derive(Clone, Debug)]
#[must_use = "an area has to be added"]
pub struct Area(host::Area);

impl Area {
    /// A box between two corners. The highest position is not in it anymore
    ///
    /// The name is unique among the areas of this plugin in a world
    pub fn new(name: impl Into<String>, from: Position, to: Position) -> Self {
        Self(host::Area {
            name: name.into(),
            low: from,
            high: to,
            corners: Vec::new(),
            order: 0,
            rules: Vec::new(),
            members: Vec::new(),
            permission: None,
            is_saved: false,
        })
    }

    /// All blocks between two corners, which are part of it
    pub fn blocks(
        name: impl Into<String>,
        from: impl Into<BlockPos>,
        to: impl Into<BlockPos>,
    ) -> Self {
        let (from, to) = (from.into(), to.into());
        let low = |from: i32, to: i32| f64::from(from.min(to));
        let high = |from: i32, to: i32| f64::from(from.max(to)) + 1.0;
        Self::new(
            name,
            (low(from.x, to.x), low(from.y, to.y), low(from.z, to.z)),
            (high(from.x, to.x), high(from.y, to.y), high(from.z, to.z)),
        )
    }

    /// An area with any number of corners, each of which is an x and a z, in the order around it
    pub fn outline(
        name: impl Into<String>,
        corners: impl IntoIterator<Item = (f64, f64)>,
        lowest: f64,
        highest: f64,
    ) -> Self {
        let mut area = Self::new(name, (0.0, lowest, 0.0), (0.0, highest, 0.0));
        area.0.corners = corners.into_iter().collect();
        area
    }

    /// Makes it as high and as deep as the world
    pub const fn full_height(mut self) -> Self {
        self.0.low.1 = -FULL_HEIGHT;
        self.0.high.1 = FULL_HEIGHT;
        self
    }

    /// Lets everyone do something here that an area around it denies
    pub fn allow(self, rules: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.decide(rules, true)
    }

    /// Lets nobody do something here, except for the members
    ///
    /// Being a member changes nothing for [`rule::PVP`], [`rule::DAMAGE`] and [`rule::MOBS`]
    pub fn deny(self, rules: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.decide(rules, false)
    }

    fn decide(
        mut self,
        rules: impl IntoIterator<Item = impl Into<String>>,
        is_allowed: bool,
    ) -> Self {
        for rule in rules {
            let rule = rule.into();
            self.0.rules.retain(|(known, _)| *known != rule);
            self.0.rules.push((rule, is_allowed));
        }
        self
    }

    /// Decides over areas with a lower order. Without it, that is 0
    pub const fn order(mut self, order: i32) -> Self {
        self.0.order = order;
        self
    }

    /// Lets a player do what the rules [deny](Self::deny)
    pub fn member(mut self, player: Uuid) -> Self {
        self.0.members.push(player);
        self
    }

    /// The opposite of [`member`](Self::member)
    pub fn without_member(mut self, player: Uuid) -> Self {
        self.0.members.retain(|member| *member != player);
        self
    }

    /// Makes everyone who has this permission a [member](Self::member)
    pub fn permission(mut self, permission: impl Into<String>) -> Self {
        self.0.permission = Some(permission.into());
        self
    }

    /// Lets the world keep it, see [After a restart](self#after-a-restart)
    pub const fn saved(mut self) -> Self {
        self.0.is_saved = true;
        self
    }

    /// Adds it to a world, or replaces the one with the same name
    ///
    /// # Errors
    ///
    /// If it has no size
    pub fn add_to(self, world: &World) -> Result<()> {
        add_all(world, [self])
    }

    #[must_use]
    pub fn get_name(&self) -> &str {
        &self.0.name
    }

    #[must_use]
    pub const fn get_lowest(&self) -> Position {
        self.0.low
    }

    /// The first position that is not in it anymore
    #[must_use]
    pub const fn get_highest(&self) -> Position {
        self.0.high
    }

    #[must_use]
    pub const fn get_order(&self) -> i32 {
        self.0.order
    }

    #[must_use]
    pub fn get_members(&self) -> &[Uuid] {
        &self.0.members
    }

    /// What this area itself says about a rule, see [`is_allowed`]
    #[must_use]
    pub fn get_rule(&self, rule: &str) -> Option<bool> {
        let mut rules = self.0.rules.iter();
        rules.find_map(|(known, is_allowed)| (known == rule).then_some(*is_allowed))
    }

    /// Its edges, for [`Particles`]
    pub fn border(&self) -> Shape {
        Shape::lines(self.edges(&[self.0.low.1, self.0.high.1]))
    }

    /// The edges near a player, with one more around it at the height of their feet
    fn border_near(&self, position: Position) -> Shape {
        let (low, high) = (self.0.low.1, self.0.high.1);
        let feet = position.1.clamp(low, high);
        let edges = self.edges(&[low, feet, high]).into_iter();
        Shape::lines(edges.filter_map(|(from, to)| clip(from, to, position)))
    }

    fn edges(&self, heights: &[f64]) -> Vec<(Position, Position)> {
        let ((low_x, low, low_z), (high_x, high, high_z)) = (self.0.low, self.0.high);
        let corners = if self.0.corners.is_empty() {
            &[
                (low_x, low_z),
                (high_x, low_z),
                (high_x, high_z),
                (low_x, high_z),
            ][..]
        } else {
            &self.0.corners
        };
        let next = corners.iter().cycle().skip(1);
        (corners.iter().zip(next))
            .flat_map(|((x, z), (next_x, next_z))| {
                let around = heights
                    .iter()
                    .map(|y| ((*x, *y, *z), (*next_x, *y, *next_z)));
                around.chain([((*x, low, *z), (*x, high, *z))])
            })
            .collect()
    }
}

/// The part of a line that is near a position
fn clip(from: Position, to: Position, near: Position) -> Option<(Position, Position)> {
    let minus = |a: Position, b: Position| (a.0 - b.0, a.1 - b.1, a.2 - b.2);
    let dot = |a: Position, b: Position| a.0 * b.0 + a.1 * b.1 + a.2 * b.2;
    let (line, offset) = (minus(to, from), minus(near, from));
    let length = dot(line, line);
    if length == 0.0 {
        return None;
    }
    // The line is in the ball from half a chord before to half a chord after its nearest point
    let nearest = dot(line, offset) / length;
    let distance = dot(offset, offset) - nearest * nearest * length;
    let half = (BORDER_DISTANCE * BORDER_DISTANCE - distance) / length;
    if half <= 0.0 {
        return None;
    }
    let half = half.sqrt();
    let (start, end) = ((nearest - half).max(0.0), (nearest + half).min(1.0));
    let at = |part: f64| {
        (
            line.0.mul_add(part, from.0),
            line.1.mul_add(part, from.1),
            line.2.mul_add(part, from.2),
        )
    };
    (start < end).then(|| (at(start), at(end)))
}

/// Adds many areas with one call, which is faster than one after the other
///
/// # Errors
///
/// If one has no size. Then it adds none of them
pub fn add_all(world: &World, areas: impl IntoIterator<Item = Area>) -> Result<()> {
    let areas: Vec<_> = areas.into_iter().map(|area| area.0).collect();
    host::set_areas(world, &areas).map_err(|name| format!("the area {name} has no size"))
}

/// Returns whether this plugin had an area with this name
pub fn remove(world: &World, name: &str) -> bool {
    host::remove_area(world, name)
}

#[must_use]
pub fn get(world: &World, name: &str) -> Option<Area> {
    host::get_area(world, name).map(Area)
}

/// All areas of this plugin in a world
#[must_use]
pub fn get_all(world: &World) -> Vec<Area> {
    host::get_areas(world).into_iter().map(Area).collect()
}

/// The areas of this plugin at a position, the one that decides first
#[must_use]
pub fn get_at(world: &World, position: Position) -> Vec<Area> {
    let areas = host::get_areas_at(world, position);
    areas.into_iter().map(Area).collect()
}

/// Everyone who is in an area of this plugin
#[must_use]
pub fn get_players(world: &World, name: &str) -> Vec<Player> {
    host::get_players(world, name)
}

/// Whether the areas of all plugins allow something at a position, or `None` if they do not say
/// anything about it
///
/// With a player, everything is allowed to the members of the area that decides
#[must_use]
pub fn is_allowed(
    world: &World,
    position: Position,
    rule: &str,
    player: Option<&Player>,
) -> Option<bool> {
    host::get_rule(world, position, rule, player)
}

/// A player who entered or left an area of this plugin
#[derive(Debug)]
pub struct Crossing {
    pub player: Player,
    /// The world of the area. A player who left it can be in another one
    pub world: World,
    pub area: Area,
}

/// Runs the handler when a player enters an area of this plugin
///
/// [`unregister_event_handler`](crate::events::unregister_event_handler) takes the returned id
pub fn on_enter(handler: impl AsyncFn(Crossing) + Send + Sync + 'static) -> u32 {
    listen(true, handler)
}

/// Runs the handler when a player leaves an area of this plugin, also when they quit
///
/// [`unregister_event_handler`](crate::events::unregister_event_handler) takes the returned id
pub fn on_leave(handler: impl AsyncFn(Crossing) + Send + Sync + 'static) -> u32 {
    listen(false, handler)
}

fn listen(entering: bool, handler: impl AsyncFn(Crossing) + Send + Sync + 'static) -> u32 {
    let id = events::register_raw(async move |event| {
        if let Ok(crossing) = event.crossed_area() {
            let crossing = Crossing {
                player: crossing.player,
                world: crossing.world,
                area: Area(crossing.area),
            };
            handler(crossing).await;
        }
    });
    host::register_crossing_handler(id, entering);
    id
}

/// Shows a player the border of an area of this plugin in particles, until they leave, the area is
/// gone or [`ShownBorder::stop`]
///
/// It is around the area at the bottom, at the top and at the height of the player. It follows
/// changes of the area
pub fn show_border(player: &Player, world: &World, name: impl Into<String>) -> ShownBorder {
    let (player, world, name) = (player.get_id(), world.get_uuid(), name.into());
    let border = ShownBorder(Arc::default());
    let shown = border.clone();
    let task = scheduler::schedule_repeating_task(0, TICKS_BETWEEN_BORDERS, move |_| {
        let is_there = show_border_once(player, world, &name);
        if !is_there {
            shown.stop();
        }
        async {}
    });
    *lock(&border.0) = Some(task);
    border
}

/// Returns whether the player and the area are still there
fn show_border_once(player: Uuid, world: Uuid, name: &str) -> bool {
    let Ok(server) = runtime::server() else {
        return false;
    };
    let player = server.get_player_by_uuid(player);
    let Some((player, world)) = player.zip(server.get_world_by_uuid(world)) else {
        return false;
    };
    let Some(area) = get(&world, name) else {
        return false;
    };
    let border = area.border_near(player.get_position());
    let particles = Particles::dust(BORDER_COLOR).size(BORDER_SIZE);
    particles.show_to([&player], &world, &border.gap(1.0));
    true
}

/// A border that a player sees, from [`show_border`]
#[derive(Clone, Debug)]
pub struct ShownBorder(Arc<Mutex<Option<u32>>>);

impl ShownBorder {
    pub fn stop(&self) {
        let task = lock(&self.0).take();
        if let Some(task) = task {
            scheduler::cancel_task(task);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Area, clip, rule};

    #[test]
    fn a_rule_is_either_allowed_or_denied() {
        let area = Area::new("spawn", (0.0, 0.0, 0.0), (1.0, 1.0, 1.0))
            .deny([rule::BUILD, rule::USE])
            .allow([rule::USE]);
        assert_eq!(area.get_rule(rule::BUILD), Some(false));
        assert_eq!(area.get_rule(rule::USE), Some(true));
        assert_eq!(area.get_rule(rule::PVP), None);
    }

    #[test]
    fn only_the_near_part_of_a_border_is_shown() {
        let (from, to) = ((-1000.0, 64.0, 0.0), (1000.0, 64.0, 0.0));
        let ends = |near| clip(from, to, near).map(|(from, to)| (from.0.round(), to.0.round()));
        assert_eq!(ends((100.0, 64.0, 0.0)), Some((76.0, 124.0)));
        assert_eq!(ends((100.0, 64.0, 30.0)), None);
        // It ends where the border does
        assert_eq!(ends((1000.0, 64.0, 0.0)), Some((976.0, 1000.0)));
    }
}
