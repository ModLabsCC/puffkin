//! Block and item displays on Bedrock, which has none.
//!
//! They are an actor of our own that holds the block or item. `assets/bedrock/puffkin_pack` has its
//! bones and moves them from the properties below, so that a smooth turn needs no packets.

use std::sync::{Mutex, PoisonError};

use bytes::Bytes;
use puffkin_data::{
    BlockId, BlockStateId,
    block_properties::{AttachFace, HorizontalFacing},
    item::Item,
    item_pose::{Held, ItemLook},
    item_stack::ItemStack,
    tag::{self, Taggable},
};
use puffkin_nbt::compound::NbtCompound;
use puffkin_protocol::{
    bedrock::{
        client::{
            CMobEquipment,
            set_actor_data::{
                ActorProperty, CActorPropertySchema, CSetActorData, MetadataValue,
                PropertySyncData, SyncedActorDataList, entity_data_key,
            },
        },
        network_item::{NetworkItemDescriptor, NetworkItemStackDescriptor},
    },
    codec::{var_int::VarInt, var_uint::VarUInt, var_ulong::VarULong},
};
use puffkin_util::math::{
    quaternion::Quaternion, transformation::Transformation, vector3::Vector3,
};

use super::{DisplayEntity, text_shape::VIEW_RANGE_BLOCKS};
use crate::{
    block::common::button::ButtonLikeProperties,
    net::bedrock::{BedrockClient, custom_items::KnownItems},
    world::entity_tracker::TrackedEntity,
};

/// How large a hand shows a block.
const HELD_BLOCK_SCALE: f64 = 0.375;
/// `held_item_scale` of the actor in the pack, which shows blocks in their real size.
const HELD_ITEM_SCALE: f64 = 1.0 / HELD_BLOCK_SCALE;
/// Models count in pixels.
const PIXELS: f64 = 16.0;

const X: Vector3<f32> = Vector3::new(1.0, 0.0, 0.0);
const Y: Vector3<f32> = Vector3::new(0.0, 1.0, 0.0);
const Z: Vector3<f32> = Vector3::new(0.0, 0.0, 1.0);

pub(super) const FLOATS: [&str; 23] = [
    "puffkin:translation_x",
    "puffkin:translation_y",
    "puffkin:translation_z",
    "puffkin:left_x",
    "puffkin:left_y",
    "puffkin:left_z",
    "puffkin:left_w",
    "puffkin:scale_x",
    "puffkin:scale_y",
    "puffkin:scale_z",
    "puffkin:right_x",
    "puffkin:right_y",
    "puffkin:right_z",
    "puffkin:right_w",
    "puffkin:pose_x",
    "puffkin:pose_y",
    "puffkin:pose_z",
    "puffkin:pose_angle_x",
    "puffkin:pose_angle_y",
    "puffkin:pose_angle_z",
    "puffkin:pose_scale",
    "puffkin:yaw",
    "puffkin:pitch",
];
/// The range that the client keeps the numbers in, far beyond what it can show.
const FLOAT_LIMIT: f32 = 1_000_000.0;

pub(super) const INTS: [&str; 7] = [
    "puffkin:billboard",
    "puffkin:interpolation_duration",
    "puffkin:interpolation_delay",
    "puffkin:interpolation_starts",
    "puffkin:changes",
    "puffkin:teleport_duration",
    "puffkin:view_range",
];
const INT_LIMIT: i32 = 1_000_000;

impl DisplayEntity {
    pub(crate) const BEDROCK_IDENTIFIER: &str = "puffkin:display";

    /// What the client needs to know about the actor before it can see one.
    pub(crate) fn property_schema() -> CActorPropertySchema {
        let floats = FLOATS.map(|name| ActorProperty::float(name, -FLOAT_LIMIT, FLOAT_LIMIT));
        let ints = INTS.map(|name| ActorProperty::int(name, -INT_LIMIT, INT_LIMIT));
        CActorPropertySchema {
            actor: Self::BEDROCK_IDENTIFIER,
            properties: floats.into_iter().chain(ints).collect(),
        }
    }
}

/// A turn, a scale for all axes and a move, in this order from right to left.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pose {
    translation: Vector3<f64>,
    rotation: Quaternion,
    scale: f64,
}

impl Pose {
    const IDENTITY: Self = Self {
        translation: Vector3::new(0.0, 0.0, 0.0),
        rotation: Quaternion::IDENTITY,
        scale: 1.0,
    };

