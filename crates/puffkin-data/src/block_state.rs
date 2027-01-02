use puffkin_util::math::{boundingbox::BoundingBox, position::BlockPos, vector3::Vector3};

use crate::block_properties::{COLLISION_SHAPES, SOUND_TYPES};
use crate::blocks::SuffocationPredicate;
use crate::custom_block::Definition;
use crate::sound::Sound;
use crate::tag::{self, Taggable};
use crate::{Block, BlockDirection, BlockId};

/// Represents a specific state of a block, including its properties and physical behaviors.
///
/// A single `Block` (like a Hopper) can have multiple `BlockState`s (e.g., pointing North,
/// South, or being powered). This struct is optimized for high-speed lookups during
/// physics and lighting calculations.
#[derive(Debug)]
pub struct BlockState {
    /// The global palette ID used for network serialization and chunk storage.
    pub id: BlockStateId,
    /// Bit-flags representing boolean or enum properties (e.g., `waterlogged`, `lit`, `facing`).
    pub state_flags: u16,
    /// Cached flags for each of the 6 sides to speed up ambient occlusion and face culling.
    pub side_flags: u8,
    /// The light level emitted by this block, ranging from 0 to 15.
    pub luminance: u8,
    /// Indices into a global voxel-shape registry for physical entity collisions.
    pub collision_shapes: &'static [u16],
    /// Indices into a global voxel-shape registry for the selection highlight box.
    pub outline_shapes: &'static [u16],
    /// How much light is subtracted as it passes through this block (0 for transparent, 15 for opaque).
    pub opacity: u8,
    /// Index into [`SOUND_TYPES`], or `u8::MAX` for a silent state. See [`Self::get_sound_type`].
    pub sound_type: u8,
}

/// Helper struct to ensure the validity of `BlockStateIds` parsed from external sources.
/// Every [`BlockStateId`] is guaranteed to correspond to a valid [`BlockState`].
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(transparent)]
pub struct BlockStateId(u16);

/// Vanilla `BlockSoundSet`: the sounds a block makes when broken, stepped on, placed, hit or fallen on.
#[derive(Debug)]
pub struct SoundType {
    /// The `block_sound_set` registry id, e.g. `minecraft:wood`. Empty for [`Self::EMPTY`].
    pub name: &'static str,
    pub volume: f32,
    pub pitch: f32,
    pub break_sound: Option<Sound>,
    pub step_sound: Option<Sound>,
    pub place_sound: Option<Sound>,
    pub hit_sound: Option<Sound>,
    pub fall_sound: Option<Sound>,
}

