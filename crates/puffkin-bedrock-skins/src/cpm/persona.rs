//! Models of personas. Skins of the character creator name parts that only Bedrock's servers have,
//! which hand out the finished model as a binary glTF file.

use puffkin_core::entity::player::bedrock_skin::decode_png;
use rustc_hash::FxHashMap;
use serde::Deserialize;
use serde_json::Value;

use super::{
    model::{
        Cube, Direction, Image, Model, Part, Vec3, from_bedrock, is_cape_bone, letters, require,
        single_face,
    },
    surface::{Vertex, corners, is_covered, matching_face},
};

pub const MAX_BYTES: usize = 4_000_000;
const MAX_ACCESSORS: usize = 256;
const MAX_NODES: usize = 256;
const MAX_MESHES: usize = 128;
const MAX_IMAGES: usize = 16;
const MAX_TRIANGLES: usize = 4096;
const MAX_ELEMENTS: usize = MAX_TRIANGLES * 3;
const MAX_IMAGE_SIDE: u32 = 256;
const MAX_COORDINATE: f32 = 128.0;

const MAGIC: &[u8] = b"glTF";
const VERSION: u32 = 2;
const JSON_CHUNK: &[u8] = b"JSON";
const BINARY_CHUNK: &[u8] = b"BIN\0";

const UNSIGNED_BYTE: u32 = 5121;
const UNSIGNED_SHORT: u32 = 5123;
const UNSIGNED_INT: u32 = 5125;
const FLOAT: u32 = 5126;
const TRIANGLES: u32 = 4;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Gltf {
    asset: Asset,
    buffers: Vec<Buffer>,
    buffer_views: Vec<BufferView>,
    accessors: Vec<Accessor>,
    images: Vec<ImageSource>,
    textures: Vec<Texture>,
    materials: Vec<Material>,
    nodes: Vec<Node>,
    meshes: Vec<Mesh>,
}

