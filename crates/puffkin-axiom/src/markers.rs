//! Marker entities, which players only see through Axiom.

use std::sync::{Arc, PoisonError};

use puffkin_core::{
    entity::{EntityBase, marker::MarkerEntity},
    server::Server,
    world::World,
};
use puffkin_data::entity::EntityType;
use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
use puffkin_protocol::{
    VarInt,
    ser::{NetworkReadExt, NetworkWriteExt, ReadingError, WritingError},
};
use puffkin_util::math::vector3::Vector3;
use rustc_hash::FxHashMap;
use uuid::Uuid;

use crate::{Axiom, context::Context, permission::Permission, protocol::Protocol};

/// Vanilla's limit for strings in packets.
const MAX_NAME_LENGTH: usize = 32_767;
/// So many markers fit into one packet.
const MARKERS_PER_PACKET: usize = 1024;

const HAS_REGION: u8 = 1;
const HAS_LINE_COLOR: u8 = 1 << 1;
const HAS_LINE_THICKNESS: u8 = 1 << 2;
const HAS_FACE_COLOR: u8 = 1 << 3;

pub type Markers = FxHashMap<Uuid, MarkerData>;

/// `MarkerData`, which comes from the marker's `data`.
#[derive(Clone, Debug, PartialEq)]
pub struct MarkerData {
    position: Vector3<f64>,
    name: Option<String>,
    region: Option<Region>,
}

/// A box that is drawn around the marker.
#[derive(Clone, Debug, PartialEq)]
struct Region {
    min: Vector3<f64>,
    max: Vector3<f64>,
    line_argb: i32,
    line_thickness: f32,
    face_argb: i32,
}

impl MarkerData {
    fn new(position: Vector3<f64>, data: &NbtCompound) -> Self {
        let name = data.get_string("name").unwrap_or_default().trim();
        let corner = |key| read_corner(data.get_list(key)?, position);
        let number = |key| data.get_numeric_int(key).unwrap_or(0);
        Self {
            position,
            name: (!name.is_empty() && name.len() <= MAX_NAME_LENGTH).then(|| name.to_string()),
            region: corner("min").zip(corner("max")).map(|(min, max)| Region {
                min,
                max,
                line_argb: number("line_argb"),
                line_thickness: number("line_thickness") as f32,
                face_argb: number("face_argb"),
            }),
        }
    }

    fn write(&self, data: &mut Vec<u8>) -> Result<(), WritingError> {
        write_vector(data, self.position)?;
        data.write_bool(self.name.is_some())?;
        if let Some(name) = &self.name {
            data.write_string(name)?;
        }
        let Some(region) = &self.region else {
            return data.write_u8(0);
        };
        let mut flags = HAS_REGION;
        if region.line_argb != 0 {
            flags |= HAS_LINE_COLOR;
        }
        if region.line_thickness != 0.0 {
            flags |= HAS_LINE_THICKNESS;
        }
        if region.face_argb != 0 {
            flags |= HAS_FACE_COLOR;
        }
        data.write_u8(flags)?;
        write_vector(data, region.min)?;
        write_vector(data, region.max)?;
        if region.line_argb != 0 {
            data.write_i32_be(region.line_argb)?;
        }
        if region.line_thickness != 0.0 {
            data.write_f32_be(region.line_thickness)?;
        }
        if region.face_argb != 0 {
            data.write_i32_be(region.face_argb)?;
        }
        Ok(())
    }
}

fn write_vector(data: &mut Vec<u8>, vector: Vector3<f64>) -> Result<(), WritingError> {
    data.write_f64_be(vector.x)?;
    data.write_f64_be(vector.y)?;
    data.write_f64_be(vector.z)
}

/// Three numbers, or three strings like in commands, where `~` is relative to the marker.
fn read_corner(corner: &[NbtTag], marker: Vector3<f64>) -> Option<Vector3<f64>> {
    let [x, y, z] = corner else {
        return None;
    };
    let coordinate = |tag: &NbtTag, marker: f64| match tag {
        NbtTag::Double(value) => Some(*value),
        NbtTag::String(text) => {
            let text = text.trim();
            let value = match text.strip_prefix('~') {
                Some(offset) => marker + offset.trim().parse::<f64>().ok()?,
                None => text.parse().ok()?,
            };
            value.is_finite().then_some(value)
        }
        _ => None,
    };
    Some(Vector3::new(
        coordinate(x, marker.x)?,
        coordinate(y, marker.y)?,
        coordinate(z, marker.z)?,
    ))
}

fn data_of(entity: &dyn EntityBase) -> Option<NbtCompound> {
    let marker = entity.cast_any().downcast_ref::<MarkerEntity>()?;
    let data = marker.data.lock().unwrap_or_else(PoisonError::into_inner);
    Some(data.clone())
}