impl SoundType {
    pub const EMPTY: Self = Self {
        name: "",
        volume: 1.0,
        pitch: 1.0,
        break_sound: None,
        step_sound: None,
        place_sound: None,
        hit_sound: None,
        fall_sound: None,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum PistonBehavior {
    Normal,
    Destroy,
    Block,
    Ignore,
    PushOnly,
}

impl PartialEq<BlockStateId> for BlockState {
    fn eq(&self, other: &BlockStateId) -> bool {
        self.id == *other
    }
}

impl PartialEq<BlockState> for BlockStateId {
    fn eq(&self, other: &BlockState) -> bool {
        *self == other.id
    }
}

impl PartialEq for BlockState {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for BlockState {}

impl BlockState {
    /// Reads the table that `puffkin-codegen` writes. The rows are in the order of the ids.
    pub(crate) const fn unpack<const COUNT: usize>(
        packed: &[u8],
        shape_lists: &[&'static [u16]],
    ) -> [Self; COUNT] {
        let (rows, rest) = packed.as_chunks();
        assert!(rows.len() == COUNT && rest.is_empty());
        let mut states = [const {
            Self {
                id: BlockStateId(0),
                state_flags: 0,
                side_flags: 0,
                luminance: 0,
                collision_shapes: &[],
                outline_shapes: &[],
                opacity: 0,
                sound_type: 0,
            }
        }; COUNT];
        let mut index = 0;
        while index < COUNT {
            let [
                flags_low,
                flags_high,
                side_flags,
                luminance,
                opacity,
                sound_type,
                collision_low,
                collision_high,
                outline_low,
                outline_high,
            ] = rows[index];
            states[index] = Self {
                id: BlockStateId(index as u16),
                state_flags: flags_low as u16 | (flags_high as u16) << 8,
                side_flags,
                luminance,
                collision_shapes: shape_lists
                    [collision_low as usize | (collision_high as usize) << 8],
                outline_shapes: shape_lists[outline_low as usize | (outline_high as usize) << 8],
                opacity,
                sound_type,
            };
            index += 1;
        }
        states
    }

    /// Vanilla `BlockState.hasBlockEntity`.
    #[inline]
    #[must_use]
    pub fn has_block_entity(&self) -> bool {
        Block::from_state_id(self.id).has_block_entity()
    }

    #[must_use]
    pub const fn is_air(&self) -> bool {
        self.state_flags & IS_AIR != 0
    }

    #[must_use]
    pub const fn burnable(&self) -> bool {
        self.state_flags & BURNABLE != 0
    }

    #[must_use]
    pub const fn tool_required(&self) -> bool {
        self.state_flags & TOOL_REQUIRED != 0
    }

    #[must_use]
    pub const fn sided_transparency(&self) -> bool {
        self.state_flags & SIDED_TRANSPARENCY != 0
    }

    #[must_use]
    pub const fn replaceable(&self) -> bool {
        self.state_flags & REPLACEABLE != 0
    }

    /// Whether the block holds a fluid, which waterlogged blocks do, too.
    #[must_use]
    pub const fn is_liquid(&self) -> bool {
        self.state_flags & IS_LIQUID != 0
    }

    /// `BlockState.liquid()` in Java: water, lava and bubble columns.
    #[must_use]
    pub const fn is_liquid_block(&self) -> bool {
        self.state_flags & IS_LIQUID_BLOCK != 0
    }

    /// Returns the legacy value for whether a block is solid.
    #[must_use]
    pub const fn is_solid(&self) -> bool {
        self.state_flags & IS_SOLID != 0
    }

    #[must_use]
    pub const fn is_full_cube(&self) -> bool {
        self.state_flags & IS_FULL_CUBE != 0
    }

    /// Returns whether the block is solid.
    /// Solid blocks conduct redstone and block redstone wire.
    /// Non-solid blocks don't allow redstone wire on top to propagate their signal downwards in java.
    #[must_use]
    pub const fn is_solid_block(&self) -> bool {
        self.state_flags & IS_SOLID_BLOCK != 0
    }

    #[must_use]
    pub const fn has_random_ticks(&self) -> bool {
        self.state_flags & HAS_RANDOM_TICKS != 0
    }

    /// Returns whether this block state is a full opaque cube (`isSolidRender()` in Java).
    #[must_use]
    pub const fn is_solid_render(&self) -> bool {
        self.state_flags & IS_SOLID_RENDER != 0
    }

    /// Returns whether this block state can occlude other blocks (`canOcclude` in Java).
    #[must_use]
    pub const fn can_occlude(&self) -> bool {
        self.state_flags & CAN_OCCLUDE != 0
    }

    /// Returns whether this block produces an analog output signal for comparators (`hasAnalogOutputSignal()` in Java).
    #[must_use]
    pub const fn has_analog_output_signal(&self) -> bool {
        self.state_flags & HAS_ANALOG_OUTPUT_SIGNAL != 0
    }

    ///`isFaceSturdy()` in Java!
    #[must_use]
    pub const fn is_side_solid(&self, side: BlockDirection) -> bool {
        match side {
            BlockDirection::Down => self.side_flags & DOWN_SIDE_SOLID != 0,
            BlockDirection::Up => self.side_flags & UP_SIDE_SOLID != 0,
            BlockDirection::North => self.side_flags & NORTH_SIDE_SOLID != 0,
            BlockDirection::South => self.side_flags & SOUTH_SIDE_SOLID != 0,
            BlockDirection::West => self.side_flags & WEST_SIDE_SOLID != 0,
            BlockDirection::East => self.side_flags & EAST_SIDE_SOLID != 0,
        }
    }

    /// Checks if a face of this block provides center support (`isFaceSturdy(..., Direction, SupportType.CENTER)` in Java).
    /// Used for placing torches, levers, redstone components, lanterns, and wall fixtures.
    #[must_use]
    pub const fn is_center_solid(&self, side: BlockDirection) -> bool {
        if self.is_side_solid(side) {
            return true;
        }

        match side {
            BlockDirection::Down => self.side_flags & DOWN_CENTER_SOLID != 0,
            BlockDirection::Up => self.side_flags & UP_CENTER_SOLID != 0,
            _ => false,
        }
    }

    /// `isSuffocating()` in Java. Shulker boxes don't check whether their lid is open.
    #[must_use]
    pub fn is_suffocating(&self) -> bool {
        let block = self.id.to_block();
        match block.suffocation_predicate() {
            // Flag first: the tag check scans about 1000 IDs.
            SuffocationPredicate::Default => {
                self.is_full_cube() && block.has_tag(&tag::Block::MINECRAFT_CAUSES_SUFFOCATION)
            }
            SuffocationPredicate::Never => false,
            SuffocationPredicate::Always => true,
        }
    }

    /// Vanilla `BlockState.useShapeForLightOcclusion`.
    #[must_use]
    pub const fn use_shape_for_light_occlusion(&self) -> bool {
        self.state_flags & USE_SHAPE_FOR_LIGHT_OCCLUSION != 0
    }

    #[must_use]
    pub const fn is_waterlogged(&self) -> bool {
        self.state_flags & IS_WATERLOGGED != 0
    }

    /// Produce a new state identical to `self` except the waterlogged property
    /// is set to `value`. If the block type does not support waterlogging or
    /// the state already had waterlogged set to `value`, `None` is returned.
    #[must_use]
    pub fn set_waterlogged(&self, value: bool) -> Option<&'static BlockState> {
        self.id
            .to_block()
            .set_waterlogged(self.id, value)
            .map(BlockStateId::to_state)
    }

    #[must_use]
    pub fn get_sound_type(&self) -> &'static SoundType {
        SOUND_TYPES
            .get(self.sound_type as usize)
            .unwrap_or(&SoundType::EMPTY)
    }

    /// Whether the collision shape covers a complete block face, vanilla `Block.isFaceFull`.
    pub fn is_collision_face_full(&self, face: BlockDirection) -> bool {
        self.is_full_cube()
            || Self::collision_shape_is_face_full(self.get_block_collision_shapes(), face)
    }

    /// Whether vines, carpets and other multiface blocks can hold on to this block, which lies in
    /// `direction` from them (vanilla's `MultifaceBlock.canAttachTo`).
    #[must_use]
    pub fn can_attach_to(&self, direction: BlockDirection) -> bool {
        let face = direction.opposite();
        self.is_side_solid(face) || self.is_collision_face_full(face)
    }

    /// Whether nothing behind this face can be seen (vanilla's `isShapeFullBlock` of
    /// `getFaceOcclusionShape`).
    #[must_use]
    pub const fn is_face_occluding(&self, face: BlockDirection) -> bool {
        self.can_occlude() && self.is_side_solid(face)
    }

    /// Checks a collision shape's face, including entity-dependent shapes.
    pub fn collision_shape_is_face_full(
        shapes: impl Iterator<Item = BoundingBox>,
        face: BlockDirection,
    ) -> bool {
        Self::shapes_cover_face_area(shapes, face, &BoundingBox::full_block())
    }

    /// Whether the parts of the shapes that touch `face` cover all of it that is inside `area`.
    pub fn shapes_cover_face_area(
        shapes: impl Iterator<Item = BoundingBox>,
        face: BlockDirection,
        area: &BoundingBox,
    ) -> bool {
        use puffkin_util::math::vector3::Axis;
        let axis: Axis = face.to_axis().into();
        let [first, second] = Axis::excluding(axis);
        let positive = face.to_offset().get_axis(axis) > 0;
        let bounds = |axis| (area.min.get_axis(axis), area.max.get_axis(axis));
        let ((min_x, max_x), (min_z, max_z)) = (bounds(first), bounds(second));
        let mut boxes = Vec::new();
        for shape in shapes {
            if (positive && (shape.min.get_axis(axis) >= 1.0 || shape.max.get_axis(axis) < 1.0))
                || (!positive
                    && (shape.max.get_axis(axis) <= 0.0 || shape.min.get_axis(axis) > 0.0))
            {
                continue;
            }
            let (x0, x1) = (
                shape.min.get_axis(first).max(min_x),
                shape.max.get_axis(first).min(max_x),
            );
            let (z0, z1) = (
                shape.min.get_axis(second).max(min_z),
                shape.max.get_axis(second).min(max_z),
            );
            if x0 < x1 && z0 < z1 {
                if (x0, x1, z0, z1) == (min_x, max_x, min_z, max_z) {
                    return true;
                }
                boxes.push((x0, x1, z0, z1));
            }
        }
        if boxes.len() < 2 {
            return false;
        }
        let mut xs = vec![min_x, max_x];
        let mut zs = vec![min_z, max_z];
        for &(x0, x1, z0, z1) in &boxes {
            xs.extend([x0, x1]);
            zs.extend([z0, z1]);
        }
        xs.sort_by(f64::total_cmp);
        zs.sort_by(f64::total_cmp);
        xs.dedup();
        zs.dedup();
        xs.windows(2).all(|xw| {
            zs.windows(2).all(|zw| {
                boxes.iter().any(|&(x0, x1, z0, z1)| {
                    x0 <= xw[0] && xw[1] <= x1 && z0 <= zw[0] && zw[1] <= z1
                })
            })
        })
    }

    /// Vanilla `Shapes.mergedFaceOccludes`: the face of `shape` towards `direction` and the
    /// touching face of `occluder`, the block next to it, cover the whole face together.
    pub fn merged_face_occludes(
        shape: impl Iterator<Item = BoundingBox>,
        occluder: impl Iterator<Item = BoundingBox>,
        direction: BlockDirection,
    ) -> bool {
        use puffkin_util::math::vector3::Axis;
        let axis: Axis = direction.to_axis().into();
        // Mirrored, the occluder touches the same face as the shape.
        let mirrored = occluder.map(|mut shape| {
            let (min, max) = (shape.min.get_axis(axis), shape.max.get_axis(axis));
            shape.min.set_axis(axis, 1.0 - max);
            shape.max.set_axis(axis, 1.0 - min);
            shape
        });
        Self::collision_shape_is_face_full(shape.chain(mirrored), direction)
    }

    pub fn get_block_collision_shapes(&self) -> impl Iterator<Item = BoundingBox> + '_ {
        self.collision_shapes
            .iter()
            .map(|&id| COLLISION_SHAPES[id as usize])
    }

    /// Returns block-local collision shapes with vanilla's coordinate-derived offset applied.
    pub fn get_block_collision_shapes_at(
        &self,
        pos: &BlockPos,
    ) -> impl Iterator<Item = BoundingBox> + '_ {
        let offset = Block::from_state_id(self.id).shape_offset_delta(pos);
        self.get_block_collision_shapes()
            .map(move |shape| shape.shift(offset))
    }

