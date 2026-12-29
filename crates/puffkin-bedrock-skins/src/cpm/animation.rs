//! Moving parts of a texture, like blinking eyes and animated clothes.
//!
//! Accessories that are moved by Bedrock's own animations stay still.

use puffkin_protocol::bedrock::client::{Skin, SkinAnimation};
use rustc_hash::{FxHashMap, FxHashSet};
use serde::Deserialize;

use super::{
    geometry,
    model::{
        Cube, Direction, Image, Model, Part, TextureAnimation, Vec3, from_bedrock, require,
        single_face,
    },
    surface::{Vertex, corners, matching_face},
};

const FACE: u32 = 1;
const BODY: u32 = 3;
const BLINKING: u32 = 1;

const MAX_ANIMATIONS: usize = 8;
const MAX_BONES: usize = 128;
const MAX_VERTICES: usize = 256;
const MAX_POLYGONS: usize = 64;
const MAX_FRAME_SIDE: u32 = 128;
const MAX_HEIGHT: u32 = 4096;
const MAX_CUBES: usize = 256;
const MAX_TEXTURE_SIDE: u32 = 1024;
/// Up to here a texture has room for frames next to each other.
const WIDE_TEXTURE_SIDE: u32 = 256;

const FRAME_TIME: u32 = 50;
/// Bedrock doesn't send how often the eyes blink. They are open for three seconds and closed for
/// a tenth of one.
const OPEN_FRAMES: u32 = 60;
const CLOSED_FRAMES: u32 = 2;
/// CPM needs all frames of an animation in one strip, so tall ones are split into bands.
const BAND_HEIGHT: u32 = 16;
/// Keeps the animated face from flickering with the one below it.
const FACE_DISTANCE: f32 = 0.01;

