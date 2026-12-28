//! Where a schematic goes and how it is turned.

use std::{cell::RefCell, sync::Arc};

use puffkin_core::entity::placement::{hanging_yaw, set_placement, turn_hanging};
use puffkin_data::{BlockStateId, Mirror, Rotation, entity::EntityType};
use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
use puffkin_util::math::{position::BlockPos, vector2::Vector2, vector3::Vector3};
use rustc_hash::{FxHashMap, FxHashSet};
use uuid::Uuid;

use crate::schematic::{Schematic, replaces_world};

const SECTION_SIZE: i32 = 16;

/// The schematic is mirrored first, then turned, like structures of vanilla.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Placement {
    /// The lowest corner in the world.
    pub origin: Vector3<i32>,
    pub rotation: Rotation,
    pub mirror: Mirror,
}

impl Placement {
    /// How much space a schematic takes in the world.
    pub const fn size(&self, size: Vector3<i32>) -> Vector3<i32> {
        match self.rotation {
            Rotation::None | Rotation::Rotate180 => size,
            Rotation::Clockwise90 | Rotation::CounterClockwise90 => {
                Vector3::new(size.z, size.y, size.x)
            }
        }
    }

    /// Turns it clockwise around its lowest corner.
    pub const fn turn(&mut self) {
        self.rotation = add(self.rotation, Rotation::Clockwise90);
    }

    /// Flips it as it stands in the world. Mirroring comes first, so the rotation turns around.
    pub const fn flip(&mut self, mirror: Mirror) {
        let back = add(self.rotation, add(self.rotation, self.rotation));
        (self.rotation, self.mirror) = match (self.mirror, mirror) {
            (_, Mirror::None) => return,
            (Mirror::None, _) => (back, mirror),
            (Mirror::LeftRight, Mirror::LeftRight) | (Mirror::FrontBack, Mirror::FrontBack) => {
                (back, Mirror::None)
            }
            // Both together are half a turn.
            (Mirror::LeftRight, Mirror::FrontBack) | (Mirror::FrontBack, Mirror::LeftRight) => {
                (add(back, Rotation::Rotate180), Mirror::None)
            }
        };
    }

    /// Where a block of a schematic with this size goes.
    pub fn position(&self, size: Vector3<i32>, position: BlockPos) -> BlockPos {
        let mirrored = self.mirror.transform_pos(position.0, size);
        BlockPos(self.origin + self.rotation.transform_pos(mirrored, size))
    }

    fn state(&self, state: BlockStateId) -> BlockStateId {
        let block = state.to_block();
        let mirrored = block.mirror(state, self.mirror).id;
        block.rotate(mirrored, self.rotation).id
    }

    /// Turns a direction, such as a motion.
    fn direction(&self, Vector3 { x, y, z }: Vector3<f64>) -> Vector3<f64> {
        let (x, z) = match self.mirror {
            Mirror::None => (x, z),
            Mirror::LeftRight => (x, -z),
            Mirror::FrontBack => (-x, z),
        };
        match self.rotation {
            Rotation::None => Vector3::new(x, y, z),
            Rotation::Clockwise90 => Vector3::new(-z, y, x),
            Rotation::Rotate180 => Vector3::new(-x, y, -z),
            Rotation::CounterClockwise90 => Vector3::new(z, y, -x),
        }
    }

    pub fn entity_position(&self, size: Vector3<i32>, position: Vector3<f64>) -> Vector3<f64> {
        // Around the middle, which stays in the middle.
        let half = |size: Vector3<i32>| {
            Vector3::new(f64::from(size.x) / 2.0, 0.0, f64::from(size.z) / 2.0)
        };
        self.origin.to_f64() + self.direction(position - half(size)) + half(self.size(size))
    }

    /// Vanilla `Entity.mirror` and `Entity.rotate`.
    fn yaw(&self, yaw: f32) -> f32 {
        let mirrored = match self.mirror {
            Mirror::None => yaw,
            Mirror::LeftRight => 180.0 - yaw,
            Mirror::FrontBack => -yaw,
        };
        mirrored + f32::from(quarters(self.rotation)) * 90.0
    }