#[derive(Deserialize)]
struct Asset {
    version: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Buffer {
    uri: Option<Value>,
    byte_length: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BufferView {
    buffer: usize,
    #[serde(default)]
    byte_offset: usize,
    byte_length: usize,
    byte_stride: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Accessor {
    buffer_view: usize,
    #[serde(default)]
    byte_offset: usize,
    component_type: u32,
    count: usize,
    #[serde(rename = "type")]
    kind: String,
    sparse: Option<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImageSource {
    mime_type: String,
    buffer_view: usize,
}

#[derive(Deserialize)]
struct Texture {
    source: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Material {
    pbr_metallic_roughness: Pbr,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pbr {
    base_color_texture: TextureReference,
    #[serde(default = "white")]
    base_color_factor: [f32; 4],
}

const fn white() -> [f32; 4] {
    [1.0; 4]
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TextureReference {
    index: usize,
    #[serde(default)]
    tex_coord: u32,
    extensions: Option<Value>,
}

#[derive(Deserialize)]
struct Node {
    #[serde(default)]
    name: String,
    #[serde(default)]
    children: Vec<usize>,
    mesh: Option<usize>,
    skin: Option<Value>,
    matrix: Option<[f32; 16]>,
    scale: Option<Vec3>,
    rotation: Option<[f32; 4]>,
    translation: Option<Vec3>,
}

#[derive(Deserialize)]
struct Mesh {
    primitives: Vec<Primitive>,
}

#[derive(Deserialize)]
struct Primitive {
    attributes: Attributes,
    indices: Option<usize>,
    material: usize,
    mode: Option<u32>,
    targets: Option<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "UPPERCASE")]
struct Attributes {
    position: usize,
    texcoord_0: usize,
}

pub fn model(bytes: &[u8]) -> Option<Model> {
    require(bytes.len() <= MAX_BYTES)?;
    let (gltf, binary) = parse(bytes)?;
    let (atlas, materials) = gltf.textures(binary)?;
    let mut model = Model::new(atlas);

    require((1..=MAX_NODES).contains(&gltf.nodes.len()) && gltf.meshes.len() <= MAX_MESHES)?;
    let mut parents = FxHashMap::default();
    for (parent, node) in gltf.nodes.iter().enumerate() {
        for child in &node.children {
            require(*child < gltf.nodes.len() && parents.insert(*child, parent).is_none())?;
        }
    }
    let mut triangles = 0;
    for (index, node) in gltf.nodes.iter().enumerate() {
        let mut chain = vec![node];
        let mut current = index;
        while let Some(parent) = parents.get(&current) {
            require(chain.len() < gltf.nodes.len())?;
            chain.push(&gltf.nodes[*parent]);
            current = *parent;
        }
        let Some(mesh) = node.mesh else {
            continue;
        };
        if chain.iter().any(|node| is_cape_bone(&node.name)) {
            continue;
        }
        require(node.skin.is_none())?;
        let part = chain.iter().find_map(|node| part(&node.name))?;
        for primitive in &gltf.meshes.get(mesh)?.primitives {
            let vertices = gltf.vertices(primitive, binary, &chain, &materials)?;
            triangles += vertices.len() / 3;
            require(triangles <= MAX_TRIANGLES)?;
            let (surfaces, []) = vertices.as_chunks::<6>() else {
                return None;
            };
            for surface in surfaces {
                add_surface(&mut model, part, surface, &node.name)?;
            }
        }
    }
    require(!model.cubes.is_empty())?;
    Some(model)
}

/// Splits the file into its description and its data.
fn parse(bytes: &[u8]) -> Option<(Gltf, &[u8])> {
    fn word(bytes: &mut &[u8]) -> Option<u32> {
        bytes
            .split_off(..4)?
            .try_into()
            .map(u32::from_le_bytes)
            .ok()
    }
    let mut rest = bytes;
    require(rest.split_off(..4)? == MAGIC && word(&mut rest)? == VERSION)?;
    require(word(&mut rest)? as usize == bytes.len())?;
    let json_length = word(&mut rest)? as usize;
    require(rest.split_off(..4)? == JSON_CHUNK)?;
    let json = rest.split_off(..json_length)?;
    let binary_length = word(&mut rest)? as usize;
    require(rest.split_off(..4)? == BINARY_CHUNK && rest.len() == binary_length)?;

    let gltf: Gltf = serde_json::from_slice(json).ok()?;
    let [buffer] = gltf.buffers.as_slice() else {
        return None;
    };
    require(buffer.uri.is_none() && buffer.byte_length <= rest.len())?;
    require(gltf.asset.version == "2.0")?;
    require(gltf.buffer_views.len() <= MAX_ACCESSORS && gltf.accessors.len() <= MAX_ACCESSORS)?;
    Some((gltf, rest))
}

/// The values that an [`Accessor`] points to, `N` for each element.
struct Values<'a, const N: usize> {
    data: &'a [u8],
    stride: usize,
    component: u32,
    count: usize,
}

impl<const N: usize> Values<'_, N> {
    fn get(&self, index: usize) -> Option<[f32; N]> {
        require(index < self.count)?;
        let mut element = self.data.get(index * self.stride..)?;
        let mut values = [0.0; N];
        for value in &mut values {
            *value = f32::from_le_bytes(element.split_off(..4)?.try_into().ok()?);
            require(value.is_finite())?;
        }
        Some(values)
    }

    fn index(&self, index: usize) -> Option<usize> {
        require(index < self.count)?;
        let element = self.data.get(index * self.stride..)?;
        Some(match self.component {
            UNSIGNED_BYTE => (*element.first()?).into(),
            UNSIGNED_SHORT => u16::from_le_bytes(*element.first_chunk()?).into(),
            _ => u32::from_le_bytes(*element.first_chunk()?) as usize,
        })
    }
}

/// A material's texture and where it is in the texture of the model.
struct Placed {
    image: Image,
    at: (u32, u32),
}

impl Gltf {
    fn view<'a>(&self, index: usize, binary: &'a [u8]) -> Option<&'a [u8]> {
        let view = self.buffer_views.get(index)?;
        require(view.buffer == 0)?;
        binary.get(view.byte_offset..)?.get(..view.byte_length)
    }

    fn values<'a, const N: usize>(
        &self,
        index: usize,
        kind: &str,
        components: &[u32],
        binary: &'a [u8],
    ) -> Option<Values<'a, N>> {
        let accessor = self.accessors.get(index)?;
        let component = accessor.component_type;
        require(accessor.kind == kind && components.contains(&component))?;
        require(accessor.sparse.is_none() && (1..=MAX_ELEMENTS).contains(&accessor.count))?;
        let size = N * match component {
            UNSIGNED_BYTE => 1,
            UNSIGNED_SHORT => 2,
            _ => 4,
        };
        let stride = (self.buffer_views.get(accessor.buffer_view)?.byte_stride).unwrap_or(size);
        require(stride >= size)?;
        let view = self.view(accessor.buffer_view, binary)?;
        let data = view.get(accessor.byte_offset..)?;
        require(stride.checked_mul(accessor.count - 1)?.checked_add(size)? <= data.len())?;
        Some(Values {
            data,
            stride,
            component,
            count: accessor.count,
        })
    }

