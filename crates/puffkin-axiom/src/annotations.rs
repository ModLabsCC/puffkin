//! Notes, lines and images that players leave in a world for each other.

use std::{collections::BTreeMap, sync::Arc};

use puffkin_core::{server::Server, world::World};
use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
use puffkin_protocol::{
    VarInt,
    ser::{NetworkReadExt, NetworkReadSliceExt, NetworkWriteExt, ReadingError, WritingError},
};
use uuid::Uuid;

use crate::{
    Axiom,
    context::Context,
    permission::Permission,
    player::MAX_NAME_LENGTH,
    wire::{MAX_PAYLOAD_SIZE, read_length, read_list},
};

/// Where the world saves them.
const NAMESPACE: &str = "axiom";
const KEY: &str = "annotations";

/// Bytes of a position with three and a rotation with four floats.
const POSITION_SIZE: usize = 12;
const ROTATION_SIZE: usize = 16;

pub type Annotations = BTreeMap<Uuid, Annotation>;

/// One annotation the way it is sent and saved. The server only has to know what can change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Annotation {
    data: Vec<u8>,
    /// Where the position starts, with the rotation behind it. Only texts and images have them.
    placement: Option<usize>,
}

impl Annotation {
    /// `AnnotationData.read`.
    fn read(reader: &mut &[u8]) -> Result<Self, ReadingError> {
        let start = *reader;
        let position = |reader: &[u8]| start.len() - reader.len();
        let mut placement = None;
        let mut color = None;
        let kind = reader.get_u8()?;
        match kind {
            // Line and freehand outline
            0 | 3 => {
                skip_var_ints(reader, 3)?;
                if kind == 0 {
                    reader.get_f32_be()?; // Width
                } else {
                    skip_var_ints(reader, 1)?; // Number of offsets
                }
                color = Some(position(reader));
                reader.get_i32_be()?;
                let length = read_length(reader, reader.len())?;
                reader.read_slice_borrowed(length)?;
            }
            // Text and image
            1 | 2 => {
                reader.get_str_bounded(MAX_NAME_LENGTH)?;
                placement = Some(position(reader));
                reader.read_slice_borrowed(POSITION_SIZE + ROTATION_SIZE)?;
                reader.get_u8()?; // Direction
                reader.get_f32_be()?; // Yaw
                reader.get_f32_be()?; // Size
                if kind == 1 {
                    reader.get_u8()?; // Billboard mode
                    reader.get_i32_be()?; // Color
                    reader.get_bool()?; // Shadow
                } else {
                    reader.get_f32_be()?; // Opacity
                    reader.get_u8()?; // Billboard mode
                }
            }
            // Outline of lines
            4 => {
                let length = read_length(reader, reader.len() / size_of::<i64>())?;
                reader.read_slice_borrowed(length * size_of::<i64>())?;
                color = Some(position(reader));
                reader.get_i32_be()?;
            }
            // Outline of a box
            5 => {
                skip_var_ints(reader, 6)?;
                color = Some(position(reader));
                reader.get_i32_be()?;
            }
            _ => {
                return Err(ReadingError::Message(format!("unknown annotation {kind}")));
            }
        }
        let mut data = start[..position(reader)].to_vec();
        if let Some(alpha) = color.and_then(|color| data.get_mut(color)) {
            *alpha = 0xFF; // Lines are never transparent
        }
        Ok(Self { data, placement })
    }

    fn set_placement(&mut self, offset: usize, value: &[u8]) {
        if let Some(placement) = self.placement
            && let Some(bytes) = self
                .data
                .get_mut(placement + offset..placement + offset + value.len())
        {
            bytes.copy_from_slice(value);
        }
    }
}

fn skip_var_ints(reader: &mut &[u8], count: usize) -> Result<(), ReadingError> {
    (0..count).try_for_each(|_| reader.get_var_int().map(drop))
}

/// `AnnotationUpdateAction`.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Action {
    Create(Uuid, Annotation),
    Delete(Uuid),
    Move(Uuid, [u8; POSITION_SIZE]),
    ClearAll,
    Rotate(Uuid, [u8; ROTATION_SIZE]),
}

fn read_bytes<const N: usize>(reader: &mut &[u8]) -> Result<[u8; N], ReadingError> {
    let mut bytes = [0; N];
    bytes.copy_from_slice(reader.read_slice_borrowed(N)?);
    Ok(bytes)
}