    /// Changes a saved entity and its passengers, so that they load at `position`.
    pub fn place_entity(&self, nbt: &mut NbtCompound, position: Vector3<f64>) {
        let (yaw, pitch) = match nbt.get_list("Rotation") {
            Some([yaw, pitch]) => (
                yaw.extract_float().unwrap_or(0.0),
                pitch.extract_float().unwrap_or(0.0),
            ),
            _ => (0.0, 0.0),
        };
        let mut new_yaw = self.yaw(yaw);
        let entity_type = nbt
            .get_string("id")
            .and_then(|id| EntityType::from_name(id.trim_start_matches("minecraft:")));
        if let Some(entity_type) = entity_type
            && let Some(yaw) = hanging_yaw(entity_type, nbt)
        {
            new_yaw = self.yaw(yaw);
            turn_hanging(entity_type, nbt, new_yaw - yaw);
        }
        set_placement(nbt, position, new_yaw, pitch);
        if let Some([x, y, z]) = nbt.get_list("Motion")
            && let (Some(x), Some(y), Some(z)) =
                (x.extract_double(), y.extract_double(), z.extract_double())
        {
            let motion = self.direction(Vector3::new(x, y, z));
            nbt.put_list(
                "Motion",
                vec![motion.x.into(), motion.y.into(), motion.z.into()],
            );
        }
        // The same file can be placed more than once.
        nbt.put_uuid("UUID", Uuid::new_v4());
        if let Some(NbtTag::List(passengers)) = nbt.child_tags.get_mut("Passengers") {
            for passenger in passengers {
                if let NbtTag::Compound(passenger) = passenger {
                    self.place_entity(passenger, position);
                }
            }
        }
    }
}

const fn quarters(rotation: Rotation) -> u8 {
    match rotation {
        Rotation::None => 0,
        Rotation::Clockwise90 => 1,
        Rotation::Rotate180 => 2,
        Rotation::CounterClockwise90 => 3,
    }
}

const fn add(first: Rotation, second: Rotation) -> Rotation {
    Rotation::from_index(quarters(first) + quarters(second))
}

/// The blocks of a schematic as they are in the world.
pub struct PlacedBlocks {
    pub schematic: Arc<Schematic>,
    pub placement: Placement,
    /// Whether air replaces the blocks of the world.
    pub air: bool,
    /// The turned states of those that were needed so far.
    states: RefCell<FxHashMap<BlockStateId, BlockStateId>>,
}

impl PlacedBlocks {
    pub fn new(schematic: Arc<Schematic>, placement: Placement, air: bool) -> Self {
        Self {
            schematic,
            placement,
            air,
            states: RefCell::default(),
        }
    }

    /// The same schematic, to place it in another way.
    pub fn again(&self) -> Self {
        Self::new(self.schematic.clone(), self.placement, self.air)
    }

    pub fn position(&self, position: BlockPos) -> BlockPos {
        self.placement.position(self.schematic.size, position)
    }

    /// The two corners a section of the schematic reaches to in the world.
    fn corners(&self, section: Vector3<i32>) -> (BlockPos, BlockPos) {
        let first = section * SECTION_SIZE;
        let last = first + Vector3::new(1, 1, 1) * (SECTION_SIZE - 1);
        (
            self.position(BlockPos(first)),
            self.position(BlockPos(last)),
        )
    }

    /// The chunks of the world a section of the schematic lies in.
    pub fn chunks_of(&self, section: Vector3<i32>) -> impl Iterator<Item = Vector2<i32>> {
        let (a, b) = self.corners(section);
        let (a, b) = (a.chunk_position(), b.chunk_position());
        (a.x.min(b.x)..=a.x.max(b.x))
            .flat_map(move |x| (a.y.min(b.y)..=a.y.max(b.y)).map(move |z| Vector2::new(x, z)))
    }

    /// All chunks with blocks.
    pub fn chunks(&self) -> FxHashSet<Vector2<i32>> {
        self.schematic
            .sections()
            .flat_map(|section| self.chunks_of(section))
            .collect()
    }