    fn translate(self, x: f64, y: f64, z: f64) -> Self {
        Self {
            translation: self.apply(Vector3::new(x, y, z)),
            ..self
        }
    }

    fn rotate(self, degrees: f32, axis: Vector3<f32>) -> Self {
        Self {
            rotation: self.rotation * Quaternion::from_axis_angle(degrees.to_radians(), axis),
            ..self
        }
    }

    fn scale(self, scale: f64) -> Self {
        Self {
            scale: self.scale * scale,
            ..self
        }
    }

    fn then(&self, inner: &Self) -> Self {
        Self {
            translation: self.apply(inner.translation),
            rotation: self.rotation * inner.rotation,
            scale: self.scale * inner.scale,
        }
    }

    fn apply(&self, point: Vector3<f64>) -> Vector3<f64> {
        self.translation + self.rotation.transform(point) * self.scale
    }

    fn inverse(&self) -> Self {
        let rotation = self.rotation.conjugate();
        let scale = self.scale.recip();
        Self {
            translation: rotation.transform(self.translation) * -scale,
            rotation,
            scale,
        }
    }
}

/// Where a hand holds things, around the centre of the block or item. The bones of the actor look
/// to the north with the x axis to the west, like all of Bedrock.
fn held_pose(held: Held) -> Pose {
    let hand = Pose::IDENTITY.rotate(180.0, X);
    match held {
        Held::Block => hand
            .translate(0.0, 0.1875, -0.3125)
            .rotate(20.0, X)
            .rotate(45.0, Y)
            .rotate(180.0, Z)
            .scale(HELD_BLOCK_SCALE * HELD_ITEM_SCALE),
        Held::Flat => {
            let hand = hand
                .translate(0.25, 0.1875, -0.1875)
                .scale(0.375 * HELD_ITEM_SCALE)
                .rotate(60.0, Z)
                .rotate(-90.0, X)
                .rotate(20.0, Z);
            hand.then(&picture_pose(1.0))
        }
        // It is mirrored, and so is the picture, which puts the turned one on its other side
        Held::Tool => {
            let hand = hand
                .translate(0.0, 0.1875, 0.0)
                .scale(0.625 * HELD_ITEM_SCALE)
                .rotate(180.0, Y)
                .rotate(-100.0, X)
                .rotate(45.0, Y);
            hand.then(&picture_pose(-1.0)).rotate(180.0, Z)
        }
    }
}

/// How a hand turns every picture.
fn picture_pose(side: f64) -> Pose {
    Pose::IDENTITY
        .translate(0.0, -0.3 * side, 0.0)
        .scale(1.5)
        .rotate(50.0, Y)
        .rotate(335.0, Z)
        .translate(-0.9375 * side, -0.0625 * side, 0.0)
        .translate(0.5 * side, 0.5 * side, -0.031_25 * side)
        .rotate(180.0, Y)
}

/// The angles of a bone, in degrees, that turn it like `rotation`.
fn bone_angles(rotation: Quaternion) -> [f64; 3] {
    let [x, y, z] = [X, Y, Z].map(|axis| rotation.transform(axis.to_f64()));
    let roll = x.y.atan2(x.x);
    let (sin, cos) = roll.sin_cos();
    let yaw = (-x.z).atan2(x.x.hypot(x.y));
    let pitch = (sin * z.x - cos * z.y).atan2(cos * y.y - sin * y.x);
    [pitch, -yaw, -roll].map(f64::to_degrees)
}

/// What a display shows.
#[derive(Clone)]
pub(super) enum Shown {
    Block(BlockStateId),
    Item {
        stack: ItemStack,
        /// Vanilla `ItemDisplayContext`.
        context: u8,
    },
}

impl PartialEq for Shown {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Block(state), Self::Block(other)) => state == other,
            (
                Self::Item { stack, context },
                Self::Item {
                    stack: other,
                    context: other_context,
                },
            ) => context == other_context && stack.are_equal(other),
            _ => false,
        }
    }
}

