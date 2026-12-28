//! Models of skins that bring their own Bedrock geometry.

use puffkin_protocol::bedrock::client::Skin;
use rustc_hash::FxHashMap;
use serde::Deserialize;
use serde_json::Value;

use super::model::{
    CUSTOM_PART, Cube, Direction, Face, Faces, Image, Model, Part, Vec3, from_bedrock,
    is_cape_bone, require,
};

const MAX_BYTES: usize = 1_000_000;
const MAX_GEOMETRIES: usize = 32;
const MAX_BONES: usize = 128;
const MAX_SKIN_SIDE: u32 = 256;
const MAX_COORDINATE: f32 = 128.0;
const MAX_INFLATE: f32 = 8.0;

#[derive(Deserialize)]
struct Bone {
    name: String,
    parent: Option<String>,
    pivot: Option<Vec3>,
    rotation: Option<Vec3>,
    inflate: Option<f32>,
    mirror: Option<bool>,
    #[serde(default)]
    cubes: Vec<BoneCube>,
    poly_mesh: Option<Value>,
    bind_pose_rotation: Option<Value>,
}

#[derive(Deserialize)]
struct BoneCube {
    origin: Vec3,
    size: Vec3,
    pivot: Option<Vec3>,
    rotation: Option<Vec3>,
    inflate: Option<f32>,
    mirror: Option<bool>,
    uv: Uv,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Uv {
    /// All sides next to each other, from this point on.
    Box([f64; 2]),
    Faces(Box<FaceUvs>),
}

#[derive(Deserialize)]
struct FaceUvs {
    up: Option<FaceUv>,
    down: Option<FaceUv>,
    north: Option<FaceUv>,
    south: Option<FaceUv>,
    east: Option<FaceUv>,
    west: Option<FaceUv>,
}

#[derive(Deserialize)]
struct FaceUv {
    uv: [f64; 2],
    uv_size: [f64; 2],
    #[serde(default)]
    uv_rotation: f64,
}

/// The name of the geometry that a skin uses for `kind`.
pub fn name(skin: &Skin, kind: &str) -> Option<String> {
    let patch: Value = serde_json::from_slice(&skin.resource_patch).ok()?;
    Some(patch["geometry"][kind].as_str()?.to_owned())
}

pub fn parse(skin: &Skin) -> Option<Value> {
    require(skin.geometry_data.len() <= MAX_BYTES)?;
    serde_json::from_slice(&skin.geometry_data).ok()
}

/// Finds a geometry in the format since 1.12.
pub fn find<'a>(file: &'a Value, name: &str) -> Option<&'a Value> {
    let entries = file.get("minecraft:geometry")?.as_array()?;
    require(entries.len() <= MAX_GEOMETRIES)?;
    let mut named = entries
        .iter()
        .filter(|entry| entry["description"]["identifier"] == name);
    let found = named.next()?;
    require(named.next().is_none())?;
    Some(found)
}

/// A coordinate, or the default if there is none.
pub fn checked(vector: Option<Vec3>, default: Vec3) -> Option<Vec3> {
    let Some(vector) = vector else {
        return Some(default);
    };
    let near = |value: f32| value.abs() <= MAX_COORDINATE;
    require(near(vector.x) && near(vector.y) && near(vector.z))?;
    Some(vector)
}

pub fn model(skin: &Skin) -> Option<Model> {
    require(skin.image_width <= MAX_SKIN_SIDE && skin.image_height <= MAX_SKIN_SIDE)?;
    let file = parse(skin)?;
    let name = name(skin, "default")?;
    let geometry = if file.get("minecraft:geometry").is_some() {
        find(&file, &name)?
    } else {
        file.get(&name)?
    };
    let description = geometry.get("description").unwrap_or(geometry);
    let fits = |names: [&str; 2], side: u32| {
        (names.iter())
            .find_map(|name| description.get(name))
            .is_none_or(|value| value.as_f64() == Some(f64::from(side)))
    };
    require(fits(["texture_width", "texturewidth"], skin.image_width))?;
    require(fits(["texture_height", "textureheight"], skin.image_height))?;

    let bones = Vec::<Bone>::deserialize(geometry.get("bones")?).ok()?;
    require(bones.len() <= MAX_BONES)?;
    let by_name: FxHashMap<_, _> = (bones.iter()).map(|bone| (&*bone.name, bone)).collect();
    require(by_name.len() == bones.len())?;
    let image = Image::new(skin.image_width, skin.image_height, skin.skin_data.clone())?;
    let mut builder = Builder {
        bones: by_name,
        ids: FxHashMap::default(),
        model: Model::new(image),
    };
    for bone in &bones {
        builder.check(bone)?;
    }
    for bone in &bones {
        if !builder.is_cape(bone) {
            builder.add(bone)?;
        }
    }
    let model = builder.model;
    require(model.cubes.iter().any(|cube| cube.faces.is_some()))?;
    Some(model)
}

struct Builder<'a> {
    bones: FxHashMap<&'a str, &'a Bone>,
    ids: FxHashMap<&'a str, u32>,
    model: Model,
}

