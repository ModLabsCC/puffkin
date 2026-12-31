use puffkin_protocol::java::client::play::{
    CInitializeWorldBorder, CSetBorderCenter, CSetBorderLerpSize, CSetBorderSize,
    CSetBorderWarningDelay, CSetBorderWarningDistance,
};
use puffkin_util::math::boundingbox::BoundingBox;
use puffkin_util::math::lerp;
use puffkin_util::math::vector3::Vector3;
use puffkin_world::world_info::data_files::WorldBorderData;

use crate::entity::Entity;
use crate::net::java::JavaClient;

use super::{World, fluid_border::FluidLimits};

/// Vanilla `WorldBorder.MovingBorderExtent`.
#[derive(Clone, Copy)]
struct MovingBorderExtent {
    from: f64,
    to: f64,
    lerp_duration: f64,
    /// Ticks that are left.
    lerp_progress: i64,
}

impl MovingBorderExtent {
    fn calculate_size(&self) -> f64 {
        let progress = (self.lerp_duration - self.lerp_progress as f64) / self.lerp_duration;
        if progress < 1.0 {
            lerp(progress, self.from, self.to)
        } else {
            self.to
        }
    }
}

#[derive(Clone, Copy)]
pub struct Worldborder {
    pub center_x: f64,
    pub center_z: f64,
    /// Current diameter.
    pub size: f64,
    moving: Option<MovingBorderExtent>,
    pub portal_teleport_boundary: i32,
    pub warning_blocks: i32,
    pub warning_time: i32,
    pub damage_per_block: f64,
    pub buffer: f64,
    holds_fluids: bool,
}

impl Worldborder {
    /// Vanilla `WorldBorder.applyInitialSettings`.
    #[must_use]
    pub fn from_data(data: &WorldBorderData) -> Self {
        let mut border = Self {
            center_x: data.center_x,
            center_z: data.center_z,
            size: data.size,
            moving: None,
            portal_teleport_boundary: 29_999_984,
            warning_blocks: data.warning_blocks,
            warning_time: data.warning_time,
            damage_per_block: data.damage_per_block,
            buffer: data.safe_zone,
            holds_fluids: data.holds_fluids,
        };
        if data.lerp_time > 0 {
            border.lerp_size_to(data.lerp_target, data.lerp_time);
        }
        border
    }

    #[must_use]
    pub fn to_data(&self) -> WorldBorderData {
        WorldBorderData {
            center_x: self.center_x,
            center_z: self.center_z,
            damage_per_block: self.damage_per_block,
            safe_zone: self.buffer,
            warning_blocks: self.warning_blocks,
            warning_time: self.warning_time,
            size: self.size,
            lerp_time: self.lerp_time(),
            lerp_target: self.lerp_target(),
            holds_fluids: self.holds_fluids,
        }
    }

    /// Ticks until the border stops moving.
    #[must_use]
    pub fn lerp_time(&self) -> i64 {
        self.moving
            .as_ref()
            .map_or(0, |moving| moving.lerp_progress)
    }

    /// Diameter the border moves to, or the current one if it does not move.
    #[must_use]
    pub fn lerp_target(&self) -> f64 {
        self.moving.as_ref().map_or(self.size, |moving| moving.to)
    }

    fn lerp_size_to(&mut self, to: f64, ticks: i64) {
        self.moving = (self.size != to).then_some(MovingBorderExtent {
            from: self.size,
            to,
            lerp_duration: ticks as f64,
            lerp_progress: ticks,
        });
    }

    pub fn tick(&mut self) {
        let Some(moving) = &mut self.moving else {
            return;
        };
        moving.lerp_progress = moving.lerp_progress.saturating_sub(1);
        if moving.lerp_progress > 0 {
            self.size = moving.calculate_size();
        } else {
            self.size = moving.to;
            self.moving = None;
        }
    }

    fn initialize_packet(&self) -> CInitializeWorldBorder {
        CInitializeWorldBorder::new(
            self.center_x,
            self.center_z,
            self.size,
            self.lerp_target(),
            self.lerp_time().into(),
            self.portal_teleport_boundary.into(),
            self.warning_blocks.into(),
            self.warning_time.into(),
        )
    }

    pub fn init_client(&self, client: &JavaClient) {
        if let Ok(data) = client.serialize_packet(&self.initialize_packet()) {
            client.try_enqueue_packet(data);
        }
    }

    pub fn set_center(&mut self, world: &World, x: f64, z: f64) {
        self.center_x = x;
        self.center_z = z;

        world.broadcast_packet_all(&CSetBorderCenter::new(self.center_x, self.center_z));
    }