    /// The blocks a section puts into the world, with their positions there.
    pub fn blocks(&self, section: Vector3<i32>) -> Vec<(BlockPos, BlockStateId)> {
        let Some(blocks) = self.schematic.section(section) else {
            return Vec::new();
        };
        let mut states = self.states.borrow_mut();
        let corner = section * SECTION_SIZE;
        let mut placed = Vec::new();
        let positions = (0..SECTION_SIZE).flat_map(|y| {
            (0..SECTION_SIZE)
                .flat_map(move |z| (0..SECTION_SIZE).map(move |x| Vector3::new(x, y, z)))
        });
        for (offset, state) in positions.zip(blocks.iter()) {
            if !replaces_world(state) || !self.air && state.to_state().is_air() {
                continue;
            }
            let state = *states
                .entry(state)
                .or_insert_with(|| self.placement.state(state));
            placed.push((self.position(BlockPos(corner + offset)), state));
        }
        placed
    }
}

#[cfg(test)]
mod tests {
    use puffkin_data::{Block, block_properties::HorizontalFacing};

    use super::*;

    const SIZE: Vector3<i32> = Vector3::new(3, 2, 5);
    const ROTATIONS: [Rotation; 4] = Rotation::values();
    const MIRRORS: [Mirror; 3] = [Mirror::None, Mirror::LeftRight, Mirror::FrontBack];

    fn placements() -> impl Iterator<Item = Placement> {
        ROTATIONS.into_iter().flat_map(|rotation| {
            MIRRORS.map(|mirror| Placement {
                origin: Vector3::new(100, -5, -40),
                rotation,
                mirror,
            })
        })
    }

    /// The middle of a block has to end up in the middle of the block at its new place.
    #[test]
    fn entities_move_with_their_blocks() {
        for placement in placements() {
            for block in [Vector3::new(0, 0, 0), Vector3::new(2, 1, 3)] {
                let middle =
                    |position: Vector3<i32>| position.to_f64() + Vector3::new(0.5, 0.0, 0.5);
                assert_eq!(
                    placement.entity_position(SIZE, middle(block)),
                    middle(placement.position(SIZE, BlockPos(block)).0),
                    "{placement:?}"
                );
            }
        }
    }

    #[test]
    fn flips_happen_in_the_world() {
        for placement in placements() {
            for mirror in [Mirror::LeftRight, Mirror::FrontBack] {
                let mut flipped = placement;
                flipped.flip(mirror);
                let placed_size = placement.size(SIZE);
                for block in [Vector3::new(0, 0, 0), Vector3::new(2, 1, 3)] {
                    let before = placement.position(SIZE, BlockPos(block)).0 - placement.origin;
                    let after = flipped.position(SIZE, BlockPos(block)).0 - placement.origin;
                    assert_eq!(
                        after,
                        mirror.transform_pos(before, placed_size),
                        "{placement:?}"
                    );
                }
            }
        }
    }

    /// A hopper points at the same neighbour as before.
    #[test]
    fn blocks_turn_with_their_positions() {
        let hopper = |facing| {
            let facing = Block::HOPPER.parse_property("facing", facing).unwrap();
            let state = Block::HOPPER.default_state.id;
            Block::HOPPER.with_property(state, facing).unwrap()
        };
        let sides = [
            ("north", HorizontalFacing::North),
            ("east", HorizontalFacing::East),
            ("south", HorizontalFacing::South),
            ("west", HorizontalFacing::West),
        ];
        for placement in placements() {
            for (name, side) in sides {
                let middle = BlockPos::new(1, 0, 2);
                let target = middle.offset(side.to_offset());
                let offset =
                    placement.position(SIZE, target).0 - placement.position(SIZE, middle).0;
                let (expected, _) = sides
                    .into_iter()
                    .find(|(_, side)| side.to_offset() == offset)
                    .unwrap();
                assert_eq!(
                    placement.state(hopper(name)),
                    hopper(expected),
                    "{placement:?}"
                );
            }
        }
    }
}
