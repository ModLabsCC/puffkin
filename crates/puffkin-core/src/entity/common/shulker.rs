//! The space an opening shulker or shulker box takes.

use puffkin_data::BlockDirection;
use puffkin_util::math::boundingbox::BoundingBox;
use puffkin_util::math::vector3::Vector3;

#[must_use]
pub fn progress_aabb(
    size: f32,
    direction: BlockDirection,
    from: f32,
    to: f32,
    pos: Vector3<f64>,
) -> BoundingBox {
    let size = f64::from(size);
    let offset = direction.to_offset();
    let movement = Vector3::new(
        f64::from(offset.x),
        f64::from(offset.y),
        f64::from(offset.z),
    );
    let mut bounds = BoundingBox {
        min: Vector3::new(-size * 0.5, 0.0, -size * 0.5),
        max: Vector3::new(size * 0.5, size, size * 0.5),
    }
    .expand_towards(
        movement.x * f64::from(from.max(to)) * size,
        movement.y * f64::from(from.max(to)) * size,
        movement.z * f64::from(from.max(to)) * size,
    );
    let inset = (1.0 + f64::from(from.min(to))) * size;
    match direction {
        BlockDirection::Down => bounds.max.y -= inset,
        BlockDirection::Up => bounds.min.y += inset,
        BlockDirection::North => bounds.max.z -= inset,
        BlockDirection::South => bounds.min.z += inset,
        BlockDirection::West => bounds.max.x -= inset,
        BlockDirection::East => bounds.min.x += inset,
    }
    bounds.shift(pos)
}