    /// Changes the diameter at once, or over `speed` ticks.
    pub fn set_diameter(&mut self, world: &World, diameter: f64, speed: Option<i64>) {
        if let Some(speed) = speed.filter(|ticks| *ticks > 0) {
            self.lerp_size_to(diameter, speed);
            world.broadcast_packet_all(&CSetBorderLerpSize::new(
                self.size,
                self.lerp_target(),
                self.lerp_time().into(),
            ));
        } else {
            self.size = diameter;
            self.moving = None;
            world.broadcast_packet_all(&CSetBorderSize::new(self.size));
        }
    }

    pub fn add_diameter(&mut self, world: &World, offset: f64, speed: Option<i64>) {
        self.set_diameter(world, self.size + offset, speed);
    }

    pub fn set_warning_delay(&mut self, world: &World, delay: i32) {
        self.warning_time = delay;

        world.broadcast_packet_all(&CSetBorderWarningDelay::new(self.warning_time.into()));
    }

    pub fn set_warning_distance(&mut self, world: &World, distance: i32) {
        self.warning_blocks = distance;

        world.broadcast_packet_all(&CSetBorderWarningDistance::new(self.warning_blocks.into()));
    }

    pub const fn set_damage_buffer(&mut self, buffer: f64) {
        self.buffer = buffer;
    }

    pub const fn set_damage_per_block(&mut self, damage: f64) {
        self.damage_per_block = damage;
    }

    #[must_use]
    pub const fn holds_fluids(&self) -> bool {
        self.holds_fluids
    }

    /// Sets whether water and lava can't flow over the border from the inside. What has already
    /// flowed out dries up. In vanilla they don't care about the border.
    pub const fn set_holds_fluids(&mut self, holds_fluids: bool) {
        self.holds_fluids = holds_fluids;
    }

    /// The blocks for which [`Self::contains`] is true, if the border holds fluids.
    pub(super) fn fluid_limits(&self) -> Option<FluidLimits> {
        let half = self.size / 2.0;
        self.holds_fluids.then(|| FluidLimits {
            min_x: (self.center_x - half).ceil() as i32,
            max_x: ((self.center_x + half).ceil() as i32).saturating_sub(1),
            min_z: (self.center_z - half).ceil() as i32,
            max_z: ((self.center_z + half).ceil() as i32).saturating_sub(1),
        })
    }

    pub fn reset(&mut self, world: &World) {
        self.center_x = 0.0;
        self.center_z = 0.0;
        self.size = 29_999_984.0;
        self.moving = None;
        self.portal_teleport_boundary = 29_999_984;
        self.warning_blocks = 5;
        self.warning_time = 15;
        self.damage_per_block = 0.2;
        self.buffer = 5.0;
        self.holds_fluids = false;

        world.broadcast_packet_all(&self.initialize_packet());
    }

    #[must_use]
    pub fn get_distance_to_border(&self, x: f64, z: f64) -> f64 {
        let half = self.size / 2.0;
        let from_west = x - (self.center_x - half);
        let from_east = self.center_x + half - x;
        let from_north = z - (self.center_z - half);
        let from_south = self.center_z + half - z;
        from_west.min(from_east).min(from_north).min(from_south)
    }

    /// Pulls `x` and `z` just inside the border.
    #[must_use]
    pub fn clamp_to_bounds(&self, position: Vector3<f64>) -> Vector3<f64> {
        let half = self.size / 2.0;
        let inset = f64::from(1.0e-5f32);
        Vector3::new(
            position
                .x
                .clamp(self.center_x - half, self.center_x + half - inset),
            position.y,
            position
                .z
                .clamp(self.center_z - half, self.center_z + half - inset),
        )
    }

    #[must_use]
    pub fn is_within_bounds(&self, x: f64, z: f64, margin: f64) -> bool {
        let half = self.size / 2.0;
        x >= self.center_x - half - margin
            && x < self.center_x + half + margin
            && z >= self.center_z - half - margin
            && z < self.center_z + half + margin
    }

    #[must_use]
    pub fn is_inside_close_to_border(&self, entity: &Entity, bounding_box: &BoundingBox) -> bool {
        let size = (bounding_box.max.x - bounding_box.min.x)
            .abs()
            .max((bounding_box.max.z - bounding_box.min.z).abs())
            .max(1.0);
        let pos = entity.pos.load();
        self.get_distance_to_border(pos.x, pos.z) < size * 2.0
            && self.is_within_bounds(pos.x, pos.z, size)
    }

    #[must_use]
    pub fn collision_shape_contains(&self, bounding_box: &BoundingBox) -> bool {
        let half = self.size / 2.0;
        let min_x = (self.center_x - half).floor();
        let max_x = (self.center_x + half).ceil();
        let min_z = (self.center_z - half).floor();
        let max_z = (self.center_z + half).ceil();
        bounding_box.min.x >= min_x
            && bounding_box.max.x <= max_x
            && bounding_box.min.z >= min_z
            && bounding_box.max.z <= max_z
    }