    /// The textures of all materials in one image.
    fn textures(&self, binary: &[u8]) -> Option<(Image, Vec<Placed>)> {
        require((1..=MAX_IMAGES).contains(&self.images.len()))?;
        require((1..=MAX_IMAGES).contains(&self.materials.len()))?;
        let mut images = Vec::with_capacity(self.images.len());
        for image in &self.images {
            require(image.mime_type == "image/png")?;
            let png = self.view(image.buffer_view, binary)?;
            let (width, height, rgba) = decode_png(png, MAX_IMAGE_SIDE)?;
            images.push(Image::new(width, height, rgba)?);
        }
        let mut placed = Vec::with_capacity(self.materials.len());
        for material in &self.materials {
            let pbr = &material.pbr_metallic_roughness;
            let texture = &pbr.base_color_texture;
            require(texture.tex_coord == 0 && texture.extensions.is_none())?;
            let mut image = images
                .get(self.textures.get(texture.index)?.source)?
                .clone();
            let factors = pbr.base_color_factor;
            require(factors.iter().all(|factor| (0.0..=1.0).contains(factor)))?;
            for pixel in image.rgba.as_chunks_mut::<4>().0 {
                for (color, factor) in pixel.iter_mut().zip(factors) {
                    *color = (f32::from(*color) * factor).round() as u8;
                }
            }
            placed.push(Placed { image, at: (0, 0) });
        }

        // Tall images come first, so that small ones don't waste rows that animations need.
        let mut order: Vec<&mut Placed> = placed.iter_mut().collect();
        order.sort_by_key(|placed| std::cmp::Reverse(placed.image.height));
        let (mut x, mut y, mut row_height, mut atlas_width) = (0, 0, 0, 0);
        for Placed { image, at } in order {
            if x + image.width > MAX_IMAGE_SIDE {
                y += row_height;
                x = 0;
                row_height = 0;
            }
            *at = (x, y);
            x += image.width;
            atlas_width = atlas_width.max(x);
            row_height = row_height.max(image.height);
        }
        require(y + row_height <= MAX_IMAGE_SIDE)?;
        let mut atlas = Image::transparent(atlas_width, y + row_height);
        for Placed { image, at } in &placed {
            atlas.draw(*at, image, (0, 0), (image.width, image.height));
        }
        Some((atlas, placed))
    }