    pub fn get_block_visual_shapes_at(&self, pos: &BlockPos) -> impl Iterator<Item = BoundingBox> {
        let offset = Block::from_state_id(self.id).shape_offset_delta(pos);
        self.visual_shapes()
            .iter()
            .map(move |&id| COLLISION_SHAPES[id as usize].shift(offset))
    }

    pub fn get_block_outline_shapes(&self) -> impl Iterator<Item = BoundingBox> + '_ {
        let base_shapes = self
            .outline_shapes
            .iter()
            .map(|&id| COLLISION_SHAPES[id as usize]);

        let water_shape = self
            .is_waterlogged()
            .then(|| BoundingBox::new(Vector3::new(0.0, 0.0, 0.0), Vector3::new(1.0, 0.875, 1.0)));

        base_shapes.chain(water_shape)
    }

    /// Returns block-local outline shapes with vanilla's coordinate-derived offset applied.
    pub fn get_block_outline_shapes_at(
        &self,
        pos: &BlockPos,
    ) -> impl Iterator<Item = BoundingBox> + '_ {
        let offset = Block::from_state_id(self.id).shape_offset_delta(pos);
        let base_shapes = self
            .outline_shapes
            .iter()
            .map(move |&id| COLLISION_SHAPES[id as usize].shift(offset));

        let water_shape = self
            .is_waterlogged()
            .then(|| BoundingBox::new(Vector3::new(0.0, 0.0, 0.0), Vector3::new(1.0, 0.875, 1.0)));

        base_shapes.chain(water_shape)
    }

    #[must_use]
    pub fn rotate(&self, rotation: crate::block_rotation::Rotation) -> &'static Self {
        Block::from_state_id(self.id).rotate(self.id, rotation)
    }

    #[must_use]
    pub fn mirror(&self, mirror: crate::block_rotation::Mirror) -> &'static Self {
        Block::from_state_id(self.id).mirror(self.id, mirror)
    }
}

