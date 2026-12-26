mod grid;
mod placer;

use std::sync::{Arc, Mutex};

use puffkin_data::{
    Block, Rotation,
    block_properties::{ChestLikeProperties, HorizontalFacing},
};
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::{
    math::{block_box::BlockBox, vector3::Vector3},
    random::{RandomGenerator, RandomImpl},
};

use crate::generation::{
    positions::chunk_pos::{start_block_x, start_block_z},
    structure::{
        piece::StructurePieceType,
        structures::{
            StructureGenerator, StructureGeneratorContext, StructurePiece, StructurePieceBase,
            StructurePiecesCollector, StructurePosition,
        },
        template::{
            BlockPlacer, StructurePlaceSettings, StructureProcessor, TemplatePiece,
            TemplateStructurePiece, set_block_entity_loot_table,
        },
    },
};

use self::{
    grid::MansionGrid,
    placer::{MansionPiecePlacer, PieceDescriptor},
};

const LOOT_TABLE: &str = "minecraft:chests/woodland_mansion";

pub struct MansionGenerator;

impl StructureGenerator for MansionGenerator {
    fn get_structure_position(
        &self,
        mut context: StructureGeneratorContext<'_>,
    ) -> Option<StructurePosition> {
        let rotation = Rotation::from_index(context.random.next_bounded_i32(4) as u8);
        let x = start_block_x(context.chunk_x) + 7;
        let z = start_block_z(context.chunk_z) + 7;
        let start_pos = context.lowest_y_in_5_by_5_box(x, z, rotation);
        let origin = start_pos.0;
        if origin.y < 60 {
            return None;
        }

        let grid = MansionGrid::new(&mut context.random);
        let descriptors = MansionPiecePlacer::create(&mut context.random, origin, rotation, &grid);
        let mut pieces = Vec::with_capacity(descriptors.len());
        for descriptor in descriptors {
            pieces.push(MansionTemplatePiece::new(&descriptor)?);
        }
        let piece_boxes = pieces
            .iter()
            .map(|piece| piece.template.piece.bounding_box)
            .collect::<Vec<_>>();
        let mut collector = StructurePiecesCollector::default();
        for piece in pieces {
            collector.add_piece(Box::new(piece));
        }
        collector.add_piece(Box::new(MansionFoundationPiece::new(piece_boxes)?));

        Some(StructurePosition {
            start_pos,
            collector: Arc::new(Mutex::new(collector)),
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Direction {
    North,
    South,
    West,
    East,
    Up,
}

impl Direction {
    const HORIZONTAL: [Self; 4] = [Self::North, Self::East, Self::South, Self::West];

    const fn from_2d_index(index: i32) -> Self {
        [Self::South, Self::West, Self::North, Self::East][index as usize]
    }

    const fn step_x(self) -> i32 {
        match self {
            Self::West => -1,
            Self::East => 1,
            _ => 0,
        }
    }

    const fn step_z(self) -> i32 {
        match self {
            Self::North => -1,
            Self::South => 1,
            _ => 0,
        }
    }

    const fn clockwise(self) -> Self {
        match self {
            Self::North => Self::East,
            Self::East => Self::South,
            Self::South => Self::West,
            Self::West => Self::North,
            Self::Up => Self::Up,
        }
    }

    const fn counterclockwise(self) -> Self {
        match self {
            Self::North => Self::West,
            Self::West => Self::South,
            Self::South => Self::East,
            Self::East => Self::North,
            Self::Up => Self::Up,
        }
    }

    const fn opposite(self) -> Self {
        match self {
            Self::North => Self::South,
            Self::South => Self::North,
            Self::West => Self::East,
            Self::East => Self::West,
            Self::Up => Self::Up,
        }
    }

    const fn rotate(self, rotation: Rotation) -> Self {
        match rotation {
            Rotation::None => self,
            Rotation::Clockwise90 => self.clockwise(),
            Rotation::Rotate180 => self.opposite(),
            Rotation::CounterClockwise90 => self.counterclockwise(),
        }
    }
}

trait RotateDirection {
    fn rotate(self, direction: Direction) -> Direction;
}

impl RotateDirection for Rotation {
    fn rotate(self, direction: Direction) -> Direction {
        direction.rotate(self)
    }
}

const fn offset(position: Vector3<i32>, x: i32, y: i32, z: i32) -> Vector3<i32> {
    Vector3::new(position.x + x, position.y + y, position.z + z)
}

const fn relative(position: Vector3<i32>, direction: Direction, distance: i32) -> Vector3<i32> {
    offset(
        position,
        direction.step_x() * distance,
        0,
        direction.step_z() * distance,
    )
}

struct MansionTemplatePiece {
    template: TemplatePiece,
}

impl MansionTemplatePiece {
    fn new(descriptor: &PieceDescriptor) -> Option<Self> {
        TemplatePiece::new(
            StructurePieceType::WoodlandMansion,
            &format!("woodland_mansion/{}", descriptor.template),
            StructurePlaceSettings::new()
                .set_ignore_entities(true)
                .set_rotation(descriptor.rotation)
                .set_mirror(descriptor.mirror)
                .add_processor(StructureProcessor::ignore_structure_blocks()),
            descriptor.position,
        )
        .map(|template| Self { template })
    }
}

impl TemplateStructurePiece for MansionTemplatePiece {
    fn template_piece(&self) -> &TemplatePiece {
        &self.template
    }

    fn template_piece_mut(&mut self) -> &mut TemplatePiece {
        &mut self.template
    }

    fn handle_data_marker(
        &mut self,
        marker: &str,
        pos: Vector3<i32>,
        level: &mut dyn BlockPlacer,
        random: &mut RandomGenerator,
    ) {
        if let Some(facing) = marker.strip_prefix("Chest") {
            let facing = match facing {
                "West" => HorizontalFacing::West,
                "East" => HorizontalFacing::East,
                "South" => HorizontalFacing::South,
                _ => HorizontalFacing::North,
            };
            if level.get_block_state(&pos).to_block_id() != Block::CHEST.id {
                let mut chest = ChestLikeProperties::default(&Block::CHEST);
                chest.facing = facing;
                let chest = chest.to_state_id(&Block::CHEST);
                let rotation = self.template.place_settings.rotation;
                level.set_block_state(&pos, chest.rotate(rotation));
                set_block_entity_loot_table(level, random, pos, LOOT_TABLE);
            }
            return;
        }

        let (entity, count) = match marker {
            "Mage" => ("minecraft:evoker", 1),
            "Warrior" => ("minecraft:vindicator", 1),
            "Group of Allays" => (
                "minecraft:allay",
                level.level_random().next_bounded_i32(3) + 1,
            ),
            _ => return,
        };
        let center = pos.to_f64() + Vector3::new(0.5, 0.0, 0.5);
        for _ in 0..count {
            let mut nbt = NbtCompound::new();
            nbt.put_string("id", entity.to_string());
            nbt.put_list(
                "Pos",
                vec![center.x.into(), center.y.into(), center.z.into()],
            );
            nbt.put_bool("PersistenceRequired", true);
            level.add_entity(nbt, true);
        }
        level.set_block_state(&pos, Block::AIR.default_state);
    }
}

struct MansionFoundationPiece {
    piece: StructurePiece,
    mansion_pieces: Vec<BlockBox>,
    y: i32,
}

impl MansionFoundationPiece {
    fn new(mansion_pieces: Vec<BlockBox>) -> Option<Self> {
        let bounding_box = BlockBox::encompass_all(mansion_pieces.iter().copied())?;
        let y = bounding_box.min.y;
        Some(Self {
            piece: StructurePiece::new(StructurePieceType::WoodlandMansion, bounding_box, 0),
            mansion_pieces,
            y,
        })
    }
}

impl StructurePieceBase for MansionFoundationPiece {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn get_structure_piece(&self) -> &StructurePiece {
        &self.piece
    }

    fn get_structure_piece_mut(&mut self) -> &mut StructurePiece {
        &mut self.piece
    }

    /// The rest of vanilla's `WoodlandMansionStructure.afterPlace`.
    fn post_process(
        &mut self,
        level: &mut dyn BlockPlacer,
        _random: &mut RandomGenerator,
        chunk_box: &BlockBox,
        _reference_pos: Vector3<i32>,
    ) {
        let min_x = self.piece.bounding_box.min.x.max(chunk_box.min.x);
        let max_x = self.piece.bounding_box.max.x.min(chunk_box.max.x);
        let min_z = self.piece.bounding_box.min.z.max(chunk_box.min.z);
        let max_z = self.piece.bounding_box.max.z.min(chunk_box.max.z);
        let bottom = level.min_y() + 1;
        for x in min_x..=max_x {
            for z in min_z..=max_z {
                let position = Vector3::new(x, self.y, z);
                if level.get_block_state(&position).to_state().is_air()
                    || !self
                        .mansion_pieces
                        .iter()
                        .any(|piece| piece.contains_pos(&position))
                {
                    continue;
                }
                for y in (bottom..self.y).rev() {
                    let pos = Vector3::new(x, y, z);
                    let state = level.get_block_state(&pos).to_state();
                    if !state.is_air() && !state.is_liquid_block() {
                        break;
                    }
                    level.set_block_state(&pos, Block::COBBLESTONE.default_state);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use puffkin_data::dimension::Dimension;
    use puffkin_util::{math::position::BlockPos, random::legacy_rand::LegacyRand};

    use crate::generation::structure::{state::GenerationHeights, structures::HeightSampler};

    use super::*;

    struct RecordingHeightSampler {
        calls: Vec<(i32, i32)>,
        heights: std::vec::IntoIter<i32>,
    }

    impl HeightSampler for RecordingHeightSampler {
        fn estimate_height(&mut self, block_x: i32, block_z: i32) -> i32 {
            self.calls.push((block_x, block_z));
            self.heights.next().unwrap()
        }
    }

    #[test]
    fn start_position_uses_java_five_by_five_corner_sampling() {
        let seed = 42;
        let mut expected_random = RandomGenerator::Legacy(LegacyRand::from_seed(seed));
        let rotation = Rotation::from_index(expected_random.next_bounded_i32(4) as u8);
        let (offset_x, offset_z) = match rotation {
            Rotation::None => (5, 5),
            Rotation::Clockwise90 => (-5, 5),
            Rotation::Rotate180 => (-5, -5),
            Rotation::CounterClockwise90 => (5, -5),
        };
        let mut sampler = RecordingHeightSampler {
            calls: Vec::new(),
            heights: vec![74, 70, 72, 73].into_iter(),
        };
        let position = MansionGenerator
            .get_structure_position(StructureGeneratorContext {
                seed: seed as i64,
                chunk_x: 3,
                chunk_z: -2,
                random: RandomGenerator::Legacy(LegacyRand::from_seed(seed)),
                heights: GenerationHeights::of_dimension(&Dimension::OVERWORLD),
                height_sampler: Some(&mut sampler),
                structure_key: None,
            })
            .unwrap();
        let x = 3 * 16 + 7;
        let z = -2 * 16 + 7;
        assert_eq!(position.start_pos, BlockPos::new(x, 69, z));
        assert_eq!(
            sampler.calls,
            [
                (x, z),
                (x, z + offset_z),
                (x + offset_x, z),
                (x + offset_x, z + offset_z),
            ]
        );
    }
}
