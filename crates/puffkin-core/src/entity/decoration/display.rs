mod actor;
#[cfg(test)]
mod molang;
mod placement;
mod text_shape;

use puffkin_data::block_state::PistonBehavior;
use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicI8, AtomicI32, AtomicU8, AtomicU32, Ordering},
};

use puffkin_data::{
    BlockStateId, custom_block::raw_seen_on_java, damage::DamageType, item_stack::ItemStack,
};
use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
use puffkin_protocol::{
    bedrock::client::{
        CPrimitiveShapes,
        set_actor_data::{MetadataValue, PropertySyncData, SyncedActorDataList, entity_data_key},
    },
    codec::{item_stack_seralizer::ItemStackSerializer, var_int::VarInt},
    java::client::play::MetadataSerializer,
    ser::{NetworkWriteExt, WritingError},
};
use puffkin_util::{
    math::{quaternion::Quaternion, transformation::Transformation, vector3::Vector3},
    text::TextComponent,
    version::JavaMinecraftVersion,
};
use puffkin_world::block::BlockStateCodec;

use crate::{
    entity::{Entity, EntityBase, living::LivingEntity, seat_on, shown_seat_on},
    net::bedrock::BedrockClient,
    server::Server,
    world::{entity_islands::AuditedReach, entity_tracker::TrackedEntity},
};
use actor::{BedrockActor, Shown};
pub use placement::Place;
use placement::Placement;
use text_shape::{Animation, Frame};

/// Vanilla `Display.BillboardConstraints`.
const BILLBOARD_FIXED: u8 = 0;
const BILLBOARD_HORIZONTAL: u8 = 2;

#[derive(Clone, Copy, Debug)]
pub struct Vector3fSerializer(pub f32, pub f32, pub f32);