    #[must_use]
    pub fn contains(&self, x: f64, z: f64) -> bool {
        self.is_within_bounds(x, z, 0.0)
    }

    #[must_use]
    pub fn distance_to_border(&self, x: f64, z: f64) -> f64 {
        let half = self.size / 2.0;
        let from_west = x - (self.center_x - half);
        let from_east = (self.center_x + half) - x;
        let from_north = z - (self.center_z - half);
        let from_south = (self.center_z + half) - z;
        from_west.min(from_east).min(from_north).min(from_south)
    }

    #[must_use]
    pub fn no_border_collision(&self, x: f64, z: f64, bounding_box: &BoundingBox) -> bool {
        let half = self.size / 2.0;
        let x_size = bounding_box.max.x - bounding_box.min.x;
        let z_size = bounding_box.max.z - bounding_box.min.z;
        let margin = x_size.abs().max(z_size.abs()).max(1.0);
        let is_inside_close_to_border = self.distance_to_border(x, z) < margin * 2.0
            && x >= self.center_x - half - margin
            && x < self.center_x + half + margin
            && z >= self.center_z - half - margin
            && z < self.center_z + half + margin;
        !is_inside_close_to_border
            || (bounding_box.min.x >= self.center_x - half
                && bounding_box.max.x <= self.center_x + half
                && bounding_box.min.z >= self.center_z - half
                && bounding_box.max.z <= self.center_z + half)
    }

    /// Vanilla `WorldBorder.isWithinBounds(AABB)`: checks half-open `[min, max)` border bounds.
    #[must_use]
    pub fn is_within_bounds_aabb(&self, bounding_box: &BoundingBox) -> bool {
        let inset = f64::from(1.0e-5f32);
        self.is_within_bounds(bounding_box.min.x, bounding_box.min.z, 0.0)
            && self.is_within_bounds(bounding_box.max.x - inset, bounding_box.max.z - inset, 0.0)
    }

    #[must_use]
    pub fn contains_block(&self, x: i32, z: i32) -> bool {
        self.contains(f64::from(x), f64::from(z))
            && self.contains(f64::from(x + 1), f64::from(z + 1))
    }

    #[must_use]
    pub fn contains_chunk(&self, chunk_x: i32, chunk_z: i32) -> bool {
        let min_x = f64::from(chunk_x << 4);
        let min_z = f64::from(chunk_z << 4);
        let max_x = f64::from((chunk_x << 4) + 15);
        let max_z = f64::from((chunk_z << 4) + 15);
        self.contains(min_x, min_z) && self.contains(max_x, max_z)
    }

    #[must_use]
    pub fn clamp_block(&self, x: i32, z: i32) -> (i32, i32) {
        let half = self.size / 2.0;
        // A border narrower than one block spans no block boundary, leaving `max`
        // below `min`. `Ord::clamp` panics on an inverted range, so collapse the
        // range onto the single block that holds the centre instead.
        let min_x = (self.center_x - half).floor() as i32;
        let max_x = ((self.center_x + half).floor() as i32 - 1).max(min_x);
        let min_z = (self.center_z - half).floor() as i32;
        let max_z = ((self.center_z + half).floor() as i32 - 1).max(min_z);
        (x.clamp(min_x, max_x), z.clamp(min_z, max_z))
    }

    /// Clamps a position into the border on the horizontal axes.
    #[must_use]
    pub fn clamp_to_bound(&self, x: f64, z: f64) -> (f64, f64) {
        // Unlike `f64::clamp`, an inverted range does not panic.
        let clamp = |value: f64, min: f64, max: f64| if value < min { min } else { value.min(max) };
        let half = self.size / 2.0;
        let margin = f64::from(1.0E-5f32);
        (
            clamp(x, self.center_x - half, self.center_x + half - margin),
            clamp(z, self.center_z - half, self.center_z + half - margin),
        )
    }
}

#[cfg(test)]
mod tests {
    use puffkin_util::math::boundingbox::BoundingBox;
    use puffkin_util::math::vector3::Vector3;

    use super::{WorldBorderData, Worldborder};

    fn centered_border(diameter: f64) -> Worldborder {
        Worldborder::from_data(&WorldBorderData {
            size: diameter,
            ..WorldBorderData::default()
        })
    }