impl Shown {
    fn pose(&self) -> Pose {
        let (java, held) = match self {
            Self::Block(state) => {
                let block = state.to_block();
                let held = (block.item_id != 0)
                    .then(|| Item::from_id(block.item_id))
                    .flatten()
                    .map_or(Held::Block, |item| ItemLook::of(item).held);
                let centre = Pose::IDENTITY.translate(0.5, 0.5, 0.5);
                let is_sideways = is_sideways_button(*state);
                (centre.rotate(if is_sideways { 90.0 } else { 0.0 }, Y), held)
            }
            Self::Item { stack, context } => {
                let look = ItemLook::of(stack.get_item());
                let pose = look.pose(*context);
                let [x, y, z] = pose.translation.map(f64::from);
                let [x_angle, y_angle, z_angle] = pose.rotation;
                // Only spears have another scale for one of the axes, that of their thickness
                let java = Pose::IDENTITY
                    .rotate(180.0, Y)
                    .translate(x, y, z)
                    .rotate(x_angle, X)
                    .rotate(y_angle, Y)
                    .rotate(z_angle, Z)
                    .scale(pose.scale[0].into());
                (java, look.held)
            }
        };
        java.then(&held_pose(held).inverse())
    }

    fn equipment(&self, display: &DisplayEntity, known_items: KnownItems) -> CMobEquipment {
        CMobEquipment {
            target_runtime_id: (display.entity.entity_id as u64).into(),
            item: self.item(known_items),
            slot: 0,
            selected_slot: 0,
            container_id: 0,
        }
    }

    fn item(&self, known_items: KnownItems) -> NetworkItemStackDescriptor {
        match self {
            Self::Block(state) if is_invisible(state.to_block_id()) => {
                NetworkItemStackDescriptor::default()
            }
            Self::Block(state) => NetworkItemDescriptor {
                id: VarInt(known_items.blocks.item_id(*state).into()),
                stack_size: 1,
                block_runtime_id: VarInt(known_items.blocks.network_id(*state).cast_signed()),
                ..NetworkItemDescriptor::default()
            }
            .into(),
            Self::Item { stack, .. } => {
                let mut item = known_items.without_packs().stack(stack);
                if item.block_runtime_id.0 != 0
                    && let Some(state) = ItemLook::block_state(stack.get_item())
                {
                    item.block_runtime_id = VarUInt(known_items.blocks.network_id(state));
                }
                item
            }
        }
    }
}

/// Whether the model of the block has nothing but particles.
const fn is_invisible(block: BlockId) -> bool {
    matches!(
        block,
        BlockId::AIR
            | BlockId::CAVE_AIR
            | BlockId::VOID_AIR
            | BlockId::BARRIER
            | BlockId::BUBBLE_COLUMN
            | BlockId::LAVA
            | BlockId::LIGHT
            | BlockId::MOVING_PISTON
            | BlockId::STRUCTURE_VOID
            | BlockId::WATER
    )
}

/// Buttons on the floor and ceiling only have one direction on Bedrock, that of north and south.
fn is_sideways_button(state: BlockStateId) -> bool {
    if !state.to_block().has_tag(&tag::Block::MINECRAFT_BUTTONS) {
        return false;
    }
    let button = ButtonLikeProperties::from_state_id(state);
    button.face != AttachFace::Wall
        && matches!(
            button.facing,
            HorizontalFacing::East | HorizontalFacing::West
        )
}

/// What makes vanilla's client start from what it shows, `Display.RENDER_STATE_IDS`.
#[derive(Clone, PartialEq)]
struct RenderState {
    shown: Shown,
    transformation: Transformation,
    billboard: u8,
    brightness: i32,
    shadow: [f32; 2],
}

impl RenderState {
    fn of(display: &DisplayEntity, shown: Shown) -> Self {
        Self {
            shown,
            transformation: display.transformation(),
            billboard: display.get_billboard(),
            brightness: display.get_brightness(),
            shadow: [display.get_shadow_radius(), display.get_shadow_strength()],
        }
    }
}

/// What Bedrock players know about a display.
struct Actor {
    state: RenderState,
    changes: u32,
    pose: [f64; 7],
    floats: [f32; FLOATS.len()],
    ints: [i32; INTS.len()],
}

impl Actor {
    fn new(display: &DisplayEntity, shown: Shown) -> Self {
        let mut actor = Self {
            pose: pose_values(&shown),
            state: RenderState::of(display, shown),
            changes: 0,
            floats: [0.0; FLOATS.len()],
            ints: [0; INTS.len()],
        };
        actor.set_values(display);
        actor
    }

