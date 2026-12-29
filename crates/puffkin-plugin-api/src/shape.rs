//! Particles along lines, circles and other shapes
//!
//! ```rust,ignore
//! let ring = Shape::circle((0.5, 70.0, 0.5), 3.0);
//! Particles::dust(0xff_88_00).size(1.5).show(&world, &ring);
//! // Only for one player
//! Particles::new(Particle::HappyVillager).show_to([&player], &world, &Shape::block(position));
//! ```
//!
//! The server gets a whole shape with one call. Particles fade by themselves, so show a shape again
//! with a [task](crate::scheduler) for as long as it should stay
//!
//! # Bedrock
//!
//! Bedrock Edition has other particles than Java Edition. The server shows the one that looks the
//! same, and nothing if there is none. Those of a [size](Particles::size) or a
//! [block](Particles::block) are among the ones it does not show like that. The
//! [docs](https://puffcube.net/puffkin/docs/particles) list all of them

use std::f64::consts::{PI, TAU};

use crate::{
    Block, Player, World,
    common::{BlockPos, Position},
    particles::Particle,
    player::{ParticleShape, show_particles},
};

/// Enough for a shape that fills the view. Larger ones get wider gaps
const MAX_PLACES: f64 = 4096.0;
const DEFAULT_GAP: f64 = 0.25;
const MIN_GAP: f64 = 0.01;
/// The alpha of a color
const OPAQUE: u32 = 0xff_00_00_00;

/// Places next to each other, such as along a circle
#[derive(Clone, Debug)]
#[must_use = "a shape is only a description"]
pub struct Shape {
    figure: Figure,
    gap: f64,
}

#[derive(Clone, Debug)]
enum Figure {
    Places(Vec<Position>),
    Lines(Vec<(Position, Position)>),
    Spiral {
        center: Position,
        radius: f64,
        height: f64,
        turns: f64,
    },
    Ball {
        center: Position,
        radius: f64,
    },
}

impl Shape {
    const fn new(figure: Figure) -> Self {
        Self {
            figure,
            gap: DEFAULT_GAP,
        }
    }

    pub fn line(from: Position, to: Position) -> Self {
        Self::new(Figure::Lines(vec![(from, to)]))
    }

    pub(crate) fn lines(lines: impl IntoIterator<Item = (Position, Position)>) -> Self {
        Self::new(Figure::Lines(lines.into_iter().collect()))
    }

    /// A flat circle
    pub const fn circle(center: Position, radius: f64) -> Self {
        Self::spiral(center, radius, 0.0, 1.0)
    }

    /// The outside of a ball
    pub const fn ball(center: Position, radius: f64) -> Self {
        Self::new(Figure::Ball { center, radius })
    }

    /// A circle that goes up while it turns around, or down with a negative height. The center is the
    /// one of its lower end
    pub const fn spiral(center: Position, radius: f64, height: f64, turns: f64) -> Self {
        Self::new(Figure::Spiral {
            center,
            radius,
            height,
            turns,
        })
    }

    /// The edges of a block
    pub fn block(block: impl Into<BlockPos>) -> Self {
        let block = block.into();
        Self::blocks(block, block)
    }

    /// The edges around all blocks between two corners, which are part of it
    pub fn blocks(from: impl Into<BlockPos>, to: impl Into<BlockPos>) -> Self {
        let (from, to) = (from.into(), to.into());
        let low = |from: i32, to: i32| f64::from(from.min(to));
        let high = |from: i32, to: i32| f64::from(from.max(to)) + 1.0;
        Self::area(
            (low(from.x, to.x), low(from.y, to.y), low(from.z, to.z)),
            (high(from.x, to.x), high(from.y, to.y), high(from.z, to.z)),
        )
    }

    /// The edges of an area between two corners
    pub fn area(from: Position, to: Position) -> Self {
        let corners = [
            (from.0, from.2),
            (to.0, from.2),
            (to.0, to.2),
            (from.0, to.2),
        ];
        Self::outline(corners, from.1, to.1)
    }