/// A state of a block that a pack adds, which is `state` of its base with what differs.
pub(crate) fn with_changes(
    state: &BlockState,
    id: BlockStateId,
    definition: &Definition,
) -> BlockState {
    let state_flags = match definition.requires_tool {
        Some(true) => state.state_flags | TOOL_REQUIRED,
        Some(false) => state.state_flags & !TOOL_REQUIRED,
        None => state.state_flags,
    };
    BlockState {
        id,
        state_flags,
        side_flags: state.side_flags,
        luminance: definition.light.unwrap_or(state.luminance),
        collision_shapes: state.collision_shapes,
        outline_shapes: state.outline_shapes,
        opacity: state.opacity,
        sound_type: definition.sound.unwrap_or(state.sound_type),
    }
}

impl BlockStateId {
    // depends on generated impl:
    // pub(crate) const STATE_COUNT: u16;

    /// How many states the game has. Those of blocks that packs add have higher ids.
    pub const COUNT: u16 = Self::STATE_COUNT;

    /// The state of the game with this id, see also [`Self::from_raw`].
    #[inline]
    #[must_use]
    pub const fn new(inner: u16) -> Option<Self> {
        if inner < Self::STATE_COUNT {
            return Some(Self(inner));
        }
        None
    }

    /// For an id that is known to belong to a state. Any other stands for air.
    pub(crate) const fn added(inner: u16) -> Self {
        Self(inner)
    }