    fn set_values(&mut self, display: &DisplayEntity) {
        let place = display.place();
        let Transformation {
            translation,
            left_rotation: left,
            scale,
            right_rotation: right,
        } = self.state.transformation.with_unit_rotations();
        let [x, y, z, x_angle, y_angle, z_angle, pose_scale] = self.pose.map(|value| value as f32);
        #[rustfmt::skip]
        let floats = [
            translation.x, translation.y, translation.z,
            left.x, left.y, left.z, left.w,
            scale.x, scale.y, scale.z,
            right.x, right.y, right.z, right.w,
            x, y, z,
            x_angle, y_angle, z_angle,
            pose_scale,
            place.yaw, place.pitch,
        ];
        self.floats = floats.map(|value| {
            if value.is_nan() {
                0.0
            } else {
                value.clamp(-FLOAT_LIMIT, FLOAT_LIMIT)
            }
        });
        let teleport_duration = if display.entity.has_vehicle() {
            0
        } else {
            display.get_teleport_duration()
        };
        let count = |count: u32| (count % INT_LIMIT as u32) as i32;
        self.ints = [
            self.state.billboard.into(),
            display.get_interpolation_duration(),
            display.get_interpolation_start_delta_ticks(),
            count(display.interpolation_starts()),
            count(self.changes),
            teleport_duration,
            (display.get_view_range() * VIEW_RANGE_BLOCKS).ceil() as i32,
        ]
        .map(|value| value.clamp(-INT_LIMIT, INT_LIMIT));
    }

    /// Returns the properties that changed, and whether what it shows did.
    fn update(&mut self, display: &DisplayEntity, shown: Shown) -> (PropertySyncData, bool) {
        let (floats, ints) = (self.floats, self.ints);
        let state = RenderState::of(display, shown);
        let shows_other = state.shown != self.state.shown;
        if state != self.state {
            self.changes = self.changes.wrapping_add(1);
            if shows_other {
                self.pose = pose_values(&state.shown);
            }
            self.state = state;
        }
        self.set_values(display);
        let mut changed = self.properties();
        changed
            .float_entries_list
            .retain(|index, value| floats[*index as usize].to_bits() != value.to_bits());
        changed
            .int_entries_list
            .retain(|index, value| ints[*index as usize - FLOATS.len()] != *value);
        (changed, shows_other)
    }

    fn properties(&self) -> PropertySyncData {
        PropertySyncData {
            float_entries_list: (0..).zip(self.floats).collect(),
            int_entries_list: (FLOATS.len() as u32..).zip(self.ints).collect(),
        }
    }
}

fn pose_values(shown: &Shown) -> [f64; 7] {
    let pose = shown.pose();
    let Vector3 { x, y, z } = pose.translation * PIXELS;
    let [x_angle, y_angle, z_angle] = bone_angles(pose.rotation);
    [x, y, -z, x_angle, y_angle, z_angle, pose.scale]
}

/// The actor of a display while Bedrock players see it.
#[derive(Default)]
pub(super) struct BedrockActor(Mutex<Option<Actor>>);

impl BedrockActor {
    pub fn properties(&self, display: &DisplayEntity, shown: Shown) -> PropertySyncData {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map_or_else(
                || Actor::new(display, shown).properties(),
                Actor::properties,
            )
    }

    pub fn spawn_metadata() -> SyncedActorDataList {
        let mut metadata = SyncedActorDataList::new();
        metadata.set(
            entity_data_key::HIT_BOX,
            MetadataValue::CompoundTag(NbtCompound::new()),
        );
        metadata
    }

    pub fn send_equipment(
        &self,
        display: &DisplayEntity,
        shown: Shown,
        client: &BedrockClient,
        send: &mut dyn FnMut(Bytes),
    ) {
        let actor = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let shown = actor
            .as_ref()
            .map_or(shown, |actor| actor.state.shown.clone());
        drop(actor);
        let equipment = shown.equipment(display, client.known_items());
        if let Ok(data) = client.serialize_packet(&equipment) {
            send(data);
        }
    }