    /// The edges of an area with any number of corners, each of which is an x and a z
    pub fn outline(
        corners: impl IntoIterator<Item = (f64, f64)>,
        lowest: f64,
        highest: f64,
    ) -> Self {
        let corners: Vec<_> = corners.into_iter().collect();
        let next = corners.iter().cycle().skip(1);
        let lines = corners.iter().zip(next).flat_map(|(corner, next)| {
            let at = |corner: &(f64, f64), y| (corner.0, y, corner.1);
            [
                (at(corner, lowest), at(next, lowest)),
                (at(corner, highest), at(next, highest)),
                (at(corner, lowest), at(corner, highest)),
            ]
        });
        Self::new(Figure::Lines(lines.collect()))
    }

    /// Any other places
    pub fn places(places: impl IntoIterator<Item = Position>) -> Self {
        Self::new(Figure::Places(places.into_iter().collect()))
    }

    /// How far it is from one place to the next. Without it, that is a quarter of a block
    ///
    /// It is wider for a shape that would need more than 4096 places
    pub const fn gap(mut self, blocks: f64) -> Self {
        self.gap = blocks.max(MIN_GAP);
        self
    }

    /// Where the particles are, for a shape that you want to change
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "it is positive and small"
    )]
    pub fn get_places(&self) -> Vec<Position> {
        let steps = |length: f64| (length / self.gap).round().clamp(1.0, MAX_PLACES);
        match &self.figure {
            Figure::Places(places) => places.clone(),
            Figure::Lines(lines) => {
                let length: f64 = lines.iter().map(|(from, to)| distance(*from, *to)).sum();
                let gap = self.gap.max(length / MAX_PLACES);
                let places = lines.iter().flat_map(|(from, to)| {
                    let steps = (distance(*from, *to) / gap).round().max(1.0);
                    (0..=steps as u32).map(move |step| between(*from, *to, f64::from(step) / steps))
                });
                places.collect()
            }
            Figure::Spiral {
                center: (x, y, z),
                radius,
                height,
                turns,
            } => {
                let steps = steps((TAU * radius * turns).hypot(*height));
                (0..steps as u32)
                    .map(|step| {
                        let done = f64::from(step) / steps;
                        let (sin, cos) = (TAU * turns * done).sin_cos();
                        (x + radius * cos, y + height * done, z + radius * sin)
                    })
                    .collect()
            }
            Figure::Ball {
                center: (x, y, z),
                radius,
            } => {
                // Each place turns further by the golden angle, which leaves about the same space
                // around all of them
                let golden_angle = PI * (3.0 - 5.0f64.sqrt());
                let steps = steps(4.0 * PI * radius * radius / self.gap);
                (0..steps as u32)
                    .map(|step| {
                        let height = 1.0 - (2.0 * f64::from(step) + 1.0) / steps;
                        let around = (1.0 - height * height).sqrt() * radius;
                        let (sin, cos) = (golden_angle * f64::from(step)).sin_cos();
                        (x + around * cos, y + radius * height, z + around * sin)
                    })
                    .collect()
            }
        }
    }
}

fn distance(from: Position, to: Position) -> f64 {
    (to.0 - from.0).hypot(to.1 - from.1).hypot(to.2 - from.2)
}

fn between(from: Position, to: Position, done: f64) -> Position {
    (
        (to.0 - from.0).mul_add(done, from.0),
        (to.1 - from.1).mul_add(done, from.1),
        (to.2 - from.2).mul_add(done, from.2),
    )
}

/// What the particles of a [`Shape`] look like
#[derive(Clone, Debug)]
#[must_use = "particles have to be shown"]
pub struct Particles {
    particle: Particle,
    color: u32,
    to_color: u32,
    size: f32,
    block_state: u16,
    spread: f32,
    speed: f32,
    count: i32,
    far: bool,
}