impl<'a> Builder<'a> {
    fn parent(&self, bone: &Bone) -> Option<&'a Bone> {
        self.bones.get(bone.parent.as_deref()?).copied()
    }

    /// Rejects what CPM has no counterpart for, and bones that are attached in a circle.
    fn check(&self, bone: &Bone) -> Option<()> {
        require(bone.poly_mesh.is_none() && bone.bind_pose_rotation.is_none())?;
        let mut parents = 0;
        let mut bone = bone;
        while bone.parent.is_some() {
            bone = self.parent(bone)?;
            parents += 1;
            require(parents < self.bones.len())?;
        }
        Some(())
    }

    fn is_cape(&self, bone: &Bone) -> bool {
        is_cape_bone(&bone.name)
            || self.parent(bone).is_some_and(|parent| {
                is_cape_bone(&parent.name)
                    || Part::of_bone(&bone.name).is_none() && self.is_cape(parent)
            })
    }

    /// Adds a bone after its parents and returns its ID.
    fn add(&mut self, bone: &'a Bone) -> Option<u32> {
        if let Some(id) = self.ids.get(&*bone.name) {
            return Some(*id);
        }
        let zero = Vec3::default();
        let (parent, parent_pivot) = if let Some(part) = Part::of_bone(&bone.name) {
            (part as u32, part.pivot())
        } else if let Some(parent) = self.parent(bone) {
            let pivot = from_bedrock(checked(parent.pivot, zero)?);
            (self.add(parent)?, pivot)
        } else {
            require(bone.cubes.is_empty())?;
            (CUSTOM_PART, zero)
        };
        let pivot = checked(bone.pivot, zero)?;
        let id = self.model.add(Cube {
            parent,
            position: from_bedrock(pivot) - parent_pivot,
            rotation: rotation(bone.rotation)?,
            ..Cube::default()
        })?;
        self.ids.insert(&bone.name, id);
        for cube in &bone.cubes {
            self.model.add(converted(cube, bone, id, pivot)?)?;
        }
        Some(id)
    }
}

fn rotation(rotation: Option<Vec3>) -> Option<Vec3> {
    let rotation = checked(rotation, Vec3::default())?;
    Some(Vec3::new(-rotation.x, rotation.y, -rotation.z))
}

fn converted(cube: &BoneCube, bone: &Bone, parent: u32, bone_pivot: Vec3) -> Option<Cube> {
    let zero = Vec3::default();
    let size = checked(Some(cube.size), zero)?;
    require(size.x >= 0.0 && size.y >= 0.0 && size.z >= 0.0)?;
    let origin = checked(Some(cube.origin), zero)?;
    let default_pivot = if cube.rotation.is_some() {
        origin + size * 0.5
    } else {
        bone_pivot
    };
    let pivot = from_bedrock(checked(cube.pivot, default_pivot)?);
    let min = from_bedrock(Vec3::new(origin.x, origin.y + size.y, origin.z));
    let inflate = cube.inflate.or(bone.inflate).unwrap_or(0.0);
    require(inflate.abs() <= MAX_INFLATE)?;
    let mut faces = faces(&cube.uv, size)?;
    if cube.mirror.or(bone.mirror).unwrap_or(false) {
        faces.swap(Direction::East as usize, Direction::West as usize);
        for face in faces.iter_mut().flatten() {
            std::mem::swap(&mut face.start.0, &mut face.end.0);
        }
    }
    Some(Cube {
        parent,
        position: pivot - from_bedrock(bone_pivot),
        rotation: rotation(cube.rotation)?,
        size,
        offset: min - pivot,
        inflate,
        faces: Some(faces),
    })
}

fn faces(uv: &Uv, size: Vec3) -> Option<Faces> {
    match uv {
        Uv::Box([u, v]) => {
            let (u, v) = (*u as i32, *v as i32);
            let [w, h, d] = [size.x, size.y, size.z].map(|side| side as i32);
            require(Vec3::new(w as f32, h as f32, d as f32) == size)?;
            let mut faces = Faces::default();
            for (direction, start, end) in [
                (Direction::Up, (d, 0), (d + w, d)),
                (Direction::Down, (d + w, d), (d + w + w, 0)),
                (Direction::West, (0, d), (d, d + h)),
                (Direction::North, (d, d), (d + w, d + h)),
                (Direction::East, (d + w, d), (d + w + d, d + h)),
                (Direction::South, (d + w + d, d), (d + w + d + w, d + h)),
            ] {
                let at = |(x, y): (i32, i32)| Some((u.checked_add(x)?, v.checked_add(y)?));
                faces[direction as usize] = Some(Face::new(at(start)?, at(end)?));
            }
            Some(faces)
        }
        Uv::Faces(uvs) => {
            let uvs = [
                &uvs.up, &uvs.down, &uvs.north, &uvs.south, &uvs.east, &uvs.west,
            ];
            let mut faces = Faces::default();
            for (face, uv) in faces.iter_mut().zip(uvs) {
                let Some(uv) = uv else {
                    continue;
                };
                let quarter_turns = uv.uv_rotation / 90.0;
                require([0.0, 1.0, 2.0, 3.0].contains(&quarter_turns))?;
                let [u, v] = uv.uv.map(|start| start as i32);
                let [width, height] = uv.uv_size.map(|size| size as i32);
                *face = Some(Face {
                    start: (u, v),
                    end: (u.checked_add(width)?, v.checked_add(height)?),
                    quarter_turns: quarter_turns as u8,
                });
            }
            Some(faces)
        }
    }
}