    pub fn send_changes(
        &self,
        display: &DisplayEntity,
        shown: impl FnOnce() -> Shown,
        tracked: &TrackedEntity,
    ) {
        let mut actor = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if !tracked.has_bedrock_watchers() {
            *actor = None;
            return;
        }
        let (properties, new_look) = if let Some(actor) = &mut *actor {
            let (properties, shows_other) = actor.update(display, shown());
            (properties, shows_other.then(|| actor.state.shown.clone()))
        } else {
            let actor = actor.insert(Actor::new(display, shown()));
            (actor.properties(), Some(actor.state.shown.clone()))
        };
        drop(actor);
        if let Some(shown) = new_look {
            tracked.send_items_to_tracking_players_bedrock(|known_items| {
                shown.equipment(display, known_items)
            });
        }
        let world = display.entity.world.load();
        if !properties.is_empty() {
            let packet = CSetActorData {
                target_runtime_id: VarULong(display.entity.entity_id as u64),
                actor_data: SyncedActorDataList::new(),
                synced_properties: properties,
                tick: VarULong(0),
            };
            tracked.send_to_tracking_players_bedrock(&packet, &world);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, HashMap};

    use puffkin_data::{Block, BlockState, entity::EntityType};
    use puffkin_util::translation::Locale;
    use rand::{RngExt, SeedableRng, rngs::StdRng};
    use serde_json::json;

    use super::{
        super::molang::{BedrockClient, Matrix},
        *,
    };
    use crate::{
        entity::Entity,
        net::bedrock::mapped_items::{self, MappedItems},
    };

    /// Issue #91: the corners of a block are off by less than this many blocks.
    const MAX_ERROR: f64 = 0.001;
    const STONE: Shown = Shown::Block(Block::STONE.default_state.id);
    const THIN: f64 = 1.0 / 32.0;

    fn still() -> Matrix {
        Matrix::scale(1.0, 1.0, 1.0)
    }

    fn turn(rotation: Quaternion) -> Matrix {
        Matrix {
            columns: [X, Y, Z].map(|axis| rotation.transform(axis.to_f64())),
            ..still()
        }
    }

    /// Vanilla `DisplayRenderer.submit` for a display with this yaw and pitch.
    fn java_display(yaw: f64, pitch: f64, transformation: Transformation) -> Matrix {
        let Transformation {
            translation,
            left_rotation,
            scale,
            right_rotation,
        } = transformation.with_unit_rotations();
        let (translation, scale) = (translation.to_f64(), scale.to_f64());
        Matrix::rotate_y(-yaw)
            .then(&Matrix::rotate_x(pitch))
            .then(&Matrix::translate(
                translation.x,
                translation.y,
                translation.z,
            ))
            .then(&turn(left_rotation))
            .then(&Matrix::scale(scale.x, scale.y, scale.z))
            .then(&turn(right_rotation))
    }

    /// How a hand holds things, like `held_pose`, but the way it is drawn.
    fn hand(held: Held) -> Matrix {
        let bone = Matrix::scale(1.0, -1.0, -1.0);
        let picture = Matrix::translate(0.0, -0.3, 0.0)
            .then(&Matrix::scale(1.5, 1.5, 1.5))
            .then(&Matrix::rotate_y(50.0))
            .then(&Matrix::rotate_z(335.0))
            .then(&Matrix::translate(-0.9375, -0.0625, 0.0))
            .then(&Matrix::translate(0.5, 0.5, -THIN))
            .then(&Matrix::rotate_y(180.0));
        match held {
            Held::Block => bone
                .then(&Matrix::translate(0.0, 0.1875, -0.3125))
                .then(&Matrix::rotate_x(20.0))
                .then(&Matrix::rotate_y(45.0))
                .then(&Matrix::scale(-1.0, -1.0, 1.0)),
            Held::Flat => bone
                .then(&Matrix::translate(0.25, 0.1875, -0.1875))
                .then(&Matrix::rotate_z(60.0))
                .then(&Matrix::rotate_x(-90.0))
                .then(&Matrix::rotate_z(20.0))
                .then(&picture),
            Held::Tool => {
                let scale = 0.625 / 0.375;
                bone.then(&Matrix::translate(0.0, 0.1875, 0.0))
                    .then(&Matrix::scale(scale, -scale, scale))
                    .then(&Matrix::rotate_x(-100.0))
                    .then(&Matrix::rotate_y(45.0))
                    .then(&picture)
            }
        }
    }

    /// The furthest that a corner is from its place on Java.
    fn error(java: &Matrix, bedrock: &Matrix, half_depth: f64, is_mirrored: bool) -> f64 {
        let mut error: f64 = 0.0;
        for corner in 0..8 {
            let half = |axis: u8| if corner >> axis & 1 == 0 { -0.5 } else { 0.5 };
            let depth = half(2) * 2.0 * half_depth;
            let shown = Vector3::new(half(0), half(1), if is_mirrored { -depth } else { depth });
            let expected = java.apply(Vector3::new(half(0), half(1), depth));
            error = error.max((bedrock.apply(shown) - expected).length());
        }
        error
    }

    struct Viewer {
        display: DisplayEntity,
        actor: Actor,
        client: BedrockClient,
        _folder: tempfile::TempDir,
    }

    impl Viewer {
        fn new() -> Self {
            let folder = tempfile::tempdir().unwrap();
            let world = crate::test_support::world(&folder);
            let entity = Entity::new(world, Vector3::default(), &EntityType::BLOCK_DISPLAY);
            let display = DisplayEntity::new(entity);
            let actor = Actor::new(&display, STONE);
            let mut client = BedrockClient::new();
            client.set_properties(&actor.properties());
            client.draw(1.0);
            Self {
                display,
                actor,
                client,
                _folder: folder,
            }
        }

        fn transform(&self, transformation: Transformation) {
            let rotation = |Quaternion { x, y, z, w }: Quaternion| [x, y, z, w];
            self.display.set_translation(transformation.translation);
            self.display.set_scale(transformation.scale);
            self.display
                .set_left_rotation(rotation(transformation.left_rotation));
            self.display
                .set_right_rotation(rotation(transformation.right_rotation));
        }

        fn update(&mut self, shown: Shown) {
            let (changed, _) = self.actor.update(&self.display, shown);
            self.client.set_properties(&changed);
        }

        /// How far the block is from its place on Java.
        fn block_error(&self, yaw: f64, pitch: f64, transformation: Transformation) -> f64 {
            let java =
                java_display(yaw, pitch, transformation).then(&Matrix::translate(0.5, 0.5, 0.5));
            let bedrock = self.client.bones().then(&hand(Held::Block));
            error(&java, &bedrock, 0.5, false)
        }

        fn check(&mut self, yaw: f32, pitch: f32, transformation: Transformation) {
            self.display.entity.yaw.store(yaw);
            self.display.entity.pitch.store(pitch);
            self.transform(transformation);
            self.update(STONE);
            // The first one starts the turn of the entity
            self.client.draw(1.0);
            self.client.draw(1.0);
            let error = self.block_error(yaw.into(), pitch.into(), transformation);
            assert!(
                error < MAX_ERROR,
                "{error} off for {yaw}, {pitch} and {transformation:?}"
            );
        }
    }

    const NONE: Transformation = Transformation {
        translation: Vector3::new(0.0, 0.0, 0.0),
        left_rotation: Quaternion::IDENTITY,
        scale: Vector3::new(1.0, 1.0, 1.0),
        right_rotation: Quaternion::IDENTITY,
    };

    fn random_transformation(random: &mut StdRng) -> Transformation {
        let mut values = |limit: f32| [0; 4].map(|_| random.random_range(-limit..limit));
        let [x, y, z, _] = values(8.0);
        let [scale_x, scale_y, scale_z, _] = values(4.0);
        let mut rotation = || {
            let [x, y, z, w] = values(1.0);
            Quaternion::new(x, y, z, w)
        };
        Transformation {
            translation: Vector3::new(x, y, z),
            left_rotation: rotation(),
            scale: Vector3::new(scale_x, scale_y, scale_z),
            right_rotation: rotation(),
        }
    }

    /// Also has mirrored ones and rotations that aren't of length 1.
    #[tokio::test]
    async fn random_transformations_match_java() {
        let mut viewer = Viewer::new();
        let mut random = StdRng::seed_from_u64(91);
        for _ in 0..10_000 {
            let transformation = random_transformation(&mut random);
            let yaw = random.random_range(-180.0..180.0);
            let pitch = random.random_range(-90.0..90.0);
            viewer.check(yaw, pitch, transformation);
        }
    }

    #[tokio::test]
    async fn turns_in_steps_of_45_degrees_match_java() {
        let mut viewer = Viewer::new();
        let scale = Vector3::new(2.0, 0.5, -1.0);
        let turn = |step: usize, axis: usize| {
            let angle = (45.0 * step as f32).to_radians();
            Quaternion::from_axis_angle(angle, [X, Y, Z][axis])
        };
        for (step, other_step) in (0..64).map(|steps| (steps / 8, steps % 8)) {
            for (axis, other_axis) in (0..9).map(|axes| (axes / 3, axes % 3)) {
                let (first, second) = (turn(step, axis), turn(other_step, other_axis));
                for (left_rotation, right_rotation) in [
                    (first * second, Quaternion::IDENTITY),
                    (Quaternion::IDENTITY, first * second),
                    (first, second),
                ] {
                    let transformation = Transformation {
                        left_rotation,
                        scale,
                        right_rotation,
                        ..NONE
                    };
                    viewer.check(0.0, 0.0, transformation);
                }
            }
            viewer.check(45.0 * step as f32, 45.0 * other_step as f32, NONE);
        }
        for pitch in [-90.0, 90.0] {
            viewer.check(30.0, pitch, NONE);
        }
        viewer.check(
            0.0,
            0.0,
            Transformation {
                scale: Vector3::new(0.0, 1.0, 0.0),
                ..NONE
            },
        );
        viewer.check(
            0.0,
            0.0,
            Transformation {
                left_rotation: Quaternion::new(0.0, 0.0, 0.0, 0.0),
                ..NONE
            },
        );
    }

    #[tokio::test]
    async fn every_step_of_a_turn_matches_java() {
        const FRAMES: i32 = 4;
        const DURATION: i32 = 10;
        const DELAY: i32 = 2;

        let mut viewer = Viewer::new();
        let mut random = StdRng::seed_from_u64(91);
        let mut from = NONE;
        for _ in 0..200 {
            let to = random_transformation(&mut random).with_unit_rotations();
            viewer.display.set_interpolation_duration(DURATION);
            viewer.display.set_interpolation_start_delta_ticks(DELAY);
            viewer.transform(to);
            viewer.update(STONE);
            // Changes again before the end of it, so that the next one starts in between
            for frame in 0..(DELAY + DURATION / 2) * FRAMES {
                viewer.client.draw(1.0 / FRAMES as f32);
                let ticks = frame as f32 / FRAMES as f32 - DELAY as f32;
                let progress = (ticks / DURATION as f32).clamp(0.0, 1.0);
                let java = from.slerp(to, progress);
                let error = viewer.block_error(0.0, 0.0, java);
                assert!(error < MAX_ERROR, "{error} off at {progress} to {to:?}");
                if frame + 1 == (DELAY + DURATION / 2) * FRAMES {
                    from = java;
                }
            }
        }
    }

    #[tokio::test]
    async fn an_entity_turns_the_short_way_in_its_teleport_duration() {
        let mut viewer = Viewer::new();
        viewer.check(170.0, 0.0, NONE);
        viewer.display.set_teleport_duration(4);
        viewer.display.entity.yaw.store(-170.0);
        viewer.update(STONE);
        for tick in 0..6 {
            viewer.client.draw(1.0);
            let yaw = 170.0 + 5.0 * f64::from(tick.min(4));
            assert!(viewer.block_error(yaw, 0.0, NONE) < MAX_ERROR, "{tick}");
        }
    }

    /// The camera counts as looking the same way as on Java, which only a real client can tell.
    #[tokio::test]
    async fn billboards_match_java() {
        let mut viewer = Viewer::new();
        viewer.display.entity.yaw.store(20.0);
        viewer.display.entity.pitch.store(30.0);
        viewer.client.camera_rotation = [40.0, 70.0];
        let transformation = Transformation {
            translation: Vector3::new(1.0, 2.0, 3.0),
            right_rotation: Quaternion::from_axis_angle(1.0, Y),
            ..NONE
        };
        viewer.transform(transformation);
        for (billboard, yaw, pitch) in [
            (0, 20.0, 30.0),
            (1, 70.0 - 180.0, 30.0),
            (2, 20.0, -40.0),
            (3, 70.0 - 180.0, -40.0),
        ] {
            viewer.display.set_billboard(billboard);
            viewer.update(STONE);
            viewer.client.draw(1.0);
            viewer.client.draw(1.0);
            let error = viewer.block_error(yaw, pitch, transformation);
            assert!(error < MAX_ERROR, "{error} off for billboard {billboard}");
        }
    }

    #[tokio::test]
    async fn items_match_java_in_every_context() {
        const CONTEXTS: u8 = 10;

        let mut viewer = Viewer::new();
        let mut others = Vec::new();
        for item in (0..Item::BUILT_IN_COUNT).filter_map(Item::from_id) {
            let look = ItemLook::of(item);
            for context in 0..CONTEXTS {
                let pose = look.pose(context);
                let [scale_x, scale_y, scale_z] = pose.scale.map(f64::from);
                if pose.scale != [pose.scale[0]; 3] {
                    others.push(item.registry_key);
                    continue;
                }
                viewer.update(Shown::Item {
                    stack: ItemStack::new(1, item),
                    context,
                });
                viewer.client.draw(1.0);
                let [x, y, z] = pose.translation.map(f64::from);
                let [x_angle, y_angle, z_angle] = pose.rotation.map(f64::from);
                let java = Matrix::rotate_y(180.0)
                    .then(&Matrix::translate(x, y, z))
                    .then(&Matrix::rotate_x(x_angle))
                    .then(&Matrix::rotate_y(y_angle))
                    .then(&Matrix::rotate_z(z_angle))
                    .then(&Matrix::scale(scale_x, scale_y, scale_z));
                let half_depth = if look.held == Held::Block { 0.5 } else { THIN };
                let bedrock = viewer.client.bones().then(&hand(look.held));
                let is_mirrored = look.held == Held::Tool;
                let error = error(&java, &bedrock, half_depth, is_mirrored);
                let name = item.registry_key;
                assert!(error < MAX_ERROR, "{error} off for {name} in {context}");
            }
        }
        others.dedup();
        assert!(!others.is_empty());
        assert!(
            others.iter().all(|name| name.ends_with("_spear")),
            "{others:?}"
        );
    }

    #[tokio::test]
    async fn displays_hide_beyond_their_view_range() {
        let mut viewer = Viewer::new();
        viewer.display.set_view_range(0.5);
        viewer.update(STONE);
        for (distance, is_visible) in [(31.0, true), (33.0, false)] {
            viewer.client.distance = distance;
            assert_eq!(viewer.client.is_visible(), is_visible);
        }
    }

    #[test]
    fn a_look_from_a_pack_is_not_shown() {
        let look = json!([{ "bedrock_identifier": "test:tray", "model": "minecraft:paper" }]);
        let file = mapped_items::tests::zipped(&json!({ "minecraft:paper": look }));
        let (items, _) = mapped_items::read(&file).unwrap();
        let mapped: &'static MappedItems = Box::leak(Box::new(MappedItems::new([&*items])));
        let known_items = KnownItems::new(
            &[],
            KnownItems::default().blocks,
            Some(mapped),
            Locale::EnUs,
        );

        let stack = ItemStack::new(1, &Item::PAPER);
        let paper = KnownItems::default().stack(&stack).id;
        assert_ne!(known_items.stack(&stack).id, paper);
        let shown = Shown::Item { stack, context: 0 };
        assert_eq!(shown.item(known_items).id, paper);
    }

    #[test]
    fn a_sideways_button_turns() {
        let mut button = ButtonLikeProperties::default(&Block::STONE_BUTTON);
        button.face = AttachFace::Floor;
        for (facing, is_sideways) in [
            (HorizontalFacing::North, false),
            (HorizontalFacing::East, true),
        ] {
            button.facing = facing;
            let state = button.to_state_id(&Block::STONE_BUTTON);
            assert_eq!(is_sideways_button(state), is_sideways);
        }
    }

    /// Bedrock has one state for several of Java's here. `docs/bedrock-displays.md` has the reasons.
    #[test]
    fn only_these_states_look_like_another_one() {
        // States of a block that look the same on Bedrock, by their shape on Java
        let mut looks = BTreeMap::<_, HashMap<_, usize>>::new();
        for state in (0..BlockStateId::COUNT).filter_map(BlockStateId::new) {
            let look = (
                state.to_block().name,
                BlockState::to_be_network_id(state),
                is_sideways_button(state),
            );
            let shape = state.to_state().outline_shapes;
            *looks.entry(look).or_default().entry(shape).or_default() += 1;
        }
        let mut wrong = BTreeMap::new();
        for ((name, ..), shapes) in looks {
            let count = shapes.values().sum::<usize>() - shapes.values().max().unwrap();
            if count > 0 {
                let kind = if name.ends_with("chest") {
                    "chest"
                } else {
                    name
                };
                *wrong.entry(kind).or_default() += count;
            }
        }
        let expected = [
            ("chest", 160),
            ("piston", 6),
            ("piston_head", 12),
            ("sticky_piston", 6),
            ("vine", 16),
        ];
        assert_eq!(wrong, BTreeMap::from(expected));
    }
}