impl Particles {
    pub const fn new(particle: Particle) -> Self {
        Self {
            particle,
            color: 0xff_ff_ff,
            to_color: 0xff_ff_ff,
            size: 1.0,
            block_state: 0,
            spread: 0.0,
            speed: 0.0,
            count: 1,
            far: false,
        }
    }

    /// Dust in a color such as `0xff_88_00`
    pub const fn dust(color: u32) -> Self {
        Self::new(Particle::Dust).color(color)
    }

    /// Pieces of a block such as `stone`, or air if there is no such block
    pub fn block(block: &str) -> Self {
        let mut particles = Self::new(Particle::Block);
        particles.block_state = Block::from_name(block).map_or(0, |block| block.default_state_id);
        particles
    }

    /// The color of `Dust`, `DustColorTransition`, `EntityEffect`, `Effect`, `InstantEffect`,
    /// `TintedLeaves` and `Flash`. The others always have their own
    pub const fn color(mut self, color: u32) -> Self {
        self.color = color;
        self
    }

    /// The color that dust gets while it fades
    pub const fn fade_to(mut self, color: u32) -> Self {
        self.particle = Particle::DustColorTransition;
        self.to_color = color;
        self
    }

    /// How large dust is, from 0.01 to 4. Without it, that is 1
    pub const fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    /// Lets them appear up to about this many blocks away from their place
    pub const fn spread(mut self, blocks: f32) -> Self {
        self.spread = blocks;
        self
    }

    /// How fast they fly away. They stay at their place without it
    pub const fn speed(mut self, speed: f32) -> Self {
        self.speed = speed;
        self
    }

    /// How many appear at each place. Without it, that is one
    pub const fn count(mut self, count: u32) -> Self {
        self.count = count.cast_signed();
        self
    }

    /// Shows them up to 512 blocks away instead of 32, and also to players who set their game to few
    /// particles
    pub const fn far(mut self) -> Self {
        self.far = true;
        self
    }

    /// Shows them to everyone near the shape
    pub fn show(&self, world: &World, shape: &Shape) {
        show_particles(world, &self.with_places(shape), None);
    }

    /// Shows them to some players, of whom only those near the shape see them
    pub fn show_to<'a>(
        &self,
        players: impl IntoIterator<Item = &'a Player>,
        world: &World,
        shape: &Shape,
    ) {
        let players: Vec<_> = players.into_iter().collect();
        show_particles(world, &self.with_places(shape), Some(&players));
    }

    fn with_places(&self, shape: &Shape) -> ParticleShape {
        ParticleShape {
            particle: self.particle,
            options: self.options(),
            spread: (self.spread, self.spread, self.spread),
            speed: self.speed,
            count: self.count,
            far: self.far,
            places: shape.get_places(),
        }
    }

    /// What Java clients read after the particle, or `None` if the default of the server is fine
    fn options(&self) -> Option<Vec<u8>> {
        let color = (self.color | OPAQUE).to_be_bytes();
        let size = self.size.to_be_bytes();
        Some(match self.particle {
            Particle::Dust | Particle::Effect | Particle::InstantEffect => [color, size].concat(),
            Particle::DustColorTransition => {
                [color, (self.to_color | OPAQUE).to_be_bytes(), size].concat()
            }
            Particle::EntityEffect | Particle::TintedLeaves | Particle::Flash => color.to_vec(),
            Particle::Block
            | Particle::BlockMarker
            | Particle::FallingDust
            | Particle::DustPillar
            | Particle::BlockCrumble => var_int(self.block_state),
            _ => return None,
        })
    }
}

fn var_int(mut number: u16) -> Vec<u8> {
    let mut bytes = Vec::new();
    while number >= 0x80 {
        bytes.push((number & 0x7f) as u8 | 0x80);
        number >>= 7;
    }
    bytes.push(number as u8);
    bytes
}

#[cfg(test)]
mod tests {
    use super::{Particles, Shape, distance, var_int};
    use crate::{common::BlockPos, common::Position, particles::Particle};