#[derive(Deserialize)]
struct Bone {
    name: String,
    parent: Option<String>,
    rotation: Option<Vec3>,
    poly_mesh: Option<Mesh>,
    bind_pose_rotation: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct Mesh {
    normalized_uvs: bool,
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    uvs: Vec<[f32; 2]>,
    /// The position, normal and texture point of each corner.
    polys: Vec<[[usize; 3]; 4]>,
}

/// Adds the animations of the skin to its model. One that doesn't work is left out.
pub fn add_all(model: &mut Model, skin: &Skin) {
    if skin.animations.len() > MAX_ANIMATIONS {
        return;
    }
    for animation in &skin.animations {
        if let Some(animated) = with_animation(model, skin, animation) {
            *model = animated;
        }
    }
}

fn with_animation(model: &Model, skin: &Skin, animation: &SkinAnimation) -> Option<Model> {
    let kind = animation.animation_type;
    require(kind == FACE || kind == BODY)?;
    let frames = animation.frames as u32;
    require((2..=32).contains(&frames) && animation.frames.fract() == 0.0)?;
    require(animation.image_width <= MAX_FRAME_SIDE && animation.image_height <= MAX_HEIGHT)?;
    require(animation.image_height.is_multiple_of(frames))?;
    let film = Image::new(
        animation.image_width,
        animation.image_height,
        animation.image_data.clone(),
    )?;
    let (width, height) = (film.width, film.height / frames);
    require(height <= MAX_FRAME_SIDE)?;
    let sequence: Vec<u32> = match animation.expression_type {
        0 => (0..frames).collect(),
        BLINKING => {
            require(frames == 2)?;
            let open = std::iter::repeat_n(0, OPEN_FRAMES as usize);
            open.chain(std::iter::repeat_n(1, CLOSED_FRAMES as usize))
                .collect()
        }
        _ => return None,
    };

    let (at, size) = changed_part(&film, height, frames)?;
    let first_row = model.texture.height;
    let animations = place(
        model,
        (width, height),
        kind,
        at,
        size,
        sequence.len() as u32,
    );
    let texture = atlas(model, &film, height, &animations, &sequence)?;

    let mut animated = Model {
        texture,
        ..model.clone()
    };
    let cubes = overlay(skin, kind, &film, height, first_row)?;
    require(!cubes.is_empty() && animated.cubes.len() + cubes.len() <= MAX_CUBES)?;
    for cube in cubes {
        animated.add(cube)?;
    }
    animated.animations.extend(animations);
    // The file must not become too large.
    animated.encode()?;
    Some(animated)
}

/// The rectangle in which frames differ from the first one.
fn changed_part(film: &Image, height: u32, frames: u32) -> Option<((u32, u32), (u32, u32))> {
    let changes = |x: u32, y: u32| {
        (1..frames).any(|frame| film.row(x, y, 1) != film.row(x, y + frame * height, 1))
    };
    let mut changed = (0..height)
        .flat_map(|y| (0..film.width).map(move |x| (x, y)))
        .filter(|(x, y)| changes(*x, *y));
    let first = changed.next()?;
    let (min, max) = changed.fold((first, first), |(min, max), (x, y)| {
        ((min.0.min(x), min.1.min(y)), (max.0.max(x), max.1.max(y)))
    });
    Some((min, (max.0 - min.0 + 1, max.1 - min.1 + 1)))
}

/// Finds room for the frames below the texture.
fn place(
    model: &Model,
    (width, height): (u32, u32),
    kind: u32,
    at: (u32, u32),
    size: (u32, u32),
    frames: u32,
) -> Vec<TextureAnimation> {
    let first_row = model.texture.height;
    let animation = |y, height, first_frame, horizontal| TextureAnimation {
        at: (at.0, first_row + y),
        size: (size.0, height),
        first_frame,
        frames,
        frame_time: FRAME_TIME,
        horizontal,
    };
    if kind == FACE {
        let horizontal = width + size.0 * frames <= WIDE_TEXTURE_SIDE
            && first_row + height.max(size.1) <= WIDE_TEXTURE_SIDE;
        return vec![animation(at.1, size.1, (width, first_row), horizontal)];
    }
    let end = at.1 + size.1;
    (at.1..end)
        .step_by(BAND_HEIGHT as usize)
        .enumerate()
        .map(|(band, y)| {
            let first_frame = (band as u32 * size.0, first_row + height);
            animation(y, BAND_HEIGHT.min(end - y), first_frame, false)
        })
        .collect()
}

/// The texture with the first frame and the frames of the animations below it.
fn atlas(
    model: &Model,
    film: &Image,
    height: u32,
    animations: &[TextureAnimation],
    sequence: &[u32],
) -> Option<Image> {
    let old = &model.texture;
    let mut atlas_size = (old.width.max(film.width), old.height + height);
    for animation in animations {
        let (across, down) = if animation.horizontal {
            (animation.frames, 1)
        } else {
            (1, animation.frames)
        };
        atlas_size.0 = (atlas_size.0).max(animation.first_frame.0 + animation.size.0 * across);
        atlas_size.1 = (atlas_size.1).max(animation.first_frame.1 + animation.size.1 * down);
    }
    require(atlas_size.0 <= MAX_TEXTURE_SIDE && atlas_size.1 <= MAX_TEXTURE_SIDE)?;
    let mut atlas = Image::transparent(atlas_size.0, atlas_size.1);
    atlas.draw((0, 0), old, (0, 0), (old.width, old.height));
    atlas.draw((0, old.height), film, (0, 0), (film.width, height));
    for animation in animations {
        let (mut x, mut y) = animation.first_frame;
        for frame in sequence {
            let start = (animation.at.0, animation.at.1 - old.height + frame * height);
            atlas.draw((x, y), film, start, animation.size);
            if animation.horizontal {
                x += animation.size.0;
            } else {
                y += animation.size.1;
            }
        }
    }
    Some(atlas)
}

/// The surfaces that Bedrock shows the film on.
fn overlay(skin: &Skin, kind: u32, film: &Image, height: u32, first_row: u32) -> Option<Vec<Cube>> {
    let name = geometry::name(
        skin,
        if kind == FACE {
            "animated_face"
        } else {
            "animated_128x128"
        },
    )?;
    let file = geometry::parse(skin)?;
    let geometry = geometry::find(&file, &name)?;
    let description = &geometry["description"];
    require(description["texture_width"].as_f64() == Some(f64::from(film.width)))?;
    require(description["texture_height"].as_f64() == Some(f64::from(film.height)))?;
    let bones = Vec::<Bone>::deserialize(geometry.get("bones")?).ok()?;
    require(bones.len() <= MAX_BONES)?;
    let by_name: FxHashMap<_, _> = (bones.iter()).map(|bone| (&*bone.name, bone)).collect();
    require(by_name.len() == bones.len())?;

    let mut cubes = Vec::new();
    for bone in &bones {
        require(bone.bind_pose_rotation.is_none())?;
        require(bone.rotation.unwrap_or_default() == Vec3::default())?;
        let Some(mesh) = &bone.poly_mesh else {
            continue;
        };
        let mut seen = FxHashSet::default();
        let mut ancestor = bone;
        let part = loop {
            if let Some(part) = Part::of_bone(&ancestor.name) {
                break part;
            }
            require(seen.insert(&ancestor.name))?;
            ancestor = by_name.get(ancestor.parent.as_deref()?)?;
        };
        require(mesh.normalized_uvs && (1..=MAX_POLYGONS).contains(&mesh.polys.len()))?;
        let lengths = [mesh.positions.len(), mesh.normals.len(), mesh.uvs.len()];
        require(lengths.iter().all(|length| *length <= MAX_VERTICES))?;
        for polygon in &mesh.polys {
            cubes.push(surface(mesh, polygon, part, film, height, first_row)?);
        }
    }
    Some(cubes)
}

fn surface(
    mesh: &Mesh,
    polygon: &[[usize; 3]; 4],
    part: Part,
    film: &Image,
    height: u32,
    first_row: u32,
) -> Option<Cube> {
    let mut vertices = Vec::with_capacity(polygon.len());
    for [position, _, uv] in polygon {
        let point = from_bedrock(*mesh.positions.get(*position)?);
        let [u, v] = mesh.uvs.get(*uv)?;
        vertices.push(Vertex {
            point: geometry::checked(Some(point), point)?,
            u: u * film.width as f32,
            v: (1.0 - v) * film.height as f32 + first_row as f32,
        });
    }
    let normal = *mesh.normals.get(polygon[0][1])?;
    require((polygon.iter()).all(|[_, index, _]| mesh.normals.get(*index) == Some(&normal)))?;
    let direction = match (normal.x, normal.y, normal.z) {
        (1.0, 0.0, 0.0) => Direction::East,
        (-1.0, 0.0, 0.0) => Direction::West,
        (0.0, 1.0, 0.0) => Direction::Up,
        (0.0, -1.0, 0.0) => Direction::Down,
        (0.0, 0.0, 1.0) => Direction::South,
        (0.0, 0.0, -1.0) => Direction::North,
        _ => return None,
    };
    let (min, max, corners) = corners(&vertices, direction)?;
    let mut ordered = Vec::with_capacity(corners.len());
    for corner in corners {
        let mut matching = vertices.iter().filter(|vertex| vertex.is_at(corner));
        let vertex = *matching.next()?;
        require(matching.next().is_none())?;
        let rows = first_row as f32..=(first_row + height) as f32;
        require((0.0..=film.width as f32).contains(&vertex.u) && rows.contains(&vertex.v))?;
        ordered.push(vertex);
    }
    let away = Vec3::new(normal.x, -normal.y, normal.z) * FACE_DISTANCE;
    Some(Cube {
        parent: part as u32,
        size: max - min,
        offset: min - part.pivot() + away,
        faces: Some(single_face(direction, matching_face(&ordered)?)),
        ..Cube::default()
    })
}