/// Tells players about markers that changed since the last tick.
pub fn tick(axiom: &Axiom, server: &Arc<Server>, world: &World) {
    if !axiom.config.show_markers {
        return;
    }
    let mut markers = Markers::default();
    // Players get all markers of a world when they enter it.
    let has_users = axiom.has_users(world);
    if has_users {
        for entity in world.entities.load().iter() {
            let base = entity.get_entity();
            if base.entity_type == &EntityType::MARKER
                && let Some(data) = data_of(entity.as_ref())
            {
                markers.insert(base.entity_uuid, MarkerData::new(base.pos.load(), &data));
            }
        }
    }
    let (changed, removed) = axiom.with_world(world, |state| {
        let changed: Vec<_> = markers
            .iter()
            .filter(|(id, marker)| state.markers.get(id) != Some(marker))
            .map(|(id, marker)| (*id, marker.clone()))
            .collect();
        let removed: Vec<_> = state
            .markers
            .keys()
            .filter(|id| !markers.contains_key(id))
            .copied()
            .collect();
        state.markers = markers;
        (changed, removed)
    });
    if has_users && !(changed.is_empty() && removed.is_empty()) {
        axiom.for_each_user(server, world, |context| send(context, &changed, &removed));
    }
}

pub fn send_all(context: Context, world: &World) {
    let markers: Vec<_> = context.axiom.with_world(world, |state| {
        let markers = state.markers.iter();
        markers.map(|(id, marker)| (*id, marker.clone())).collect()
    });
    if !markers.is_empty() {
        send(context, &markers, &[]);
    }
}

fn send(context: Context, mut changed: &[(Uuid, MarkerData)], mut removed: &[Uuid]) {
    loop {
        let (markers, later) = changed.split_at(changed.len().min(MARKERS_PER_PACKET));
        context.send("axiom:marker_data", |data| {
            data.write_var_int(&VarInt(markers.len() as i32))?;
            for (id, marker) in markers {
                data.write_uuid(id)?;
                marker.write(data)?;
            }
            data.write_var_int(&VarInt(removed.len() as i32))?;
            removed.iter().try_for_each(|id| data.write_uuid(id))
        });
        if later.is_empty() {
            return;
        }
        changed = later;
        removed = &[];
    }
}

/// `MarkerNbtRequestPacketListener`.
pub fn request_nbt(context: Context, reader: &mut &[u8]) -> Result<(), ReadingError> {
    let Some(blocks) = context.blocks() else {
        return Ok(());
    };
    let uuid = reader.get_uuid()?;
    if blocks.protocol() >= Protocol::V9 {
        reader.get_var_int()?; // What the client needs it for
    }
    let world = context.player.world();
    if !context.may(Permission::EntityRequestData) || !context.may_modify(&world, world.world_key())
    {
        return Ok(());
    }
    let nbt = world
        .get_entity_by_uuid(uuid)
        .and_then(|entity| data_of(entity.as_ref()));
    if let Some(nbt) = nbt {
        context.send("axiom:marker_nbt_response", |data| {
            data.write_uuid(&uuid)?;
            data.write_compound_nbt_with_version(Some(&nbt), &blocks.version())
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const POSITION: Vector3<f64> = Vector3::new(10.0, 64.0, -5.0);

    fn corner(coordinates: [&str; 3]) -> Vec<NbtTag> {
        coordinates.map(NbtTag::from).to_vec()
    }

    #[test]
    fn corners_are_absolute_or_relative_to_the_marker() {
        let absolute = [1.0, 2.0, 3.5].map(NbtTag::Double);
        assert_eq!(
            read_corner(&absolute, POSITION),
            Some(Vector3::new(1.0, 2.0, 3.5))
        );
        assert_eq!(
            read_corner(&corner(["~ -1.5", "70", "~2"]), POSITION),
            Some(Vector3::new(8.5, 70.0, -3.0))
        );
        for broken in [["a", "1", "1"], ["NaN", "1", "1"], ["1", "inf", "1"]] {
            assert_eq!(read_corner(&corner(broken), POSITION), None);
        }
        assert_eq!(read_corner(&corner(["1", "2", "3"])[..2], POSITION), None);
    }

    #[test]
    fn regions_only_have_the_values_that_are_set() {
        let mut nbt = NbtCompound::new();
        nbt.put_string("name", "  Spawn ".to_string());
        nbt.put_list("min", corner(["~", "~0", "~0"]));
        let marker = MarkerData::new(POSITION, &nbt);
        assert_eq!(marker.name.as_deref(), Some("Spawn"));
        assert_eq!(marker.region, None);

        nbt.put_list("min", corner(["0", "0", "0"]));
        nbt.put_list("max", corner(["1", "1", "1"]));
        nbt.put_int("line_thickness", 2);
        nbt.put_int("face_argb", 0x7F00_00FF);
        let mut data = Vec::new();
        MarkerData::new(POSITION, &nbt).write(&mut data).unwrap();
        // Position, name, flags, corners, thickness and color.
        assert_eq!(data.len(), 24 + 1 + 1 + 5 + 1 + 48 + 4 + 4);
        assert_eq!(data[31], HAS_REGION | HAS_LINE_THICKNESS | HAS_FACE_COLOR);
        assert_eq!(data[80..], [0x40, 0, 0, 0, 0x7F, 0, 0, 0xFF]);
    }
}