    #[inline]
    #[must_use]
    pub const fn new_or_air(inner: u16) -> Self {
        if inner < Self::STATE_COUNT {
            return Self(inner);
        }
        Self::AIR
    }

    #[inline(always)]
    #[must_use]
    pub const fn as_u16(self) -> u16 {
        self.0
    }

    #[inline]
    #[must_use]
    pub fn to_state(self) -> &'static BlockState {
        BlockState::from_id(self)
    }

    #[inline]
    #[must_use]
    pub fn to_block_id(self) -> BlockId {
        BlockId::from_state_id(self)
    }

    #[inline]
    #[must_use]
    pub fn to_block(self) -> &'static Block {
        Block::from_state_id(self)
    }

    #[inline]
    #[must_use]
    pub fn is_solid_render(self) -> bool {
        self.to_state().is_solid_render()
    }

    #[inline]
    #[must_use]
    pub fn can_occlude(self) -> bool {
        self.to_state().can_occlude()
    }

    #[inline]
    #[must_use]
    pub fn has_analog_output_signal(self) -> bool {
        self.to_state().has_analog_output_signal()
    }

    #[inline]
    #[must_use]
    pub fn is_waterlogged(self) -> bool {
        self.to_state().is_waterlogged()
    }

    #[inline]
    #[must_use]
    pub fn is_side_solid(self, side: BlockDirection) -> bool {
        self.to_state().is_side_solid(side)
    }

    #[inline]
    #[must_use]
    pub fn is_center_solid(self, side: BlockDirection) -> bool {
        self.to_state().is_center_solid(side)
    }

    #[inline]
    #[must_use]
    pub fn rotate(self, rotation: crate::block_rotation::Rotation) -> &'static BlockState {
        Block::from_state_id(self).rotate(self, rotation)
    }

    #[inline]
    #[must_use]
    pub fn mirror(self, mirror: crate::block_rotation::Mirror) -> &'static BlockState {
        Block::from_state_id(self).mirror(self, mirror)
    }
}