    /// Sizes from vanilla 26.4.1, which was saved and loaded again after three ticks.
    #[test]
    fn a_moving_border_continues_after_a_restart() {
        let mut border = centered_border(1000.0);
        border.lerp_size_to(333.3, 7);
        let tick = |border: &mut Worldborder| {
            border.tick();
            (border.size, border.lerp_time())
        };

        assert_eq!(tick(&mut border), (904.757_142_857_142_9, 6));
        assert_eq!(tick(&mut border), (809.514_285_714_285_7, 5));
        assert_eq!(tick(&mut border), (714.271_428_571_428_5, 4));

        let mut border = Worldborder::from_data(&border.to_data());
        assert_eq!(border.lerp_target(), 333.3);
        assert_eq!(tick(&mut border), (619.028_571_428_571_4, 3));
        assert_eq!(tick(&mut border), (523.785_714_285_714_2, 2));
        assert_eq!(tick(&mut border), (428.542_857_142_857_14, 1));
        assert_eq!(tick(&mut border), (333.3, 0));
        assert_eq!(tick(&mut border), (333.3, 0));
    }

    /// `find_safe_location` only falls through to the `clamp_block` fallback
    /// because a zero-width border rejects every candidate it scans: `contains`
    /// reduces to `x >= center && x < center`, which no coordinate satisfies.
    #[test]
    fn a_zero_width_border_contains_no_block() {
        let border = centered_border(0.0);

        assert!(!border.contains_block(0, 0));
        assert!(
            (-32..=32).all(|x| (-32..=32).all(|z| !border.contains_block(x, z))),
            "a zero-width border should contain no block in the portal search area"
        );
    }

    /// The edges can be in the middle of a block.
    #[test]
    fn fluid_limits_are_the_blocks_in_the_border() {
        for (center, size) in [(0.0, 4.0), (0.5, 4.0), (-7.3, 5.0), (3.0, 1.0), (0.0, 0.0)] {
            let mut border = centered_border(size);
            (border.center_x, border.center_z) = (center, -center);
            assert_eq!(border.fluid_limits(), None);
            border.set_holds_fluids(true);
            let limits = border.fluid_limits().unwrap();
            for (x, z) in (-16..16).flat_map(|x| (-16..16).map(move |z| (x, z))) {
                let is_inside = border.contains(f64::from(x), f64::from(z));
                assert_eq!(
                    limits.contains(x, z),
                    is_inside,
                    "{x} {z} of {size} at {center}"
                );
            }
        }
    }

    /// `/worldborder set 0` is accepted, because the command's consumer is
    /// `BoundedNumArgumentConsumer::new().min(0.0)` and that bound is inclusive.
    #[test]
    fn clamp_block_handles_a_zero_width_border() {
        let border = centered_border(0.0);

        assert_eq!(border.clamp_block(0, 0), (0, 0));
        assert_eq!(border.clamp_block(100, -100), (0, 0));
    }

    /// A centre off the block grid puts both edges inside the same block, so the
    /// border spans no block boundary even though its diameter is not zero.
    #[test]
    fn clamp_block_handles_a_border_narrower_than_one_block() {
        let border = Worldborder::from_data(&WorldBorderData {
            center_x: 0.5,
            center_z: 0.5,
            size: 0.5,
            ..WorldBorderData::default()
        });

        assert_eq!(border.clamp_block(100, -100), (0, 0));
    }

    #[test]
    fn clamp_block_still_clamps_a_normal_border() {
        let border = centered_border(10.0);

        assert_eq!(border.clamp_block(100, 100), (4, 4));
        assert_eq!(border.clamp_block(-100, -100), (-5, -5));
        assert_eq!(border.clamp_block(2, -3), (2, -3));
    }

    #[test]
    fn is_within_bounds_aabb_checks_unrounded_border_edges() {
        let border = centered_border(3.0); // [-1.5, 1.5)
        let inside = BoundingBox::new(Vector3::new(-1.5, 0.0, -1.5), Vector3::new(1.5, 2.0, 1.5));
        let crossing_max =
            BoundingBox::new(Vector3::new(1.0, 0.0, 0.0), Vector3::new(1.51, 2.0, 1.0));
        let outside_min =
            BoundingBox::new(Vector3::new(-1.51, 0.0, 0.0), Vector3::new(0.0, 2.0, 1.0));

        assert!(border.is_within_bounds_aabb(&inside));
        assert!(!border.is_within_bounds_aabb(&crossing_max));
        assert!(!border.is_within_bounds_aabb(&outside_min));
    }

    #[test]
    fn contains_chunk_matches_chunk_edges() {
        let border = centered_border(32.0); // [-16.0, 16.0): chunks (-1..=0, -1..=0)
        assert!(border.contains_chunk(0, 0));
        assert!(border.contains_chunk(-1, -1));
        assert!(!border.contains_chunk(1, 0));
        assert!(!border.contains_chunk(-2, 0));

        let border = centered_border(200.0); // [-100, 100)
        assert!(border.contains_chunk(5, -6));
        assert!(!border.contains_chunk(6, 0)); // X = 96..=111
        assert!(!border.contains_chunk(0, -7)); // Z = -112..=-97
    }
}