    const CENTER: Position = (10.0, 64.0, -5.0);

    fn assert_close(left: f64, right: f64) {
        assert!((left - right).abs() < 1e-9, "{left} is not {right}");
    }

    #[test]
    fn a_line_begins_and_ends_at_its_ends() {
        let places = Shape::line((0.0, 0.0, 0.0), (3.0, 0.0, 4.0))
            .gap(0.5)
            .get_places();
        assert_eq!(places.len(), 11);
        assert_eq!(places[0], (0.0, 0.0, 0.0));
        assert_eq!(places[10], (3.0, 0.0, 4.0));
        assert_close(distance(places[4], places[5]), 0.5);
    }

    #[test]
    fn all_of_a_circle_and_a_ball_is_as_far_from_the_center() {
        for shape in [Shape::circle(CENTER, 3.0), Shape::ball(CENTER, 3.0)] {
            let places = shape.get_places();
            assert!(places.len() > 70);
            for place in places {
                assert_close(distance(place, CENTER), 3.0);
            }
        }
        // The last place is not again the first one
        let circle = Shape::circle(CENTER, 1.0).get_places();
        assert!(distance(circle[0], circle[circle.len() - 1]) > 0.2);
    }

    #[test]
    fn a_spiral_goes_up_while_it_turns() {
        let places = Shape::spiral(CENTER, 1.0, 4.0, 2.0).gap(0.1).get_places();
        assert_eq!(places[0], (11.0, 64.0, -5.0));
        let half = places[places.len() / 2];
        assert!((half.1 - 66.0).abs() < 0.05 && (half.0 - 11.0).abs() < 0.05);
        assert!(places.is_sorted_by(|a, b| a.1 < b.1));
    }

    #[test]
    fn blocks_have_their_edges_around_both_corners() {
        let corner = |x, y, z| BlockPos { x, y, z };
        let places = Shape::blocks(corner(2, 5, 3), corner(0, 4, 3)).get_places();
        let range = |of: fn(&Position) -> f64| {
            let all = places.iter().map(of);
            (
                all.clone().fold(f64::MAX, f64::min),
                all.fold(f64::MIN, f64::max),
            )
        };
        assert_eq!(range(|place| place.0), (0.0, 3.0));
        assert_eq!(range(|place| place.1), (4.0, 6.0));
        assert_eq!(range(|place| place.2), (3.0, 4.0));
        // Each place is on at least two sides
        assert!(places.iter().all(|(x, y, z)| {
            let sides = [
                *x == 0.0 || *x == 3.0,
                *y == 4.0 || *y == 6.0,
                *z == 3.0 || *z == 4.0,
            ];
            sides.into_iter().filter(|side| *side).count() >= 2
        }));
    }

    #[test]
    fn a_large_shape_gets_wider_gaps() {
        let far = Shape::area((0.0, -64.0, 0.0), (5000.0, 320.0, 5000.0));
        for shape in [
            far,
            Shape::ball(CENTER, 500.0),
            Shape::circle(CENTER, 5000.0),
        ] {
            let places = shape.get_places().len();
            assert!((3000..=4200).contains(&places), "{places}");
        }
    }

    #[test]
    fn options_are_what_the_client_reads() {
        // Vanilla `DustParticleOptions.STREAM_CODEC`: the color as an int, the scale as a float
        let dust = Particles::dust(0xff_88_00).size(1.5);
        let bytes = [0xff, 0xff, 0x88, 0x00, 0x3f, 0xc0, 0, 0];
        assert_eq!(dust.options().as_deref(), Some(&bytes[..]));
        let fading = dust.fade_to(0x00_00_ff).options();
        assert_eq!(fading.map(|options| options.len()), Some(12));
        assert_eq!(Particles::new(Particle::Flame).options(), None);
        assert_eq!(var_int(300), [0xac, 0x02]);
    }
}