impl Default for BlockStateId {
    #[inline]
    fn default() -> Self {
        Self::AIR
    }
}

impl std::fmt::Display for BlockStateId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "BlockStateId({} = \"{}\")",
            self.0,
            Block::from_state_id(*self).name
        )
    }
}

//This is the Layout of state_props in the right order
// state_flags
const IS_AIR: u16 = 1 << 0;
const BURNABLE: u16 = 1 << 1;
const TOOL_REQUIRED: u16 = 1 << 2;
const SIDED_TRANSPARENCY: u16 = 1 << 3;
const REPLACEABLE: u16 = 1 << 4;
const IS_LIQUID: u16 = 1 << 5;
const IS_SOLID: u16 = 1 << 6;
const IS_FULL_CUBE: u16 = 1 << 7;
const IS_SOLID_BLOCK: u16 = 1 << 8;
const HAS_RANDOM_TICKS: u16 = 1 << 9;
const IS_SOLID_RENDER: u16 = 1 << 10;
const CAN_OCCLUDE: u16 = 1 << 11;
const HAS_ANALOG_OUTPUT_SIGNAL: u16 = 1 << 12;
const USE_SHAPE_FOR_LIGHT_OCCLUSION: u16 = 1 << 13;
// codegen flag
const IS_WATERLOGGED: u16 = 1 << 14;
const IS_LIQUID_BLOCK: u16 = 1 << 15;

// side_flags
const DOWN_SIDE_SOLID: u8 = 1 << 0;
const UP_SIDE_SOLID: u8 = 1 << 1;
const NORTH_SIDE_SOLID: u8 = 1 << 2;
const SOUTH_SIDE_SOLID: u8 = 1 << 3;
const WEST_SIDE_SOLID: u8 = 1 << 4;
const EAST_SIDE_SOLID: u8 = 1 << 5;
const DOWN_CENTER_SOLID: u8 = 1 << 6;
const UP_CENTER_SOLID: u8 = 1 << 7;

#[cfg(test)]
mod tests {
    use super::{BlockState, BlockStateId};
    use crate::{Block, BlockId};
    use puffkin_util::math::position::BlockPos;

    #[test]
    fn collision_faces_require_inside_coverage_including_multipart_shapes() {
        use crate::BlockDirection;
        use puffkin_util::math::boundingbox::BoundingBox;

        let floating = BoundingBox::new_array([0.0, 1.125, 0.0], [1.0, 1.25, 1.0]);
        let outside = BoundingBox::new_array([0.0, 1.0, 0.0], [1.0, 1.25, 1.0]);
        assert!(!BlockState::collision_shape_is_face_full(
            [floating, outside].into_iter(),
            BlockDirection::Up,
        ));
        let below = BoundingBox::new_array([0.0, -0.25, 0.0], [1.0, 0.0, 1.0]);
        assert!(!BlockState::collision_shape_is_face_full(
            std::iter::once(below),
            BlockDirection::Down,
        ));
        let left = BoundingBox::new_array([0.0, 0.0, 0.0], [0.5, 1.0, 1.0]);
        let right = BoundingBox::new_array([0.5, 0.0, 0.0], [1.0, 1.0, 1.0]);
        for face in [BlockDirection::Up, BlockDirection::Down] {
            assert!(!BlockState::collision_shape_is_face_full(
                std::iter::once(left),
                face,
            ));
            assert!(BlockState::collision_shape_is_face_full(
                [left, right].into_iter(),
                face,
            ));
        }
    }