impl Action {
    fn read(reader: &mut &[u8]) -> Result<Self, ReadingError> {
        Ok(match reader.get_u8()? {
            0 => Self::Create(reader.get_uuid()?, Annotation::read(reader)?),
            1 => Self::Delete(reader.get_uuid()?),
            2 => Self::Move(reader.get_uuid()?, read_bytes(reader)?),
            3 => Self::ClearAll,
            4 => Self::Rotate(reader.get_uuid()?, read_bytes(reader)?),
            other => {
                return Err(ReadingError::Message(format!(
                    "unknown change of annotations {other}"
                )));
            }
        })
    }

    fn write(&self, data: &mut Vec<u8>) -> Result<(), WritingError> {
        let mut start = |kind, id| {
            data.write_u8(kind)?;
            data.write_uuid(id)
        };
        match self {
            Self::Create(id, annotation) => {
                start(0, id)?;
                data.write_slice(&annotation.data)
            }
            Self::Delete(id) => start(1, id),
            Self::Move(id, position) => {
                start(2, id)?;
                data.write_slice(position)
            }
            Self::ClearAll => data.write_u8(3),
            Self::Rotate(id, rotation) => {
                start(4, id)?;
                data.write_slice(rotation)
            }
        }
    }

    /// Returns whether anything changed.
    fn apply(&self, annotations: &mut Annotations) -> bool {
        let mut place = |id, offset, value: &[u8]| {
            let annotation = annotations.get_mut(id);
            annotation
                .map(|annotation| annotation.set_placement(offset, value))
                .is_some()
        };
        match self {
            Self::Move(id, position) => place(id, 0, position),
            Self::Rotate(id, rotation) => place(id, POSITION_SIZE, rotation),
            Self::Create(id, annotation) => {
                annotations.insert(*id, annotation.clone());
                true
            }
            Self::Delete(id) => annotations.remove(id).is_some(),
            Self::ClearAll => {
                let changes = !annotations.is_empty();
                annotations.clear();
                changes
            }
        }
    }
}

fn load(world: &World) -> Annotations {
    let Some(NbtTag::Compound(saved)) = world.get_custom_data(NAMESPACE, KEY) else {
        return Annotations::new();
    };
    saved
        .child_tags
        .iter()
        .filter_map(|(id, data)| {
            let data: Vec<_> = data
                .extract_byte_array()?
                .iter()
                .map(|byte| byte.cast_unsigned())
                .collect();
            Some((
                Uuid::parse_str(id).ok()?,
                Annotation::read(&mut data.as_slice()).ok()?,
            ))
        })
        .collect()
}

fn save(world: &World, annotations: &Annotations) {
    let mut saved = NbtCompound::new();
    for (id, annotation) in annotations {
        let data = annotation.data.iter().map(|byte| byte.cast_signed());
        saved.put(&id.to_string(), NbtTag::ByteArray(data.collect()));
    }
    world.set_custom_data(NAMESPACE, KEY, NbtTag::Compound(saved));
}

/// Runs `change` on the annotations of a world, which are loaded when the first player needs
/// them.
fn with_annotations<T>(
    axiom: &Axiom,
    world: &World,
    change: impl FnOnce(&mut Annotations) -> T,
) -> T {
    axiom.with_world(world, |state| {
        change(state.annotations.get_or_insert_with(|| load(world)))
    })
}

/// `UpdateAnnotationPacketListener`.
pub fn update(context: Context, reader: &mut &[u8]) -> Result<(), ReadingError> {
    let mut actions = read_list(reader, reader.len(), Action::read)?;
    let world = context.player.world();
    if !context.axiom.config.annotations
        || !context.may(Permission::AnnotationCreate)
        || !context.may_modify(&world, world.world_key())
    {
        return Ok(());
    }
    let clears_all = actions.contains(&Action::ClearAll);
    if clears_all && !context.may(Permission::AnnotationClearAll) {
        actions.retain(|action| *action != Action::ClearAll);
        // The client already removed them.
        send_all(context, &world);
    }
    with_annotations(context.axiom, &world, |annotations| {
        let mut changed = false;
        for action in &actions {
            changed |= action.apply(annotations);
        }
        if changed {
            save(&world, annotations);
        }
    });
    let server: &Arc<Server> = context.server;
    context
        .axiom
        .for_each_user(server, &world, |user| send(user, &actions));
    Ok(())
}