impl MetadataSerializer for Vector3fSerializer {
    fn write_metadata(
        &self,
        writer: &mut impl std::io::Write,
        _version: &puffkin_util::version::JavaMinecraftVersion,
    ) -> Result<(), WritingError> {
        writer.write_f32(self.0)?;
        writer.write_f32(self.1)?;
        writer.write_f32(self.2)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct QuaternionfSerializer(pub f32, pub f32, pub f32, pub f32);

impl MetadataSerializer for QuaternionfSerializer {
    fn write_metadata(
        &self,
        writer: &mut impl std::io::Write,
        _version: &puffkin_util::version::JavaMinecraftVersion,
    ) -> Result<(), WritingError> {
        writer.write_f32(self.0)?;
        writer.write_f32(self.1)?;
        writer.write_f32(self.2)?;
        writer.write_f32(self.3)
    }
}

pub struct DisplayEntity {
    pub entity: Entity,
    pub interpolation_start_delta_ticks: AtomicI32,
    pub interpolation_duration: AtomicI32,
    pub teleport_duration: AtomicI32,
    pub view_range: Mutex<f32>,
    pub shadow_radius: Mutex<f32>,
    pub shadow_strength: Mutex<f32>,
    pub width: Mutex<f32>,
    pub height: Mutex<f32>,
    pub glow_color_override: AtomicI32,
    pub billboard: AtomicU8,
    pub brightness: AtomicI32,
    pub translation: Mutex<Vector3<f32>>,
    pub scale: Mutex<Vector3<f32>>,
    pub left_rotation: Mutex<[f32; 4]>,
    pub right_rotation: Mutex<[f32; 4]>,
    /// Counts how often the client was told to start interpolating.
    interpolation_starts: AtomicU32,
    /// Where Bedrock players see it.
    bedrock_placement: Mutex<Placement>,
}

impl DisplayEntity {
    pub fn new(entity: Entity) -> Self {
        entity.no_physics.store(true, Ordering::Relaxed);
        Self {
            entity,
            interpolation_start_delta_ticks: AtomicI32::new(0),
            interpolation_duration: AtomicI32::new(0),
            teleport_duration: AtomicI32::new(0),
            view_range: Mutex::new(1.0),
            shadow_radius: Mutex::new(0.0),
            shadow_strength: Mutex::new(1.0),
            width: Mutex::new(0.0),
            height: Mutex::new(0.0),
            glow_color_override: AtomicI32::new(-1),
            billboard: AtomicU8::new(0),
            brightness: AtomicI32::new(-1),
            translation: Mutex::new(Vector3::new(0.0, 0.0, 0.0)),
            scale: Mutex::new(Vector3::new(1.0, 1.0, 1.0)),
            left_rotation: Mutex::new([0.0, 0.0, 0.0, 1.0]),
            right_rotation: Mutex::new([0.0, 0.0, 0.0, 1.0]),
            interpolation_starts: AtomicU32::new(0),
            bedrock_placement: Mutex::default(),
        }
    }

    pub fn transformation(&self) -> Transformation {
        let rotation = |[x, y, z, w]: [f32; 4]| Quaternion::new(x, y, z, w);
        Transformation {
            translation: self.get_translation(),
            left_rotation: rotation(self.get_left_rotation()),
            scale: self.get_scale(),
            right_rotation: rotation(self.get_right_rotation()),
        }
    }

    fn interpolation_starts(&self) -> u32 {
        self.interpolation_starts.load(Ordering::Relaxed)
    }

    fn place(&self) -> Place {
        Place {
            position: self.entity.pos.load(),
            yaw: self.entity.yaw.load(),
            pitch: self.entity.pitch.load(),
        }
    }

    /// Where Bedrock players see the display, which lags behind for its teleport duration.
    pub(crate) fn bedrock_place(&self) -> Place {
        self.bedrock_placement
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .shown()
            .unwrap_or_else(|| self.place())
    }

    pub(crate) fn tick_bedrock_place(&self, is_watched: bool) {
        let mut placement = self
            .bedrock_placement
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if is_watched {
            let steps = if self.entity.has_vehicle() {
                0
            } else {
                self.get_teleport_duration()
            };
            placement.tick(self.place(), steps);
        } else if placement.shown().is_some() {
            *placement = Placement::default();
        }
    }

    pub fn get_interpolation_start_delta_ticks(&self) -> i32 {
        self.interpolation_start_delta_ticks.load(Ordering::Relaxed)
    }

    pub fn set_interpolation_start_delta_ticks(&self, ticks: i32) {
        self.interpolation_start_delta_ticks
            .store(ticks, Ordering::Relaxed);
        self.interpolation_starts.fetch_add(1, Ordering::Relaxed);
        // Forced like vanilla `setTransformationInterpolationDelay`: resending the same delay is
        // what restarts the client's interpolation for a new transformation.
        self.entity.set_synced_data_forced(
            puffkin_data::tracked_data::display::START_INTERPOLATION,
            VarInt(ticks),
        );
    }

    pub fn get_interpolation_duration(&self) -> i32 {
        self.interpolation_duration.load(Ordering::Relaxed)
    }

    pub fn set_interpolation_duration(&self, duration: i32) {
        self.interpolation_duration
            .store(duration, Ordering::Relaxed);
        self.entity.set_synced_data(
            puffkin_data::tracked_data::display::INTERPOLATION_DURATION,
            VarInt(duration),
        );
    }

    pub fn get_teleport_duration(&self) -> i32 {
        self.teleport_duration.load(Ordering::Relaxed)
    }

    pub fn set_teleport_duration(&self, duration: i32) {
        self.teleport_duration.store(duration, Ordering::Relaxed);
        self.entity.set_synced_data(
            puffkin_data::tracked_data::display::TELEPORT_DURATION,
            VarInt(duration),
        );
    }

    pub fn get_translation(&self) -> Vector3<f32> {
        *self
            .translation
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn set_translation(&self, translation: Vector3<f32>) {
        *self
            .translation
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = translation;
        self.entity.set_synced_data(
            puffkin_data::tracked_data::display::TRANSLATION,
            Vector3fSerializer(translation.x, translation.y, translation.z),
        );
    }

    pub fn get_scale(&self) -> Vector3<f32> {
        *self
            .scale
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn set_scale(&self, scale: Vector3<f32>) {
        *self
            .scale
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = scale;
        self.entity.set_synced_data(
            puffkin_data::tracked_data::display::SCALE,
            Vector3fSerializer(scale.x, scale.y, scale.z),
        );
    }

    pub fn get_left_rotation(&self) -> [f32; 4] {
        *self
            .left_rotation
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn set_left_rotation(&self, left_rotation: [f32; 4]) {
        *self
            .left_rotation
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = left_rotation;
        self.entity.set_synced_data(
            puffkin_data::tracked_data::display::LEFT_ROTATION,
            QuaternionfSerializer(
                left_rotation[0],
                left_rotation[1],
                left_rotation[2],
                left_rotation[3],
            ),
        );
    }

    pub fn get_right_rotation(&self) -> [f32; 4] {
        *self
            .right_rotation
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn set_right_rotation(&self, right_rotation: [f32; 4]) {
        *self
            .right_rotation
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = right_rotation;
        self.entity.set_synced_data(
            puffkin_data::tracked_data::display::RIGHT_ROTATION,
            QuaternionfSerializer(
                right_rotation[0],
                right_rotation[1],
                right_rotation[2],
                right_rotation[3],
            ),
        );
    }

    pub fn get_billboard(&self) -> u8 {
        self.billboard.load(Ordering::Relaxed)
    }

    pub fn set_billboard(&self, billboard: u8) {
        self.billboard.store(billboard, Ordering::Relaxed);
        self.entity
            .set_synced_data(puffkin_data::tracked_data::display::BILLBOARD, billboard);
    }

    pub fn get_brightness(&self) -> i32 {
        self.brightness.load(Ordering::Relaxed)
    }

    pub fn set_brightness(&self, brightness: i32) {
        self.brightness.store(brightness, Ordering::Relaxed);
        self.entity.set_synced_data(
            puffkin_data::tracked_data::display::BRIGHTNESS,
            VarInt(brightness),
        );
    }

    pub fn get_view_range(&self) -> f32 {
        *self
            .view_range
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn set_view_range(&self, view_range: f32) {
        *self
            .view_range
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = view_range;
        self.entity
            .set_synced_data(puffkin_data::tracked_data::display::VIEW_RANGE, view_range);
    }

    pub fn get_shadow_radius(&self) -> f32 {
        *self
            .shadow_radius
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn set_shadow_radius(&self, shadow_radius: f32) {
        *self
            .shadow_radius
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = shadow_radius;
        self.entity.set_synced_data(
            puffkin_data::tracked_data::display::SHADOW_RADIUS,
            shadow_radius,
        );
    }

    pub fn get_shadow_strength(&self) -> f32 {
        *self
            .shadow_strength
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn set_shadow_strength(&self, shadow_strength: f32) {
        *self
            .shadow_strength
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = shadow_strength;
        self.entity.set_synced_data(
            puffkin_data::tracked_data::display::SHADOW_STRENGTH,
            shadow_strength,
        );
    }

    pub fn get_display_width(&self) -> f32 {
        *self
            .width
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn set_display_width(&self, width: f32) {
        *self
            .width
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = width;
        self.entity
            .set_synced_data(puffkin_data::tracked_data::display::WIDTH, width);
    }

    pub fn get_display_height(&self) -> f32 {
        *self
            .height
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn set_display_height(&self, height: f32) {
        *self
            .height
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = height;
        self.entity
            .set_synced_data(puffkin_data::tracked_data::display::HEIGHT, height);
    }

    pub fn get_glow_color_override(&self) -> i32 {
        self.glow_color_override.load(Ordering::Relaxed)
    }

    pub fn set_glow_color_override(&self, color: i32) {
        self.glow_color_override.store(color, Ordering::Relaxed);
        self.entity.set_synced_data(
            puffkin_data::tracked_data::display::GLOW_COLOR_OVERRIDE,
            VarInt(color),
        );
    }

    #[allow(clippy::too_many_lines)]
    pub fn init_display_data_tracker(&self) {
        let view_range = *self
            .view_range
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let shadow_radius = *self
            .shadow_radius
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let shadow_strength = *self
            .shadow_strength
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let width = *self
            .width
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let height = *self
            .height
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let translation = *self
            .translation
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let scale = *self
            .scale
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let left_rotation = *self
            .left_rotation
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let right_rotation = *self
            .right_rotation
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        self.entity.set_synced_data(
            puffkin_data::tracked_data::display::START_INTERPOLATION,
            VarInt(self.interpolation_start_delta_ticks.load(Ordering::Relaxed)),
        );
        self.entity.set_synced_data(
            puffkin_data::tracked_data::display::INTERPOLATION_DURATION,
            VarInt(self.interpolation_duration.load(Ordering::Relaxed)),
        );
        self.entity.set_synced_data(
            puffkin_data::tracked_data::display::TRANSLATION,
            Vector3fSerializer(translation.x, translation.y, translation.z),
        );
        self.entity.set_synced_data(
            puffkin_data::tracked_data::display::SCALE,
            Vector3fSerializer(scale.x, scale.y, scale.z),
        );
        self.entity.set_synced_data(
            puffkin_data::tracked_data::display::LEFT_ROTATION,
            QuaternionfSerializer(
                left_rotation[0],
                left_rotation[1],
                left_rotation[2],
                left_rotation[3],
            ),
        );
        self.entity.set_synced_data(
            puffkin_data::tracked_data::display::RIGHT_ROTATION,
            QuaternionfSerializer(
                right_rotation[0],
                right_rotation[1],
                right_rotation[2],
                right_rotation[3],
            ),
        );
        self.entity.set_synced_data(
            puffkin_data::tracked_data::display::BILLBOARD,
            self.billboard.load(Ordering::Relaxed),
        );
        self.entity.set_synced_data(
            puffkin_data::tracked_data::display::BRIGHTNESS,
            VarInt(self.brightness.load(Ordering::Relaxed)),
        );
        self.entity
            .set_synced_data(puffkin_data::tracked_data::display::VIEW_RANGE, view_range);
        self.entity.set_synced_data(
            puffkin_data::tracked_data::display::SHADOW_RADIUS,
            shadow_radius,
        );
        self.entity.set_synced_data(
            puffkin_data::tracked_data::display::SHADOW_STRENGTH,
            shadow_strength,
        );
        self.entity
            .set_synced_data(puffkin_data::tracked_data::display::WIDTH, width);
        self.entity
            .set_synced_data(puffkin_data::tracked_data::display::HEIGHT, height);
        self.entity.set_synced_data(
            puffkin_data::tracked_data::display::TELEPORT_DURATION,
            VarInt(self.teleport_duration.load(Ordering::Relaxed)),
        );
        self.entity.set_synced_data(
            puffkin_data::tracked_data::display::GLOW_COLOR_OVERRIDE,
            VarInt(self.glow_color_override.load(Ordering::Relaxed)),
        );
    }

    pub fn write_display_nbt(&self, nbt: &mut NbtCompound) {
        nbt.put_int(
            "interpolation_duration",
            self.interpolation_duration.load(Ordering::Relaxed),
        );
        nbt.put_float(
            "view_range",
            *self
                .view_range
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        nbt.put_float(
            "shadow_radius",
            *self
                .shadow_radius
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        nbt.put_float(
            "shadow_strength",
            *self
                .shadow_strength
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        nbt.put_float(
            "width",
            *self
                .width
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        nbt.put_float(
            "height",
            *self
                .height
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        nbt.put_int(
            "teleport_duration",
            self.teleport_duration.load(Ordering::Relaxed),
        );

        let billboard_str = match self.billboard.load(Ordering::Relaxed) {
            1 => "vertical",
            2 => "horizontal",
            3 => "center",
            _ => "fixed",
        };
        nbt.put_string("billboard", billboard_str.into());

        let brightness = self.brightness.load(Ordering::Relaxed);
        if brightness != -1 {
            let block = (brightness >> 4) & 0xF;
            let sky = (brightness >> 20) & 0xF;
            let mut b_compound = NbtCompound::new();
            b_compound.put_int("block", block);
            b_compound.put_int("sky", sky);
            nbt.put("brightness", NbtTag::Compound(b_compound));
        }

        nbt.put_int("glow_color_override", self.get_glow_color_override());

        let mut transform = NbtCompound::new();
        let Vector3 { x, y, z } = self.get_translation();
        transform.put("translation", float_list(&[x, y, z]));
        let Vector3 { x, y, z } = self.get_scale();
        transform.put("scale", float_list(&[x, y, z]));
        transform.put("left_rotation", float_list(&self.get_left_rotation()));
        transform.put("right_rotation", float_list(&self.get_right_rotation()));
        nbt.put("transformation", NbtTag::Compound(transform));
    }

    /// Vanilla `Display.readAdditionalSaveData`: what is missing goes back to its default.
    pub fn read_display_nbt(&self, nbt: &NbtCompound) {
        let transformation = nbt
            .get("transformation")
            .and_then(read_transformation)
            .unwrap_or(Transformation::IDENTITY);
        store(&self.translation, transformation.translation);
        store(&self.scale, transformation.scale);
        for (field, Quaternion { x, y, z, w }) in [
            (&self.left_rotation, transformation.left_rotation),
            (&self.right_rotation, transformation.right_rotation),
        ] {
            store(field, [x, y, z, w]);
        }

        self.interpolation_duration.store(
            nbt.get_numeric_int("interpolation_duration").unwrap_or(0),
            Ordering::Relaxed,
        );
        self.teleport_duration.store(
            nbt.get_numeric_int("teleport_duration")
                .unwrap_or(0)
                .clamp(0, 59),
            Ordering::Relaxed,
        );
        for (name, field, default) in [
            ("view_range", &self.view_range, 1.0),
            ("shadow_radius", &self.shadow_radius, 0.0),
            ("shadow_strength", &self.shadow_strength, 1.0),
            ("width", &self.width, 0.0),
            ("height", &self.height, 0.0),
        ] {
            store(field, nbt.get_numeric_float(name).unwrap_or(default));
        }
        self.glow_color_override.store(
            nbt.get_numeric_int("glow_color_override").unwrap_or(-1),
            Ordering::Relaxed,
        );
        self.billboard.store(
            match nbt.get_string("billboard") {
                Some("vertical") => 1,
                Some("horizontal") => 2,
                Some("center") => 3,
                _ => 0,
            },
            Ordering::Relaxed,
        );
        self.brightness.store(
            nbt.get_compound("brightness")
                .and_then(read_brightness)
                .unwrap_or(-1),
            Ordering::Relaxed,
        );
        self.set_interpolation_start_delta_ticks(
            nbt.get_numeric_int("start_interpolation").unwrap_or(0),
        );
    }
}

fn store<T>(field: &Mutex<T>, value: T) {
    *field
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = value;
}

/// Vanilla ignores a brightness without both values, such as the empty one Axiom sends.
fn read_brightness(brightness: &NbtCompound) -> Option<i32> {
    let level = |name| {
        let level = brightness.get_numeric_int(name)?;
        (0..=15).contains(&level).then_some(level)
    };
    Some((level("sky")? << 20) | (level("block")? << 4))
}

/// Vanilla `FloatTag.valueOf` turns a negative zero, which decomposed matrices have, into a
/// positive one.
fn float_list(values: &[f32]) -> NbtTag {
    NbtTag::List(values.iter().map(|value| (value + 0.0).into()).collect())
}

/// Vanilla `Transformation.EXTENDED_CODEC`: all four fields, or a row-major matrix.
fn read_transformation(tag: &NbtTag) -> Option<Transformation> {
    let Some(fields) = tag.extract_compound() else {
        return read_floats(tag).map(|rows| Transformation::from_matrix(&rows));
    };
    Some(Transformation {
        translation: read_vector(fields.get("translation")?)?,
        left_rotation: read_quaternion(fields.get("left_rotation")?)?,
        scale: read_vector(fields.get("scale")?)?,
        right_rotation: read_quaternion(fields.get("right_rotation")?)?,
    })
}

/// Vanilla `ExtraCodecs.QUATERNIONF`: the components, or an angle and an axis.
fn read_quaternion(tag: &NbtTag) -> Option<Quaternion> {
    let Some(fields) = tag.extract_compound() else {
        return read_floats(tag).map(|[x, y, z, w]| Quaternion::new(x, y, z, w).normalize());
    };
    Some(Quaternion::from_axis_angle(
        fields.get_numeric_float("angle")?,
        read_vector(fields.get("axis")?)?,
    ))
}

fn read_vector(tag: &NbtTag) -> Option<Vector3<f32>> {
    read_floats(tag).map(|[x, y, z]| Vector3::new(x, y, z))
}

/// Vanilla `ValueInput.read` keeps the partial result of a codec that fails. For a list this skips
/// what is not a number and cuts off what is too much.
fn read_floats<const N: usize>(tag: &NbtTag) -> Option<[f32; N]> {
    let values: Vec<f32> = match tag {
        NbtTag::List(list) => list
            .iter()
            .filter_map(NbtTag::as_numeric_float)
            .take(N)
            .collect(),
        NbtTag::ByteArray(array) => array.iter().take(N).map(|value| (*value).into()).collect(),
        NbtTag::IntArray(array) => array.iter().take(N).map(|value| *value as f32).collect(),
        NbtTag::LongArray(array) => array.iter().take(N).map(|value| *value as f32).collect(),
        _ => return None,
    };
    values.try_into().ok()
}

pub struct BlockDisplayEntity {
    pub display: DisplayEntity,
    pub block_state: AtomicI32,
    bedrock: BedrockActor,
}

impl BlockDisplayEntity {
    pub fn new(entity: Entity) -> Arc<Self> {
        Arc::new(Self {
            display: DisplayEntity::new(entity),
            block_state: AtomicI32::new(0),
            bedrock: BedrockActor::default(),
        })
    }

    fn shown(&self) -> Shown {
        Shown::Block(display_state_id(self.get_block_state()).unwrap_or(BlockStateId::AIR))
    }

    pub fn get_block_state(&self) -> i32 {
        self.block_state.load(Ordering::Relaxed)
    }

    pub fn set_block_state(&self, block_state: i32) {
        self.block_state.store(block_state, Ordering::Relaxed);
        self.display.entity.set_synced_data(
            puffkin_data::tracked_data::block_display::BLOCK_STATE,
            VarInt(raw_seen_on_java(block_state)),
        );
    }
}

fn display_state_id(raw: i32) -> Option<BlockStateId> {
    u16::try_from(raw).ok().and_then(BlockStateId::from_raw)
}

impl EntityBase for BlockDisplayEntity {
    fn piston_push_reaction(&self) -> PistonBehavior {
        PistonBehavior::Ignore
    }

    fn write_custom_nbt(&self, nbt: &mut NbtCompound) {
        self.display.write_display_nbt(nbt);
        let id = display_state_id(self.get_block_state()).unwrap_or(BlockStateId::AIR);
        nbt.put("block_state", BlockStateCodec::state_to_nbt(id));
    }

    fn read_custom_nbt(&self, nbt: &NbtCompound) {
        self.display.read_display_nbt(nbt);
        let state = match nbt.get("block_state") {
            // Earlier Puffkin worlds stored the raw registry id.
            Some(NbtTag::Int(raw)) => display_state_id(*raw),
            state => state.and_then(BlockStateCodec::state_from_nbt),
        }
        .unwrap_or(BlockStateId::AIR);
        self.block_state
            .store(i32::from(state.as_u16()), Ordering::Relaxed);
        self.init_data_tracker();
    }

    fn audited_reach(&self) -> Option<AuditedReach> {
        AuditedReach::at_rest(self)
    }

    fn tick(&self, _caller: &dyn EntityBase, _server: &Server) {}

    fn init_data_tracker(&self) {
        self.display.init_display_data_tracker();
        self.display.entity.set_synced_data(
            puffkin_data::tracked_data::block_display::BLOCK_STATE,
            VarInt(raw_seen_on_java(self.get_block_state())),
        );
    }

    fn entity_bedrock_properties(&self) -> PropertySyncData {
        self.bedrock.properties(&self.display, self.shown())
    }

    fn entity_bedrock_spawn_metadata(
        &self,
        _client: &BedrockClient,
    ) -> Option<SyncedActorDataList> {
        Some(BedrockActor::spawn_metadata())
    }

    fn send_bedrock_spawn_extras(
        &self,
        client: &BedrockClient,
        send: &mut dyn FnMut(bytes::Bytes),
    ) {
        self.bedrock
            .send_equipment(&self.display, self.shown(), client, send);
    }

    fn send_bedrock_changes(&self, tracked: &TrackedEntity) {
        self.bedrock
            .send_changes(&self.display, || self.shown(), tracked);
    }

    fn get_entity(&self) -> &Entity {
        &self.display.entity
    }

    fn get_display(&self) -> Option<&DisplayEntity> {
        Some(&self.display)
    }

    fn get_living_entity(&self) -> Option<&LivingEntity> {
        None
    }

    fn cast_any(&self) -> &dyn std::any::Any {
        self
    }

    fn is_pushable(&self) -> bool {
        false
    }

    fn is_pushed_by_fluids(&self) -> bool {
        false
    }

    fn can_hit(&self) -> bool {
        false
    }

    fn ignore_explosion(
        &self,
        _explosion: &crate::world::Explosion<'_>,
        _world: &crate::world::World,
    ) -> bool {
        true
    }

    fn damage_with_context(
        &self,
        _caller: &dyn EntityBase,
        _amount: f32,
        _damage_type: DamageType,
        _position: Option<Vector3<f64>>,
        _source: Option<&dyn EntityBase>,
        _cause: Option<&dyn EntityBase>,
    ) -> bool {
        false
    }
}

pub struct ItemDisplayEntity {
    pub display: DisplayEntity,
    pub item_stack: Mutex<ItemStack>,
    pub item_display: AtomicU8,
    bedrock: BedrockActor,
}

impl ItemDisplayEntity {
    pub fn new(entity: Entity) -> Arc<Self> {
        Arc::new(Self {
            display: DisplayEntity::new(entity),
            item_stack: Mutex::new(ItemStack::new(0, &puffkin_data::item::Item::AIR)),
            item_display: AtomicU8::new(0),
            bedrock: BedrockActor::default(),
        })
    }

    fn shown(&self) -> Shown {
        Shown::Item {
            stack: self.get_item(),
            context: self.get_item_display_mode(),
        }
    }

    pub fn get_item(&self) -> ItemStack {
        self.item_stack
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn set_item(&self, item: ItemStack) {
        *self
            .item_stack
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = item.clone();
        self.display.entity.set_synced_data(
            puffkin_data::tracked_data::item_display::ITEM,
            ItemStackSerializer::from(item),
        );
    }

    pub fn get_item_display_mode(&self) -> u8 {
        self.item_display.load(Ordering::Relaxed)
    }

    pub fn set_item_display_mode(&self, mode: u8) {
        self.item_display.store(mode, Ordering::Relaxed);
        self.display
            .entity
            .set_synced_data(puffkin_data::tracked_data::item_display::ITEM_DISPLAY, mode);
    }
}

impl EntityBase for ItemDisplayEntity {
    fn piston_push_reaction(&self) -> PistonBehavior {
        PistonBehavior::Ignore
    }

    fn write_custom_nbt(&self, nbt: &mut NbtCompound) {
        self.display.write_display_nbt(nbt);
        if let Some(mut item) = self.get_item().to_nbt() {
            if item
                .get_compound("components")
                .is_some_and(NbtCompound::is_empty)
            {
                item.child_tags.remove("components");
            }
            nbt.put_compound("item", item);
        }
        let display_mode_str = match self.item_display.load(Ordering::Relaxed) {
            1 => "thirdperson_lefthand",
            2 => "thirdperson_righthand",
            3 => "firstperson_lefthand",
            4 => "firstperson_righthand",
            5 => "head",
            6 => "gui",
            7 => "ground",
            8 => "fixed",
            _ => "none",
        };
        nbt.put_string("item_display", display_mode_str.to_string());
    }

    fn read_custom_nbt(&self, nbt: &NbtCompound) {
        self.display.read_display_nbt(nbt);
        let item = nbt
            .get_compound("item")
            .and_then(ItemStack::read_item_stack)
            .unwrap_or_else(|| ItemStack::new(0, &puffkin_data::item::Item::AIR));
        *self
            .item_stack
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = item;
        let mode = match nbt.get_string("item_display").unwrap_or_default() {
            "thirdperson_lefthand" => 1,
            "thirdperson_righthand" => 2,
            "firstperson_lefthand" => 3,
            "firstperson_righthand" => 4,
            "head" => 5,
            "gui" => 6,
            "ground" => 7,
            "fixed" => 8,
            _ => 0,
        };
        self.item_display.store(mode, Ordering::Relaxed);
        self.init_data_tracker();
    }

    fn audited_reach(&self) -> Option<AuditedReach> {
        AuditedReach::at_rest(self)
    }

    fn tick(&self, _caller: &dyn EntityBase, _server: &Server) {}

    fn init_data_tracker(&self) {
        self.display.init_display_data_tracker();
        self.display.entity.set_synced_data(
            puffkin_data::tracked_data::item_display::ITEM,
            ItemStackSerializer::from(
                self.item_stack
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
            ),
        );
        self.display.entity.set_synced_data(
            puffkin_data::tracked_data::item_display::ITEM_DISPLAY,
            self.item_display.load(Ordering::Relaxed),
        );
    }

    fn entity_bedrock_properties(&self) -> PropertySyncData {
        self.bedrock.properties(&self.display, self.shown())
    }

    fn entity_bedrock_spawn_metadata(
        &self,
        _client: &BedrockClient,
    ) -> Option<SyncedActorDataList> {
        Some(BedrockActor::spawn_metadata())
    }

    fn send_bedrock_spawn_extras(
        &self,
        client: &BedrockClient,
        send: &mut dyn FnMut(bytes::Bytes),
    ) {
        self.bedrock
            .send_equipment(&self.display, self.shown(), client, send);
    }

    fn send_bedrock_changes(&self, tracked: &TrackedEntity) {
        self.bedrock
            .send_changes(&self.display, || self.shown(), tracked);
    }

    fn get_entity(&self) -> &Entity {
        &self.display.entity
    }

    fn get_display(&self) -> Option<&DisplayEntity> {
        Some(&self.display)
    }

    fn get_living_entity(&self) -> Option<&LivingEntity> {
        None
    }

    fn cast_any(&self) -> &dyn std::any::Any {
        self
    }

    fn is_pushable(&self) -> bool {
        false
    }

    fn is_pushed_by_fluids(&self) -> bool {
        false
    }

    fn can_hit(&self) -> bool {
        false
    }

    fn ignore_explosion(
        &self,
        _explosion: &crate::world::Explosion<'_>,
        _world: &crate::world::World,
    ) -> bool {
        true
    }

    fn damage_with_context(
        &self,
        _caller: &dyn EntityBase,
        _amount: f32,
        _damage_type: DamageType,
        _position: Option<Vector3<f64>>,
        _source: Option<&dyn EntityBase>,
        _cause: Option<&dyn EntityBase>,
    ) -> bool {
        false
    }
}

pub struct TextDisplayEntity {
    pub display: DisplayEntity,
    pub text: Mutex<TextComponent>,
    pub line_width: AtomicI32,
    pub background: AtomicI32,
    pub text_opacity: AtomicI8,
    pub flags: AtomicU8,
    /// What Bedrock players see, while there are any.
    bedrock: Mutex<Option<(Animation, Frame)>>,
}

impl TextDisplayEntity {
    const INITIAL_LINE_WIDTH: i32 = 200;
    const INITIAL_BACKGROUND: i32 = 0x4000_0000;
    const INITIAL_TEXT_OPACITY: i8 = -1;

    pub fn new(entity: Entity) -> Arc<Self> {
        Arc::new(Self {
            display: DisplayEntity::new(entity),
            text: Mutex::new(TextComponent::text("")),
            line_width: AtomicI32::new(Self::INITIAL_LINE_WIDTH),
            background: AtomicI32::new(Self::INITIAL_BACKGROUND),
            text_opacity: AtomicI8::new(Self::INITIAL_TEXT_OPACITY),
            flags: AtomicU8::new(0),
            bedrock: Mutex::new(None),
        })
    }

    fn bedrock_frame(&self, animation: &Animation) -> Frame {
        let entity = &self.display.entity;
        let place = self.display.bedrock_place();
        let world = entity.world.load();
        // Bedrock moves its own player ahead of the server, so the text has to hang on the vehicle
        let carrier = entity
            .get_vehicle()
            .and_then(|vehicle| {
                let seat = seat_on(vehicle.as_ref(), self)?;
                Some((vehicle.get_entity().entity_id, seat))
            })
            .or_else(|| {
                let vehicle = world.entity_tracker.get_shown_vehicle(entity.entity_id)?;
                let seat = shown_seat_on(vehicle.as_ref(), self);
                Some((vehicle.get_entity().entity_id, seat))
            })
            .unwrap_or_else(|| (entity.entity_id, Vector3::default()));
        animation.frame(
            place,
            self.display.get_view_range(),
            world.dimension.bedrock_id(),
            carrier,
        )
    }

    fn bedrock_shape(&self, frame: &Frame, client: &BedrockClient) -> CPrimitiveShapes {
        let client_data = client.client_data.load();
        let language = client_data
            .as_ref()
            .as_ref()
            .map_or("", |data| data.language_code.as_str());
        let entity = &self.display.entity;
        let player = client.player.load();
        let own_text = (player.as_ref().as_ref())
            .and_then(|player| player.own_entity_texts(&entity.entity_uuid)?.display);
        let shape = own_text.map_or_else(
            || frame.shape(entity.entity_id, language),
            |text| (frame.with_text(text)).shape(entity.entity_id, language),
        );
        CPrimitiveShapes {
            shapes: vec![shape],
        }
    }

    pub(crate) fn send_bedrock_shape(&self, client: &BedrockClient) {
        self.send_bedrock_spawn_extras(client, &mut |data| client.try_enqueue_packet(data));
    }

    pub fn get_text(&self) -> TextComponent {
        self.text
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn set_text(&self, text: TextComponent) {
        *self
            .text
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = text.clone();
        self.display
            .entity
            .set_synced_data(puffkin_data::tracked_data::text_display::TEXT, text);
    }

    pub fn get_line_width(&self) -> i32 {
        self.line_width.load(Ordering::Relaxed)
    }

    pub fn set_line_width(&self, width: i32) {
        self.line_width.store(width, Ordering::Relaxed);
        self.display.entity.set_synced_data(
            puffkin_data::tracked_data::text_display::LINE_WIDTH,
            VarInt(width),
        );
    }

    pub fn get_background_color(&self) -> i32 {
        self.background.load(Ordering::Relaxed)
    }

    pub fn set_background_color(&self, color: i32) {
        self.background.store(color, Ordering::Relaxed);
        self.display.entity.set_synced_data(
            puffkin_data::tracked_data::text_display::BACKGROUND,
            VarInt(color),
        );
    }

    pub fn get_text_opacity(&self) -> i8 {
        self.text_opacity.load(Ordering::Relaxed)
    }

    pub fn set_text_opacity(&self, opacity: i8) {
        self.text_opacity.store(opacity, Ordering::Relaxed);
        self.display.entity.set_synced_data(
            puffkin_data::tracked_data::text_display::TEXT_OPACITY,
            opacity as u8,
        );
    }

    pub fn get_shadow(&self) -> bool {
        (self.flags.load(Ordering::Relaxed) & 1) != 0
    }

    pub fn set_shadow(&self, shadow: bool) {
        let mut flags = self.flags.load(Ordering::Relaxed);
        if shadow {
            flags |= 1;
        } else {
            flags &= !1;
        }
        self.flags.store(flags, Ordering::Relaxed);
        self.display.entity.set_synced_data(
            puffkin_data::tracked_data::text_display::TEXT_DISPLAY_FLAGS,
            flags,
        );
    }

    pub fn get_see_through(&self) -> bool {
        (self.flags.load(Ordering::Relaxed) & 2) != 0
    }

    pub fn set_see_through(&self, see_through: bool) {
        let mut flags = self.flags.load(Ordering::Relaxed);
        if see_through {
            flags |= 2;
        } else {
            flags &= !2;
        }
        self.flags.store(flags, Ordering::Relaxed);
        self.display.entity.set_synced_data(
            puffkin_data::tracked_data::text_display::TEXT_DISPLAY_FLAGS,
            flags,
        );
    }

    pub fn get_use_default_background(&self) -> bool {
        (self.flags.load(Ordering::Relaxed) & 4) != 0
    }

    pub fn set_use_default_background(&self, default_bg: bool) {
        let mut flags = self.flags.load(Ordering::Relaxed);
        if default_bg {
            flags |= 4;
        } else {
            flags &= !4;
        }
        self.flags.store(flags, Ordering::Relaxed);
        self.display.entity.set_synced_data(
            puffkin_data::tracked_data::text_display::TEXT_DISPLAY_FLAGS,
            flags,
        );
    }

    pub fn get_alignment(&self) -> u8 {
        let flags = self.flags.load(Ordering::Relaxed);
        if flags & 8 != 0 {
            1
        } else if flags & 16 != 0 {
            2
        } else {
            0
        }
    }

    pub fn set_alignment(&self, align: u8) {
        let mut flags = self.flags.load(Ordering::Relaxed) & !0b1_1000;
        if align == 1 {
            flags |= 8;
        } else if align == 2 {
            flags |= 16;
        }
        self.flags.store(flags, Ordering::Relaxed);
        self.display.entity.set_synced_data(
            puffkin_data::tracked_data::text_display::TEXT_DISPLAY_FLAGS,
            flags,
        );
    }
}

impl EntityBase for TextDisplayEntity {
    fn piston_push_reaction(&self) -> PistonBehavior {
        PistonBehavior::Ignore
    }

    fn write_custom_nbt(&self, nbt: &mut NbtCompound) {
        self.display.write_display_nbt(nbt);
        nbt.put(
            "text",
            self.get_text()
                .to_nbt_tag_for_version(&JavaMinecraftVersion::V_26_4),
        );
        nbt.put_int("line_width", self.line_width.load(Ordering::Relaxed));
        nbt.put_int("background", self.background.load(Ordering::Relaxed));
        nbt.put_byte("text_opacity", self.text_opacity.load(Ordering::Relaxed));

        let flags = self.flags.load(Ordering::Relaxed);
        nbt.put_bool("shadow", flags & 1 != 0);
        nbt.put_bool("see_through", flags & 2 != 0);
        nbt.put_bool("default_background", flags & 4 != 0);
        let align_str = if flags & 8 != 0 {
            "left"
        } else if flags & 16 != 0 {
            "right"
        } else {
            "center"
        };
        nbt.put_string("alignment", align_str.to_string());
    }

    fn read_custom_nbt(&self, nbt: &NbtCompound) {
        self.display.read_display_nbt(nbt);
        if let Some(tag) = nbt.get("text") {
            // Previous saves stored JSON and always persisted this transient field.
            let legacy = nbt
                .get_int("start_interpolation")
                .and_then(|_| tag.extract_string())
                .filter(|text| text.starts_with('{'))
                .and_then(|text| puffkin_util::serde_json::from_str(text).ok());
            *self
                .text
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) =
                legacy.unwrap_or_else(|| TextComponent::from_nbt(tag));
        }
        self.line_width.store(
            nbt.get_numeric_int("line_width")
                .unwrap_or(Self::INITIAL_LINE_WIDTH),
            Ordering::Relaxed,
        );
        self.background.store(
            nbt.get_numeric_int("background")
                .unwrap_or(Self::INITIAL_BACKGROUND),
            Ordering::Relaxed,
        );
        self.text_opacity.store(
            nbt.get_numeric_byte("text_opacity")
                .unwrap_or(Self::INITIAL_TEXT_OPACITY),
            Ordering::Relaxed,
        );

        let mut flags = 0u8;
        if nbt.get_bool("shadow").unwrap_or(false) {
            flags |= 1;
        }
        if nbt.get_bool("see_through").unwrap_or(false) {
            flags |= 2;
        }
        if nbt.get_bool("default_background").unwrap_or(false) {
            flags |= 4;
        }
        if let Some(align) = nbt.get_string("alignment") {
            match align {
                "left" => flags |= 8,
                "right" => flags |= 16,
                _ => {}
            }
        }
        self.flags.store(flags, Ordering::Relaxed);
        self.init_data_tracker();
    }

    fn audited_reach(&self) -> Option<AuditedReach> {
        AuditedReach::at_rest(self)
    }

    fn tick(&self, _caller: &dyn EntityBase, _server: &Server) {}

    fn init_data_tracker(&self) {
        self.display.init_display_data_tracker();
        let text = self
            .text
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        self.display
            .entity
            .set_synced_data(puffkin_data::tracked_data::text_display::TEXT, text);
        self.display.entity.set_synced_data(
            puffkin_data::tracked_data::text_display::LINE_WIDTH,
            VarInt(self.line_width.load(Ordering::Relaxed)),
        );
        self.display.entity.set_synced_data(
            puffkin_data::tracked_data::text_display::BACKGROUND,
            VarInt(self.background.load(Ordering::Relaxed)),
        );
        self.display.entity.set_synced_data(
            puffkin_data::tracked_data::text_display::TEXT_OPACITY,
            self.text_opacity.load(Ordering::Relaxed) as u8,
        );
        self.display.entity.set_synced_data(
            puffkin_data::tracked_data::text_display::TEXT_DISPLAY_FLAGS,
            self.flags.load(Ordering::Relaxed),
        );
    }

    /// The text hangs on an actor that nobody sees or touches.
    fn entity_bedrock_spawn_metadata(
        &self,
        _client: &BedrockClient,
    ) -> Option<SyncedActorDataList> {
        let mut metadata = SyncedActorDataList::new();
        metadata.set(entity_data_key::SCALE, MetadataValue::Float(0.0));
        metadata.set(
            entity_data_key::HIT_BOX,
            MetadataValue::CompoundTag(NbtCompound::new()),
        );
        Some(metadata)
    }

    fn send_bedrock_spawn_extras(
        &self,
        client: &BedrockClient,
        send: &mut dyn FnMut(bytes::Bytes),
    ) {
        let bedrock = self.bedrock.lock().unwrap_or_else(PoisonError::into_inner);
        let frame = bedrock.as_ref().map_or_else(
            || self.bedrock_frame(&Animation::new(self)),
            |(_, frame)| frame.clone(),
        );
        drop(bedrock);
        if let Ok(data) = client.serialize_packet(&self.bedrock_shape(&frame, client)) {
            send(data);
        }
    }

    fn send_bedrock_changes(&self, tracked: &TrackedEntity) {
        let mut bedrock = self.bedrock.lock().unwrap_or_else(PoisonError::into_inner);
        if !tracked.has_bedrock_watchers() {
            *bedrock = None;
            return;
        }
        let frame = if let Some((animation, sent)) = &mut *bedrock {
            animation.tick(self);
            let frame = self.bedrock_frame(animation);
            if frame == *sent {
                return;
            }
            *sent = frame.clone();
            frame
        } else {
            let animation = Animation::new(self);
            let frame = self.bedrock_frame(&animation);
            *bedrock = Some((animation, frame.clone()));
            frame
        };
        drop(bedrock);
        tracked.for_each_bedrock_client(|client| {
            client.try_enqueue_client_packet(&self.bedrock_shape(&frame, client));
        });
    }

    fn get_entity(&self) -> &Entity {
        &self.display.entity
    }

    fn get_display(&self) -> Option<&DisplayEntity> {
        Some(&self.display)
    }

    fn get_living_entity(&self) -> Option<&LivingEntity> {
        None
    }

    fn cast_any(&self) -> &dyn std::any::Any {
        self
    }

    fn is_pushable(&self) -> bool {
        false
    }

    fn is_pushed_by_fluids(&self) -> bool {
        false
    }

    fn can_hit(&self) -> bool {
        false
    }

    fn ignore_explosion(
        &self,
        _explosion: &crate::world::Explosion<'_>,
        _world: &crate::world::World,
    ) -> bool {
        true
    }

    fn damage_with_context(
        &self,
        _caller: &dyn EntityBase,
        _amount: f32,
        _damage_type: DamageType,
        _position: Option<Vector3<f64>>,
        _source: Option<&dyn EntityBase>,
        _cause: Option<&dyn EntityBase>,
    ) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        entity::{
            decoration::mannequin::MannequinEntity,
            player::{Player, entity_texts::EntityText},
        },
        net::{
            ClientPlatform, GameProfile, PlayerConfig,
            bedrock::{built_in_pack::built_in_pack, custom_items::KnownItems},
        },
        test_support::{bedrock_client, bedrock_packets},
    };
    use puffkin_command::{snbt::SnbtParser, string_reader::StringReader};
    use puffkin_data::{Block, custom_item, dimension::Dimension, entity::EntityType, item::Item};
    use puffkin_protocol::{bedrock::client::PrimitiveShape, codec::var_long::VarLong};

    #[tokio::test]
    async fn legacy_displays_migrate_and_preserve_light_channels()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let world = crate::test_support::world(&folder);
        let at = |kind| Entity::new(world.clone(), Vector3::new(0.0, 64.0, 0.0), kind);
        let block = BlockDisplayEntity::new(at(&EntityType::BLOCK_DISPLAY));
        let mut old = NbtCompound::new();
        old.put_int(
            "block_state",
            i32::from(Block::STONE.default_state.id.as_u16()),
        );
        let mut brightness = NbtCompound::new();
        brightness.put_int("block", 12);
        brightness.put_int("sky", 3);
        old.put_compound("brightness", brightness);
        block.read_custom_nbt(&old);
        assert_eq!(block.display.get_brightness(), (12 << 4) | (3 << 20));
        let mut saved = NbtCompound::new();
        block.write_custom_nbt(&mut saved);
        assert_eq!(saved.get_string("block_state"), Some("minecraft:stone"));

        old.put_compound("brightness", NbtCompound::new());
        block.read_custom_nbt(&old);
        assert_eq!(block.display.get_brightness(), -1);

        let text = TextDisplayEntity::new(at(&EntityType::TEXT_DISPLAY));
        let mut input = NbtCompound::new();
        let literal = r#"{"text":"Hello"}"#;
        input.put_string("text", literal.to_owned());
        text.read_custom_nbt(&input);
        text.write_custom_nbt(&mut saved);
        assert_eq!(saved.get_string("text"), Some(literal));
        input.put_int("start_interpolation", 0);
        text.read_custom_nbt(&input);
        text.write_custom_nbt(&mut saved);
        assert_eq!(saved.get_string("text"), Some("Hello"));
        world.level.shutdown().await;
        Ok(())
    }

    #[tokio::test]
    async fn changed_data_reaches_clients_and_missing_data_is_reset()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let world = crate::test_support::world(&folder);
        let position = Vector3::new(0.0, 64.0, 0.0);
        let text = TextDisplayEntity::new(Entity::new(
            world.clone(),
            position,
            &EntityType::TEXT_DISPLAY,
        ));
        let mut fresh = NbtCompound::new();
        text.write_custom_nbt(&mut fresh);

        let mut nbt = transformation(
            "{translation:[0f,0f,0f],left_rotation:[0f,0f,0f,1f],scale:[2f,3f,4f],right_rotation:[0f,0f,0f,1f]}",
        );
        nbt.put_int("line_width", 50);
        text.get_entity().synched_data.clear_dirty();
        text.read_custom_nbt(&nbt);
        assert!(text.get_entity().synched_data.is_dirty());
        let scale = *text
            .display
            .scale
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(scale, Vector3::new(2.0, 3.0, 4.0));

        text.read_custom_nbt(&NbtCompound::new());
        let mut reset = NbtCompound::new();
        text.write_custom_nbt(&mut reset);
        assert_eq!(reset, fresh);
        world.level.shutdown().await;
        Ok(())
    }

    fn transformation(snbt: &str) -> NbtCompound {
        let snbt = format!("{{transformation:{snbt}}}");
        let tag = SnbtParser::parse_for_commands(&mut StringReader::new(snbt.as_str())).unwrap();
        tag.extract_compound().unwrap().clone()
    }

    /// The expected values are what `ValueInput.read` with `Transformation.EXTENDED_CODEC` returns
    /// in Minecraft 26.4.1.
    #[tokio::test]
    async fn transformation_forms_match_vanilla() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let world = crate::test_support::world(&folder);
        let display = DisplayEntity::new(Entity::new(
            world.clone(),
            Vector3::new(0.0, 64.0, 0.0),
            &EntityType::BLOCK_DISPLAY,
        ));
        let none = [0.0, 0.0, 0.0, 1.0];
        let identity = ([0.0; 3], none, [1.0; 3], none);
        let moved = |left, right| ([1.0, 2.0, 3.0], left, [2.0, 3.0, 4.0], right);
        let fields = "translation:[1f,2f,3f],scale:[2f,3f,4f]";
        for (snbt, expected) in [
            (
                format!("{{{fields},left_rotation:{{angle:4,axis:[1d,2,3b]}},right_rotation:{{angle:-7f,axis:[0f,0f,1f]}}}}"),
                moved(
                    [0.909_297_4, 1.818_594_8, 2.727_892_2, -0.416_146_9],
                    [0.0, 0.0, 0.350_783_05, -0.936_456_74],
                ),
            ),
            (
                format!("{{{fields},left_rotation:[1f,2f,3f,4f],right_rotation:[0,0,0,2]}}"),
                moved(
                    [0.182_574_18, 0.365_148_37, 0.547_722_6, 0.730_296_73],
                    none,
                ),
            ),
            (
                "[2f,0f,0f,5f,0f,3f,0f,6f,0f,0f,4f,7f,0f,0f,0f,1f]".to_owned(),
                ([5.0, 6.0, 7.0], none, [2.0, 3.0, 4.0], none),
            ),
            // Too long lists are cut off and other tags skipped.
            (
                "{translation:[1f,\"a\",2f,3f],scale:[2f,3f,4f,5f],left_rotation:[0f,0f,0f,1f,7f],right_rotation:[I;0,0,0,1]}".to_owned(),
                moved(none, none),
            ),
            (format!("{{{fields},left_rotation:[0f,0f,0f,1f]}}"), identity),
            (
                format!("{{{fields},left_rotation:{{angle:1f}},right_rotation:[0f,0f,0f,1f]}}"),
                identity,
            ),
            (
                format!("{{{fields},left_rotation:[0f,0f,1f],right_rotation:[0f,0f,0f,1f]}}"),
                identity,
            ),
            ("[2f,0f,0f,5f,0f,3f,0f,6f,0f,0f,4f,7f,0f,0f,0f]".to_owned(), identity),
        ] {
            display.read_display_nbt(&transformation(&snbt));
            let (translation, scale) = (display.get_translation(), display.get_scale());
            let read = (
                [translation.x, translation.y, translation.z],
                display.get_left_rotation(),
                [scale.x, scale.y, scale.z],
                display.get_right_rotation(),
            );
            assert_eq!(read, expected, "{snbt}");

            let mut saved = NbtCompound::new();
            display.write_display_nbt(&mut saved);
            assert!(!format!("{saved:?}").contains("-0.0"), "{saved:?}");
        }
        world.level.shutdown().await;
        Ok(())
    }

    fn bedrock_player(
        client: &Arc<BedrockClient>,
        world: &Arc<crate::world::World>,
    ) -> Arc<Player> {
        Arc::new(Player::new(
            Arc::new(ClientPlatform::Bedrock(client.clone())),
            GameProfile {
                id: uuid::Uuid::new_v4(),
                name: "Viewer".into(),
                properties: arc_swap::ArcSwap::default(),
                profile_actions: None,
            },
            PlayerConfig::default(),
            world,
            puffkin_util::GameMode::Survival,
        ))
    }

    fn spawns(packets: &[bytes::Bytes], actor: &str) -> bool {
        let is_actor = |part: &[u8]| part == actor.as_bytes();
        packets
            .iter()
            .any(|packet| packet.windows(actor.len()).any(is_actor))
    }

    #[tokio::test]
    async fn bedrock_players_only_get_what_changed() -> Result<(), Box<dyn std::error::Error>> {
        const ACTOR_DATA: u8 = 39;
        const EQUIPMENT: u8 = 31;

        let folder = tempfile::tempdir()?;
        let server = crate::test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let client = bedrock_client(&server).await?;
        let player = bedrock_player(&client, &world);
        let block = BlockDisplayEntity::new(Entity::new(
            world.clone(),
            Vector3::new(0.0, 64.0, 0.0),
            &EntityType::BLOCK_DISPLAY,
        ));
        block.set_block_state(Block::STONE.default_state.id.as_u16().into());
        let tracked = TrackedEntity::new(block.clone(), 160, 3, false);
        tracked.add_pairing(&player);
        let spawned = bedrock_packets(&client).await;
        assert!(spawns(&spawned, DisplayEntity::BEDROCK_IDENTIFIER));
        assert!(spawned.iter().any(|packet| packet[0] == EQUIPMENT));
        tracked.send_changes(&world);

        let sent = async || {
            bedrock_packets(&client).await;
            tracked.send_changes(&world);
            let packets = bedrock_packets(&client).await;
            let packets = packets.iter().map(|packet| (packet[0], packet.len()));
            packets.collect::<Vec<_>>()
        };
        assert_eq!(sent().await, []);
        // The id of the packet and actor, no data, and two numbers: the scale and the counter
        block.display.set_scale(Vector3::new(1.0, 2.0, 1.0));
        let changes = sent().await;
        assert!(matches!(changes[..], [(ACTOR_DATA, 5..20)]), "{changes:?}");
        block.set_block_state(Block::DIRT.default_state.id.as_u16().into());
        let changes = sent().await;
        assert!(
            matches!(changes[..], [(EQUIPMENT, _), (ACTOR_DATA, 5..15)]),
            "{changes:?}"
        );
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test]
    async fn bedrock_players_get_custom_items_or_their_base()
    -> Result<(), Box<dyn std::error::Error>> {
        const EQUIPMENT: u8 = 31;

        let folder = tempfile::tempdir()?;
        let server = crate::test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let picture = Some(Box::from(&b"png"[..]));
        let ruby = custom_item::add("display_test:ruby", &Item::EMERALD, Vec::new(), picture)?;
        let knows_it = bedrock_client(&server).await?;
        knows_it.built_in_pack.store(built_in_pack());
        let was_there_before = bedrock_client(&server).await?;

        let entity = Entity::new(
            world.clone(),
            Vector3::new(0.0, 64.0, 0.0),
            &EntityType::ITEM_DISPLAY,
        );
        let item = ItemDisplayEntity::new(entity);
        item.set_item(ItemStack::new(1, ruby));
        let tracked = TrackedEntity::new(item.clone(), 160, 3, false);
        let clients = [&knows_it, &was_there_before];
        let players = clients.map(|client| bedrock_player(client, &world));
        for player in &players {
            tracked.add_pairing(player);
        }
        let shown = async |client: &Arc<BedrockClient>| {
            let packets = bedrock_packets(client).await;
            let packet = packets
                .iter()
                .find(|packet| packet[0] == EQUIPMENT)
                .unwrap();
            // The id of the item is after those of the packet and the actor
            let actor = packet[1..]
                .iter()
                .position(|byte| byte & 0x80 == 0)
                .unwrap();
            i16::from_le_bytes([packet[actor + 2], packet[actor + 3]])
        };
        let ruby_id = knows_it.known_items().name(ruby).unwrap().id;
        let id_of = |item| KnownItems::default().name(item).unwrap().id;
        assert_eq!(shown(&knows_it).await, ruby_id);
        assert_eq!(shown(&was_there_before).await, id_of(&Item::EMERALD));

        // And the same for changes, which all of them get
        for (stack, seen, seen_before) in [
            (&Item::STICK, id_of(&Item::STICK), id_of(&Item::STICK)),
            (ruby, ruby_id, id_of(&Item::EMERALD)),
        ] {
            item.set_item(ItemStack::new(1, stack));
            tracked.send_changes(&world);
            assert_eq!(shown(&knows_it).await, seen);
            assert_eq!(shown(&was_there_before).await, seen_before);
        }
        server.shutdown().await;
        Ok(())
    }

    /// Bedrock can't fade between two shapes, so each step of `interpolation_duration` is sent.
    #[tokio::test]
    async fn bedrock_players_see_every_step_of_a_text() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = crate::test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let client = bedrock_client(&server).await?;
        let player = bedrock_player(&client, &world);
        let position = Vector3::new(0.0, 64.0, 0.0);
        let text = TextDisplayEntity::new(Entity::new(
            world.clone(),
            position,
            &EntityType::TEXT_DISPLAY,
        ));
        text.set_text(TextComponent::text("Hi"));
        let id = text.get_entity().entity_id;
        let tracked = TrackedEntity::new(text.clone(), 160, 3, false);
        tracked.add_pairing(&player);
        let spawned = bedrock_packets(&client).await;
        assert!(spawns(&spawned, "minecraft:armor_stand"));

        let shown = |frame: &Frame| {
            let shape = frame.shape(id, "en_us");
            (shape.scale, shape.attached_to)
        };
        let java_scale = |scale: f32| Some(scale * 0.25 / 0.266_071_43);
        let mut scales = Vec::new();
        for tick in 0..7 {
            if tick == 1 {
                text.display.set_scale(Vector3::new(3.0, 3.0, 3.0));
                text.display.set_interpolation_duration(4);
                text.display.set_interpolation_start_delta_ticks(0);
            }
            bedrock_packets(&client).await;
            tracked.send_changes(&world);
            let shapes = bedrock_packets(&client)
                .await
                .iter()
                .filter(|packet| packet.starts_with(&[0xC8, 0x02]))
                .count();
            let bedrock = text.bedrock.lock().unwrap();
            let (scale, attached_to) = shown(&bedrock.as_ref().unwrap().1);
            assert_eq!(attached_to, Some(VarLong(id.into())));
            scales.push((shapes, scale));
        }
        let expected = [
            (1, 1.0),
            (0, 1.0),
            (1, 1.5),
            (1, 2.0),
            (1, 2.5),
            (1, 3.0),
            (0, 3.0),
        ];
        for ((shapes, scale), (expected_shapes, expected)) in scales.into_iter().zip(expected) {
            assert_eq!(shapes, expected_shapes);
            let error = scale.unwrap() - java_scale(expected).unwrap();
            assert!(error.abs() < 1.0e-5, "{scale:?} instead of {expected}");
        }

        // Without a new start, vanilla is already at the end
        text.display.set_scale(Vector3::new(1.0, 1.0, 1.0));
        tracked.send_changes(&world);
        let (scale, _) = shown(&text.bedrock.lock().unwrap().as_ref().unwrap().1);
        assert!((scale.unwrap() - java_scale(1.0).unwrap()).abs() < 1.0e-5);

        let vehicle: Arc<dyn EntityBase> = BlockDisplayEntity::new(Entity::new(
            world.clone(),
            position,
            &EntityType::BLOCK_DISPLAY,
        ));
        vehicle
            .get_entity()
            .add_passenger(vehicle.clone(), text.clone());
        tracked.send_changes(&world);
        let (_, attached_to) = shown(&text.bedrock.lock().unwrap().as_ref().unwrap().1);
        let vehicle_id = vehicle.get_entity().entity_id;
        assert_eq!(attached_to, Some(VarLong(vehicle_id.into())));
        assert!(vehicle.get_entity().bedrock_actor_links().is_empty());

        bedrock_packets(&client).await;
        tracked.remove_player(&player);
        let removal = client.serialize_packet(&CPrimitiveShapes {
            shapes: vec![PrimitiveShape::removal(id as u64)],
        })?;
        assert!(bedrock_packets(&client).await.contains(&removal));
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test]
    async fn a_shown_text_is_on_its_entity_with_the_words_for_each_bedrock_player()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = crate::test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let clients = [
            bedrock_client(&server).await?,
            bedrock_client(&server).await?,
        ];
        let players = clients.each_ref().map(|client| {
            let player = bedrock_player(client, &world);
            client.player.store(Arc::new(Some(player.clone())));
            player
        });
        let position = Vector3::new(0.0, 64.0, 0.0);
        let entity = |entity_type| Entity::new(world.clone(), position, entity_type);
        let vehicle: Arc<dyn EntityBase> = MannequinEntity::new(entity(&EntityType::MANNEQUIN));
        let text = TextDisplayEntity::new(entity(&EntityType::TEXT_DISPLAY));
        text.set_text(TextComponent::text("Everyone"));
        let rider: Arc<dyn EntityBase> = text.clone();
        world.show_entity(&vehicle);
        world.show_entity(&rider);
        assert!(world.show_riding(&rider, &vehicle));

        // One gets the words before the text and one after it
        let own = |words: &str| Some(TextComponent::text(words.to_owned()));
        players[0].set_entity_text(rider.as_ref(), EntityText::Display, own("First"));
        let id = text.get_entity().entity_id;
        let tracked = (world.entity_tracker.get_tracked_entity(id)).ok_or("Not tracked")?;
        let shown = async |player: usize| {
            let packets = bedrock_packets(&clients[player]).await;
            ["Everyone", "First", "Second"].map(|words| spawns(&packets, words))
        };
        for (player, expected) in [(0, [false, true, false]), (1, [true, false, false])] {
            shown(player).await;
            tracked.add_pairing(&players[player]);
            assert_eq!(shown(player).await, expected);
        }
        players[1].set_entity_text(rider.as_ref(), EntityText::Display, own("Second"));
        assert_eq!(shown(1).await, [false, false, true]);
        assert_eq!(shown(0).await, [false; 3]);
        text.display.set_view_range(2.0);
        tracked.send_changes(&world);
        assert_eq!(shown(0).await, [false, true, false]);
        assert_eq!(shown(1).await, [false, false, true]);
        players[1].set_entity_text(rider.as_ref(), EntityText::Display, None);
        assert_eq!(shown(1).await, [true, false, false]);

        let height = f64::from(vehicle.get_entity().height());
        let frame = text.bedrock_frame(&Animation::new(&text));
        let shape = frame.shape(id, "en_us");
        let vehicle_id = vehicle.get_entity().entity_id;
        assert_eq!(shape.attached_to, Some(VarLong(vehicle_id.into())));
        assert!(f64::from(shape.location.ok_or("Nowhere")?.y) > height);
        assert_eq!(rider.get_entity().pos.load().y, position.y + height);
        server.shutdown().await;
        Ok(())
    }

    /// `fixed` turns with the entity's yaw and pitch, `horizontal` with its yaw and
    /// `vertical` with its pitch, so clients need the rotation from the data.
    #[tokio::test]
    async fn a_rotation_from_changed_data_is_still_sent() -> Result<(), Box<dyn std::error::Error>>
    {
        let folder = tempfile::tempdir()?;
        let world = crate::test_support::world(&folder);
        let text: Arc<dyn EntityBase> = TextDisplayEntity::new(Entity::new(
            world.clone(),
            Vector3::new(0.0, 64.0, 0.0),
            &EntityType::TEXT_DISPLAY,
        ));
        let tracked = TrackedEntity::new(text.clone(), 160, 3, false);
        let base = text.get_entity();
        let sent = || {
            (
                base.last_sent_yaw.load(Ordering::Relaxed),
                base.last_sent_pitch.load(Ordering::Relaxed),
                base.last_sent_head_yaw.load(Ordering::Relaxed),
            )
        };

        // Vanilla's `Vec2.CODEC` takes any number.
        let mut nbt = NbtCompound::new();
        nbt.put_list("Rotation", vec![NbtTag::Int(90), NbtTag::Double(45.0)]);
        text.read_nbt_non_mut(&nbt);
        assert_eq!((base.yaw.load(), base.pitch.load()), (90.0, 45.0));
        assert_eq!(sent(), (0, 0, 0));
        tracked.send_changes(&world);
        assert_eq!(sent(), (64, 32, 64));
        world.level.shutdown().await;
        Ok(())
    }

    #[tokio::test]
    async fn a_sprite_text_survives_saving() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let world = crate::test_support::world(&folder);
        let text = TextDisplayEntity::new(Entity::new(
            world.clone(),
            Vector3::new(0.0, 64.0, 0.0),
            &EntityType::TEXT_DISPLAY,
        ));
        let mut sprite = NbtCompound::new();
        sprite.put_string("object", "atlas".to_owned());
        sprite.put_string("atlas", "minecraft:items".to_owned());
        sprite.put_string("sprite", "item/apple".to_owned());
        let mut nbt = NbtCompound::new();
        nbt.put_compound("text", sprite);
        nbt.put_string("billboard", "vertical".to_owned());
        text.read_custom_nbt(&nbt);
        let mut saved = NbtCompound::new();
        text.write_custom_nbt(&mut saved);
        let saved_text = saved.get_compound("text").ok_or("The sprite is lost")?;
        assert_eq!(saved_text.get_string("atlas"), Some("minecraft:items"));
        assert_eq!(
            saved_text.get_string("sprite"),
            Some("minecraft:item/apple")
        );
        assert_eq!(saved.get_string("billboard"), Some("vertical"));
        world.level.shutdown().await;
        Ok(())
    }
}