    fn vertices(
        &self,
        primitive: &Primitive,
        binary: &[u8],
        chain: &[&Node],
        materials: &[Placed],
    ) -> Option<Vec<Vertex>> {
        require(primitive.mode.unwrap_or(TRIANGLES) == TRIANGLES && primitive.targets.is_none())?;
        let Attributes {
            position,
            texcoord_0,
        } = primitive.attributes;
        let positions = self.values::<3>(position, "VEC3", &[FLOAT], binary)?;
        let uvs = self.values::<2>(texcoord_0, "VEC2", &[FLOAT], binary)?;
        require(positions.count == uvs.count)?;
        let indices = match primitive.indices {
            Some(indices) => {
                let types = [UNSIGNED_BYTE, UNSIGNED_SHORT, UNSIGNED_INT];
                Some(self.values::<1>(indices, "SCALAR", &types, binary)?)
            }
            None => None,
        };
        let material = materials.get(primitive.material)?;
        let count = indices
            .as_ref()
            .map_or(positions.count, |indices| indices.count);
        (0..count)
            .map(|index| {
                let index = match &indices {
                    Some(indices) => indices.index(index)?,
                    None => index,
                };
                let [x, y, z] = positions.get(index)?;
                let [u, v] = uvs.get(index)?;
                require((0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v))?;
                Some(Vertex {
                    point: transform(Vec3::new(x, y, z), chain)?,
                    u: u * material.image.width as f32 + material.at.0 as f32,
                    v: v * material.image.height as f32 + material.at.1 as f32,
                })
            })
            .collect()
    }
}

/// The part of the player that a node belongs to. Clothes move with what they are worn on.
fn part(name: &str) -> Option<Part> {
    Part::of_bone(match letters(name).as_str() {
        "hat" | "helmet" | "headwear" => "head",
        "jacket" | "bodywear" => "body",
        "leftsleeve" => "leftarm",
        "rightsleeve" => "rightarm",
        "leftpants" => "leftleg",
        "rightpants" => "rightleg",
        _ => name,
    })
}

/// Moves a point from a node to the model, through all nodes above it.
fn transform(mut point: Vec3, chain: &[&Node]) -> Option<Vec3> {
    for node in chain {
        if let Some(m) = node.matrix {
            require([m[3], m[7], m[11], m[15]] == [0.0, 0.0, 0.0, 1.0])?;
            let Vec3 { x, y, z } = point;
            point = Vec3::new(
                m[0] * x + m[4] * y + m[8] * z + m[12],
                m[1] * x + m[5] * y + m[9] * z + m[13],
                m[2] * x + m[6] * y + m[10] * z + m[14],
            );
            continue;
        }
        if let Some(scale) = node.scale {
            point = point.multiply(scale.x, scale.y, scale.z);
        }
        if let Some([x, y, z, w]) = node.rotation {
            let length: f32 = [x, y, z, w].iter().map(|value| value * value).sum();
            require((length - 1.0).abs() < 0.001)?;
            let axis = Vec3::new(x, y, z);
            let turn = axis.cross(&point) * 2.0;
            point = point + turn * w + axis.cross(&turn);
        }
        if let Some(translation) = node.translation {
            point += translation;
        }
    }
    // Also false for NaN
    let near = |value: f32| value.abs() <= MAX_COORDINATE;
    require(near(point.x) && near(point.y) && near(point.z))?;
    Some(from_bedrock(Vec3::new(point.x, point.y, -point.z)))
}