/// Replaces what the client knows with the annotations of a world.
pub fn send_all(context: Context, world: &World) {
    if !context.axiom.config.annotations {
        return;
    }
    let mut actions = vec![Action::ClearAll];
    with_annotations(context.axiom, world, |annotations| {
        let annotations = annotations.iter();
        actions.extend(annotations.map(|(id, data)| Action::Create(*id, data.clone())));
    });
    send(context, &actions);
}

fn send(context: Context, actions: &[Action]) {
    let mut count = 0;
    let mut entries = Vec::new();
    let send = |count, entries: &[u8]| {
        context.send("axiom:annotation_update", |data| {
            data.write_var_int(&VarInt(count))?;
            data.write_slice(entries)
        });
    };
    for action in actions {
        let mut entry = Vec::new();
        if action.write(&mut entry).is_err() {
            continue;
        }
        if count > 0 && entries.len() + entry.len() > MAX_PAYLOAD_SIZE {
            send(count, &entries);
            entries.clear();
            count = 0;
        }
        entries.append(&mut entry);
        count += 1;
    }
    if count > 0 {
        send(count, &entries);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: Uuid = Uuid::from_u128(7);

    /// A text with 0 as every value except for the text itself.
    fn text() -> Vec<u8> {
        let mut data = vec![1, 2, b'H', b'i'];
        data.resize(4 + 28 + 1 + 8 + 1 + 4 + 1, 0);
        data
    }

    fn line() -> Vec<u8> {
        let mut data = vec![0, 1, 2, 3];
        data.extend_from_slice(&[0; 4]); // Width
        data.extend_from_slice(&[0, 10, 20, 30]); // Color
        data.extend_from_slice(&[2, 5, 6]); // Offsets
        data
    }

    fn read(data: &[u8]) -> Annotation {
        let mut reader = data;
        let annotation = Annotation::read(&mut reader).unwrap();
        assert!(reader.is_empty());
        annotation
    }

    #[test]
    fn every_kind_is_read_to_its_end() {
        assert_eq!(read(&text()).data, text());
        let mut opaque = line();
        opaque[8] = 0xFF;
        assert_eq!(read(&line()).data, opaque);

        let mut image = vec![2, 0];
        image.resize(2 + 28 + 1 + 12 + 1, 0);
        read(&image);
        let mut freehand = vec![3, 1, 2, 3, 4, 0, 0, 0, 0, 1];
        assert!(Annotation::read(&mut freehand.as_slice()).is_err());
        freehand.push(9);
        read(&freehand);
        let mut lines = vec![4, 2];
        lines.resize(2 + 16 + 4, 0);
        read(&lines);
        read(&[5, 1, 2, 3, 4, 5, 6, 0, 0, 0, 0]);
        assert!(Annotation::read(&mut [6].as_slice()).is_err());
    }

    #[test]
    fn only_texts_and_images_move() {
        let mut annotations = Annotations::new();
        assert!(!Action::Move(ID, [1; 12]).apply(&mut annotations));
        assert!(Action::Create(ID, read(&text())).apply(&mut annotations));
        assert!(Action::Move(ID, [1; 12]).apply(&mut annotations));
        assert!(Action::Rotate(ID, [2; 16]).apply(&mut annotations));
        let mut expected = text();
        expected[4..16].fill(1);
        expected[16..32].fill(2);
        assert_eq!(annotations[&ID].data, expected);

        Action::Create(ID, read(&line())).apply(&mut annotations);
        Action::Move(ID, [1; 12]).apply(&mut annotations);
        assert_eq!(annotations[&ID], read(&line()));
        assert!(Action::ClearAll.apply(&mut annotations));
        assert!(!Action::Delete(ID).apply(&mut annotations));
    }

    #[test]
    fn actions_are_sent_like_they_came() {
        let actions = [
            Action::Create(ID, read(&text())),
            Action::Delete(ID),
            Action::Move(ID, [3; 12]),
            Action::ClearAll,
            Action::Rotate(ID, [4; 16]),
        ];
        let mut data = Vec::new();
        for action in &actions {
            action.write(&mut data).unwrap();
        }
        let mut reader = data.as_slice();
        for action in &actions {
            assert_eq!(&Action::read(&mut reader).unwrap(), action);
        }
        assert!(reader.is_empty());
    }
}