    #[test]
    fn touching_faces_occlude_only_when_they_cover_the_face_together() {
        use crate::BlockDirection::{Down, East, Up, West};
        use puffkin_util::math::boundingbox::BoundingBox;

        let bottom = BoundingBox::new_array([0.0, 0.0, 0.0], [1.0, 0.5, 1.0]);
        let top = BoundingBox::new_array([0.0, 0.5, 0.0], [1.0, 1.0, 1.0]);
        for (shape, occluder, direction, occludes) in [
            (Some(bottom), Some(top), East, true),
            (Some(bottom), Some(top), West, true),
            (Some(bottom), Some(bottom), East, false),
            (Some(bottom), None, East, false),
            // The top slab's upper face and the bottom slab's lower face are full.
            (Some(top), None, Up, true),
            (Some(top), None, Down, false),
            (None, Some(top), Down, true),
            (None, Some(top), Up, false),
        ] {
            assert_eq!(
                BlockState::merged_face_occludes(
                    shape.into_iter(),
                    occluder.into_iter(),
                    direction
                ),
                occludes,
                "{direction:?}"
            );
        }
    }

    fn assert_close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1.0e-6, "{actual} != {expected}");
    }

    #[test]
    fn waterlogged_flag_matches_properties() {
        for raw in 0..BlockStateId::STATE_COUNT {
            let id = BlockStateId::new(raw).unwrap();
            let by_props = Block::from_state_id(id)
                .properties(id)
                .is_some_and(|props| {
                    props
                        .to_props()
                        .contains(&crate::Property::Waterlogged(true))
                });
            assert_eq!(id.is_waterlogged(), by_props, "{id:?}");
        }
    }

    #[test]
    fn block_lookups_share_one_copy() {
        let stone = Block::from_id(BlockId::STONE);
        assert!(std::ptr::eq(
            stone,
            Block::from_name("minecraft:stone").unwrap()
        ));
        assert!(std::ptr::eq(
            stone,
            Block::from_item_id(stone.item_id).unwrap()
        ));
        let state = BlockState::from_id(stone.default_state.id);
        assert!(std::ptr::eq(state, stone.default_state));
        assert!(std::ptr::eq(state, &stone.states[0]));

        // default is `snowy=false`, the second state
        let grass = &Block::GRASS_BLOCK;
        assert!(std::ptr::eq(grass.default_state, &grass.states[1]));
    }

    #[test]
    fn property_slots_match_generated_properties() {
        for raw in 0..BlockStateId::STATE_COUNT {
            let id = BlockStateId::new(raw).unwrap();
            let block = Block::from_state_id(id);
            let decode = |id| {
                block
                    .properties(id)
                    .map(|props| props.to_props())
                    .unwrap_or_default()
            };
            let expected = decode(id);
            assert_eq!(
                block.property_values(id).collect::<Vec<_>>(),
                expected,
                "{id}"
            );
            assert_eq!(
                block.state_from_properties(&expected).map(|s| s.id),
                Some(id),
                "{id}"
            );
            for (slot, value) in block.property_slots.iter().zip(&expected) {
                assert_eq!(block.get_property(id, slot.key), Some(*value), "{id}");
                for &other in slot.values {
                    let changed = block.with_property(id, other).unwrap();
                    let mut props = expected.clone();
                    *props.iter_mut().find(|p| p.key() == slot.key).unwrap() = other;
                    assert_eq!(decode(changed), props, "{id} -> {other:?}");
                }
            }
        }
    }

    #[test]
    fn bamboo_collision_shape_uses_its_world_position() {
        let state = Block::BAMBOO.default_state;
        let origin_shape = state
            .get_block_collision_shapes_at(&BlockPos::new(0, 64, 0))
            .next()
            .unwrap();
        let shifted_shape = state
            .get_block_collision_shapes_at(&BlockPos::new(-18, 64, -7))
            .next()
            .unwrap();

        assert_close(origin_shape.min.x, 0.15625);
        assert_close(origin_shape.max.x, 0.34375);
        assert_close(shifted_shape.min.x, 0.65625);
        assert_close(shifted_shape.max.x, 0.84375);
        assert_close(shifted_shape.min.z, 0.65625);
        assert_close(shifted_shape.max.z, 0.84375);
    }
}
