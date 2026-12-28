//! Turns textured rectangles into flat cubes.

use super::model::{Direction, Face, Vec3, require};

const SAME_POINT: f32 = 0.001;
const SAME_PIXEL: f32 = 0.01;

#[derive(Clone, Copy)]
pub struct Vertex {
    pub point: Vec3,
    /// The point of the texture in pixels.
    pub u: f32,
    pub v: f32,
}

impl Vertex {
    pub fn is_at(&self, point: Vec3) -> bool {
        (self.point - point).length() < SAME_POINT
    }

    pub fn has_pixel(&self, u: f32, v: f32) -> bool {
        (self.u - u).abs() < SAME_PIXEL && (self.v - v).abs() < SAME_PIXEL
    }
}

/// The box around the vertices, and the corners of one side in the order that CPM draws them.
pub fn corners(vertices: &[Vertex], direction: Direction) -> Option<(Vec3, Vec3, [Vec3; 4])> {
    let points = || vertices.iter().map(|vertex| vertex.point);
    let min = points().reduce(|a, b| Vec3::new(a.x.min(b.x), a.y.min(b.y), a.z.min(b.z)))?;
    let max = points().reduce(|a, b| Vec3::new(a.x.max(b.x), a.y.max(b.y), a.z.max(b.z)))?;
    let (a, b) = (min, max);
    let corners = match direction {
        Direction::Up => [
            (b.x, a.y, b.z),
            (a.x, a.y, b.z),
            (a.x, a.y, a.z),
            (b.x, a.y, a.z),
        ],
        Direction::Down => [
            (b.x, b.y, a.z),
            (a.x, b.y, a.z),
            (a.x, b.y, b.z),
            (b.x, b.y, b.z),
        ],
        Direction::North => [
            (b.x, a.y, a.z),
            (a.x, a.y, a.z),
            (a.x, b.y, a.z),
            (b.x, b.y, a.z),
        ],
        Direction::South => [
            (a.x, a.y, b.z),
            (b.x, a.y, b.z),
            (b.x, b.y, b.z),
            (a.x, b.y, b.z),
        ],
        Direction::East => [
            (b.x, a.y, b.z),
            (b.x, a.y, a.z),
            (b.x, b.y, a.z),
            (b.x, b.y, b.z),
        ],
        Direction::West => [
            (a.x, a.y, a.z),
            (a.x, a.y, b.z),
            (a.x, b.y, b.z),
            (a.x, b.y, a.z),
        ],
    };
    Some((min, max, corners.map(Vec3::from)))
}

/// The face that has the pixels of the vertices at its corners. `None` if the texture isn't
/// applied as a rectangle.
pub fn matching_face(vertices: &[Vertex]) -> Option<Face> {
    let bounds = |value: fn(&Vertex) -> f32| {
        let values = || vertices.iter().map(value);
        let min = values().fold(f32::INFINITY, f32::min);
        let max = values().fold(f32::NEG_INFINITY, f32::max);
        (min.round() as i32, max.round() as i32)
    };
    let (us, vs) = (bounds(|vertex| vertex.u), bounds(|vertex| vertex.v));
    let flipped = |(min, max): (i32, i32)| [(min, max), (max, min)];
    let mut faces = (flipped(us).into_iter()).flat_map(|(start_u, end_u)| {
        (flipped(vs).into_iter()).flat_map(move |(start_v, end_v)| {
            (0..4).map(move |quarter_turns| Face {
                start: (start_u, start_v),
                end: (end_u, end_v),
                quarter_turns,
            })
        })
    });
    faces.find(|face| {
        (vertices.iter().enumerate()).all(|(index, vertex)| {
            let (u, v) = face.corner(index);
            vertex.has_pixel(u as f32, v as f32)
        })
    })
}

/// Whether the vertices of two triangles are the corners of a rectangle, each with one pixel.
pub fn is_covered(vertices: &[Vertex], corners: &[Vertex]) -> Option<()> {
    require(vertices.iter().all(|vertex| {
        (corners.iter())
            .any(|corner| corner.is_at(vertex.point) && corner.has_pixel(vertex.u, vertex.v))
    }))
}