/// Adds two triangles that together are a rectangle.
fn add_surface(model: &mut Model, part: Part, surface: &[Vertex; 6], node: &str) -> Option<()> {
    let normal = normal(surface);
    if normal.length() < 0.0001 {
        return Some(());
    }
    let components = [normal.x, normal.y, normal.z];
    let axis = (1..3).fold(0, |longest, axis| {
        if components[axis].abs() > components[longest].abs() {
            axis
        } else {
            longest
        }
    });
    if (0..3).any(|other| other != axis && components[other].abs() >= 0.001) {
        let mut surface = *surface;
        // Tilted parts of socks have a mirrored texture.
        if ["leftsock", "rightsock"].contains(&node.to_ascii_lowercase().as_str()) {
            let us = || surface.iter().map(|vertex| vertex.u);
            let sum = us().fold(f32::INFINITY, f32::min) + us().fold(f32::NEG_INFINITY, f32::max);
            for vertex in &mut surface {
                vertex.u = sum - vertex.u;
            }
        }
        return add_tilted(model, part, &surface);
    }
    let direction = match (axis, components[axis] > 0.0) {
        (0, true) => Direction::East,
        (0, false) => Direction::West,
        (1, true) => Direction::Down,
        (1, false) => Direction::Up,
        (_, true) => Direction::South,
        (_, false) => Direction::North,
    };
    let (min, max, corners) = corners(surface, direction)?;
    let ordered = corners
        .iter()
        .map(|corner| surface.iter().find(|vertex| vertex.is_at(*corner)).copied())
        .collect::<Option<Vec<_>>>()?;
    is_covered(surface, &ordered)?;
    model.add(Cube {
        parent: part as u32,
        size: max - min,
        offset: min - part.pivot(),
        faces: Some(single_face(direction, matching_face(&ordered)?)),
        ..Cube::default()
    })?;
    Some(())
}

fn normal(surface: &[Vertex; 6]) -> Vec3 {
    let start = surface[0].point;
    (surface[1].point - start).cross(&(surface[2].point - start))
}

/// Adds a rectangle that doesn't face one of the six directions, as a rotated cube.
fn add_tilted(model: &mut Model, part: Part, surface: &[Vertex; 6]) -> Option<()> {
    let mut unique: Vec<Vertex> = Vec::with_capacity(4);
    for vertex in surface {
        if unique.iter().all(|other| other.point != vertex.point) {
            unique.push(*vertex);
        }
    }
    let [first, others @ ..] = <[Vertex; 4]>::try_from(unique.as_slice()).ok()?;
    // The opposite corner is the one that has no right angle to another one.
    let has_right_angle = |vertex: &Vertex| {
        let side = vertex.point - first.point;
        (others.iter()).any(|other| {
            other.point != vertex.point && side.dot(&(other.point - first.point)).abs() < 0.001
        })
    };
    let (adjacent, opposite): (Vec<_>, Vec<_>) = others.into_iter().partition(has_right_angle);
    let ([a, b], [opposite]) = (adjacent.as_slice(), opposite.as_slice()) else {
        return None;
    };
    let turned = (a.point - first.point).cross(&(b.point - first.point));
    let ordered = if turned.dot(&normal(surface)) > 0.0 {
        [first, *a, *opposite, *b]
    } else {
        [first, *b, *opposite, *a]
    };
    let across = ordered[1].point - first.point;
    let down = ordered[3].point - first.point;
    require(opposite.is_at(first.point + across + down))?;
    is_covered(surface, &unique)?;

    let (width, height) = (across.length(), down.length());
    let x = across * (1.0 / width);
    let y = down * (1.0 / height);
    let z = x.cross(&y);
    let around_y = (-x.z).clamp(-1.0, 1.0).asin();
    let (around_x, around_z) = if around_y.cos().abs() > 0.00001 {
        (y.z.atan2(z.z), x.y.atan2(x.x))
    } else {
        (0.0, (-y.x).atan2(y.y))
    };
    model.add(Cube {
        parent: part as u32,
        position: first.point - part.pivot(),
        rotation: Vec3::from((
            around_x.to_degrees(),
            around_y.to_degrees(),
            around_z.to_degrees(),
        )),
        size: Vec3::new(width, height, 0.0),
        faces: Some(single_face(Direction::South, matching_face(&ordered)?)),
        ..Cube::default()
    })?;
    Some(())
}
