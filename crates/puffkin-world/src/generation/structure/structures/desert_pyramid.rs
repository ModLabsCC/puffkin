use std::sync::Arc;

use puffkin_data::{
    Block, BlockState,
    block_properties::{HorizontalFacing, WhiteWoolStairsLikeProperties},
};
use puffkin_util::{
    BlockDirection,
    math::{block_box::BlockBox, position::BlockPos, vector3::Vector3},
    random::{RandomDeriverImpl, RandomGenerator, RandomImpl, legacy_rand::LegacyRand},
};

use crate::generation::{
    positions::chunk_pos::{start_block_x, start_block_z},
    structure::{
        piece::StructurePieceType,
        shiftable_piece::ShiftableStructurePiece,
        structures::{
            StructureGenerator, StructureGeneratorContext, StructurePiece, StructurePieceBase,
            StructurePiecesCollector, StructurePosition,
        },
        template::{BlockPlacer, new_block_entity},
    },
};

const WIDTH: i32 = 21;
const HEIGHT: i32 = 15;
const DEPTH: i32 = 21;
const ROOM_CENTER: [i32; 3] = [16, -4, 13];

pub struct DesertPyramidGenerator;

impl StructureGenerator for DesertPyramidGenerator {
    fn get_structure_position(
        &self,
        mut context: StructureGeneratorContext<'_>,
    ) -> Option<StructurePosition> {
        let start_pos = context.single_piece_start(WIDTH, DEPTH)?;
        let facing = BlockDirection::get_random_horizontal_direction(&mut context.random);
        let mut shiftable = ShiftableStructurePiece::new(
            StructurePieceType::DesertTemple,
            start_block_x(context.chunk_x),
            64,
            start_block_z(context.chunk_z),
            WIDTH,
            HEIGHT,
            DEPTH,
            facing.get_axis(),
        );
        shiftable.piece.set_facing(Some(facing));

        let mut collector = StructurePiecesCollector::default();
        collector.add_piece(Box::new(DesertPyramidPiece {
            shiftable,
            has_placed_chest: [false; 4],
        }));

        Some(StructurePosition {
            start_pos,
            collector: Arc::new(collector.into()),
        })
    }
}

pub struct DesertPyramidPiece {
    shiftable: ShiftableStructurePiece,
    has_placed_chest: [bool; 4],
}

impl DesertPyramidPiece {
    fn sandstone_stairs(facing: HorizontalFacing) -> &'static BlockState {
        let mut props = WhiteWoolStairsLikeProperties::default(&Block::SANDSTONE_STAIRS);
        props.facing = facing;
        BlockState::from_id(props.to_state_id(&Block::SANDSTONE_STAIRS))
    }

    /// Remembers sand that may become suspicious in `place_sand`.
    fn add_sand_box(&self, sand: &mut Vec<Vector3<i32>>, from: [i32; 3], to: [i32; 3]) {
        for y in from[1]..=to[1] {
            for x in from[0]..=to[0] {
                for z in from[2]..=to[2] {
                    sand.push(self.shiftable.piece.offset_pos(x, y, z));
                }
            }
        }
    }

    /// Returns where the roof hides suspicious sand.
    fn place_collapsed_roof(
        &self,
        level: &mut dyn BlockPlacer,
        bb: &BlockBox,
        [x0, y0, z0]: [i32; 3],
        [x1, z1]: [i32; 2],
    ) -> Vector3<i32> {
        let piece = &self.shiftable.piece;
        for x in x0..=x1 {
            for z in z0..=z1 {
                let state = if level.level_random().next_f32() < 0.33 {
                    Block::SANDSTONE.default_state
                } else {
                    Block::SAND.default_state
                };
                piece.add_block(level, state, x, y0, z, bb);
            }
        }

        let mut random = random_at(level, piece.offset_pos(x0, y0, z0));
        let x = x0 + random.next_bounded_i32(x1 - x0 + 1);
        let z = z0 + random.next_bounded_i32(z1 - z0 + 1);
        piece.offset_pos(x, y0, z)
    }

    /// Vanilla `DesertPyramidStructure.afterPlace`.
    fn place_sand(&self, level: &mut dyn BlockPlacer, bb: &BlockBox, mut sand: Vec<Vector3<i32>>) {
        sand.sort_unstable_by_key(|pos| (pos.y, pos.z, pos.x));
        sand.dedup();
        let mut random = random_at(level, self.shiftable.piece.bounding_box.get_center());
        random.shuffle(&mut sand);
        let suspicious = 5 + random.next_bounded_i32(3) as usize;
        for (index, pos) in sand.into_iter().enumerate() {
            if index < suspicious {
                place_suspicious_sand(level, bb, pos);
            } else if bb.contains_pos(&pos) {
                level.set_block_state(&pos, Block::SAND.default_state);
            }
        }
    }

    fn add_cellar(&self, level: &mut dyn BlockPlacer, bb: &BlockBox) {
        self.add_cellar_stairs(level, bb);
        let mut sand = Vec::new();
        let roof_pos = self.add_cellar_room(level, bb, &mut sand);
        place_suspicious_sand(level, bb, roof_pos);
        self.place_sand(level, bb, sand);
    }

    fn add_cellar_stairs(&self, level: &mut dyn BlockPlacer, bb: &BlockBox) {
        let piece = &self.shiftable.piece;
        let west_stairs = Self::sandstone_stairs(HorizontalFacing::West);
        piece.add_block(level, west_stairs, 13, -1, 17, bb);
        piece.add_block(level, west_stairs, 14, -2, 17, bb);
        piece.add_block(level, west_stairs, 15, -3, 17, bb);

        let sand = Block::SAND.default_state;
        let sandstone = Block::SANDSTONE.default_state;
        let [x, y, z] = ROOM_CENTER;
        let (first, second) = if level.level_random().next_bool() {
            (sand, sandstone)
        } else {
            (sandstone, sand)
        };

        piece.fill(level, bb, x - 4, y + 4, z + 4, x, y + 4, z + 4, sand);
        piece.add_block(level, sand, x - 2, y + 3, z + 4, bb);
        piece.add_block(level, first, x - 1, y + 3, z + 4, bb);
        piece.add_block(level, second, x, y + 3, z + 4, bb);
        piece.add_block(level, sand, x - 1, y + 2, z + 4, bb);
        piece.add_block(level, sandstone, x, y + 2, z + 4, bb);
        piece.add_block(level, sand, x, y + 1, z + 4, bb);
    }

    #[expect(clippy::too_many_lines)]
    fn add_cellar_room(
        &self,
        level: &mut dyn BlockPlacer,
        bb: &BlockBox,
        sand: &mut Vec<Vector3<i32>>,
    ) -> Vector3<i32> {
        let piece = &self.shiftable.piece;
        let [x, y, z] = ROOM_CENTER;
        let cut = Block::CUT_SANDSTONE.default_state;
        let chiseled = Block::CHISELED_SANDSTONE.default_state;
        let orange = Block::ORANGE_TERRACOTTA.default_state;
        let blue = Block::BLUE_TERRACOTTA.default_state;
        piece.fill_with_outline(
            level,
            bb,
            true,
            x - 3,
            y + 1,
            z - 3,
            x - 3,
            y + 1,
            z + 2,
            cut,
            cut,
        );
        piece.fill_with_outline(
            level,
            bb,
            true,
            x + 3,
            y + 1,
            z - 3,
            x + 3,
            y + 1,
            z + 2,
            cut,
            cut,
        );
        piece.fill_with_outline(
            level,
            bb,
            true,
            x - 3,
            y + 1,
            z - 3,
            x + 3,
            y + 1,
            z - 2,
            cut,
            cut,
        );
        piece.fill_with_outline(
            level,
            bb,
            true,
            x - 3,
            y + 1,
            z + 3,
            x + 3,
            y + 1,
            z + 3,
            cut,
            cut,
        );
        piece.fill_with_outline(
            level,
            bb,
            true,
            x - 3,
            y + 2,
            z - 3,
            x - 3,
            y + 2,
            z + 2,
            chiseled,
            chiseled,
        );
        piece.fill_with_outline(
            level,
            bb,
            true,
            x + 3,
            y + 2,
            z - 3,
            x + 3,
            y + 2,
            z + 2,
            chiseled,
            chiseled,
        );
        piece.fill_with_outline(
            level,
            bb,
            true,
            x - 3,
            y + 2,
            z - 3,
            x + 3,
            y + 2,
            z - 2,
            chiseled,
            chiseled,
        );
        piece.fill_with_outline(
            level,
            bb,
            true,
            x - 3,
            y + 2,
            z + 3,
            x + 3,
            y + 2,
            z + 3,
            chiseled,
            chiseled,
        );
        piece.fill_with_outline(
            level,
            bb,
            true,
            x - 3,
            -1,
            z - 3,
            x - 3,
            -1,
            z + 2,
            cut,
            cut,
        );
        piece.fill_with_outline(
            level,
            bb,
            true,
            x + 3,
            -1,
            z - 3,
            x + 3,
            -1,
            z + 2,
            cut,
            cut,
        );
        piece.fill_with_outline(
            level,
            bb,
            true,
            x - 3,
            -1,
            z - 3,
            x + 3,
            -1,
            z - 2,
            cut,
            cut,
        );
        piece.fill_with_outline(
            level,
            bb,
            true,
            x - 3,
            -1,
            z + 3,
            x + 3,
            -1,
            z + 3,
            cut,
            cut,
        );

        self.add_sand_box(sand, [x - 2, y + 1, z - 2], [x + 2, y + 3, z + 2]);
        let roof_pos = self.place_collapsed_roof(level, bb, [x - 2, y + 4, z - 2], [x + 2, z + 2]);
        piece.add_block(level, blue, x, y, z, bb);
        piece.add_block(level, orange, x + 1, y, z - 1, bb);
        piece.add_block(level, orange, x + 1, y, z + 1, bb);
        piece.add_block(level, orange, x - 1, y, z - 1, bb);
        piece.add_block(level, orange, x - 1, y, z + 1, bb);
        piece.add_block(level, orange, x + 2, y, z, bb);
        piece.add_block(level, orange, x - 2, y, z, bb);
        piece.add_block(level, orange, x, y, z + 2, bb);
        piece.add_block(level, orange, x, y, z - 2, bb);

        piece.add_block(level, orange, x + 3, y, z, bb);
        self.add_sand_box(sand, [x + 3, y + 1, z], [x + 3, y + 2, z]);
        piece.add_block(level, cut, x + 4, y + 1, z, bb);
        piece.add_block(level, chiseled, x + 4, y + 2, z, bb);

        piece.add_block(level, orange, x - 3, y, z, bb);
        self.add_sand_box(sand, [x - 3, y + 1, z], [x - 3, y + 2, z]);
        piece.add_block(level, cut, x - 4, y + 1, z, bb);
        piece.add_block(level, chiseled, x - 4, y + 2, z, bb);

        piece.add_block(level, orange, x, y, z + 3, bb);
        self.add_sand_box(sand, [x, y + 1, z + 3], [x, y + 2, z + 3]);

        piece.add_block(level, orange, x, y, z - 3, bb);
        self.add_sand_box(sand, [x, y + 1, z - 3], [x, y + 2, z - 3]);
        piece.add_block(level, cut, x, y + 1, z - 4, bb);
        piece.add_block(level, chiseled, x, -2, z - 4, bb);
        roof_pos
    }
}

/// Vanilla `RandomSource.createThreadLocalInstance(level.getSeed()).forkPositional().at(pos)`.
fn random_at(level: &dyn BlockPlacer, pos: Vector3<i32>) -> RandomGenerator {
    RandomGenerator::Legacy(LegacyRand::from_seed(level.world_seed() as u64))
        .next_splitter()
        .split_pos(pos.x, pos.y, pos.z)
}

fn place_suspicious_sand(level: &mut dyn BlockPlacer, bb: &BlockBox, pos: Vector3<i32>) {
    if !bb.contains_pos(&pos) {
        return;
    }
    level.set_block_state(&pos, Block::SUSPICIOUS_SAND.default_state);
    if let Some(mut nbt) = new_block_entity(pos, &Block::SUSPICIOUS_SAND) {
        nbt.put_string(
            "LootTable",
            "minecraft:archaeology/desert_pyramid".to_string(),
        );
        nbt.put_long("LootTableSeed", BlockPos(pos).as_long());
        level.add_block_entity(nbt);
    }
}

impl StructurePieceBase for DesertPyramidPiece {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn get_structure_piece(&self) -> &StructurePiece {
        &self.shiftable.piece
    }

    fn get_structure_piece_mut(&mut self) -> &mut StructurePiece {
        &mut self.shiftable.piece
    }

    #[expect(clippy::too_many_lines)]
    fn post_process(
        &mut self,
        level: &mut dyn BlockPlacer,
        random: &mut RandomGenerator,
        chunk_box: &BlockBox,
        _reference_pos: Vector3<i32>,
    ) {
        let ground_offset = -random.next_bounded_i32(3);
        self.shiftable.adjust_to_min_height(level, ground_offset);

        let piece = &self.shiftable.piece;
        let bb = chunk_box;
        let ss = Block::SANDSTONE.default_state;
        let air = Block::AIR.default_state;
        let cut = Block::CUT_SANDSTONE.default_state;
        let chiseled = Block::CHISELED_SANDSTONE.default_state;
        let orange = Block::ORANGE_TERRACOTTA.default_state;
        let blue = Block::BLUE_TERRACOTTA.default_state;
        let slab = Block::SANDSTONE_SLAB.default_state;

        let north_stairs = Self::sandstone_stairs(HorizontalFacing::North);
        let south_stairs = Self::sandstone_stairs(HorizontalFacing::South);
        let east_stairs = Self::sandstone_stairs(HorizontalFacing::East);
        let west_stairs = Self::sandstone_stairs(HorizontalFacing::West);

        piece.fill_with_outline(level, bb, false, 0, -4, 0, WIDTH - 1, 0, DEPTH - 1, ss, ss);

        for pos in 1..=9 {
            piece.fill_with_outline(
                level,
                bb,
                false,
                pos,
                pos,
                pos,
                WIDTH - 1 - pos,
                pos,
                DEPTH - 1 - pos,
                ss,
                ss,
            );
            piece.fill_with_outline(
                level,
                bb,
                false,
                pos + 1,
                pos,
                pos + 1,
                WIDTH - 2 - pos,
                pos,
                DEPTH - 2 - pos,
                air,
                air,
            );
        }

        for x in 0..WIDTH {
            for z in 0..DEPTH {
                piece.fill_downwards(level, ss, x, -5, z, bb);
            }
        }

        piece.fill_with_outline(level, bb, false, 0, 0, 0, 4, 9, 4, ss, air);
        piece.fill_with_outline(level, bb, false, 1, 10, 1, 3, 10, 3, ss, ss);
        piece.add_block(level, north_stairs, 2, 10, 0, bb);
        piece.add_block(level, south_stairs, 2, 10, 4, bb);
        piece.add_block(level, east_stairs, 0, 10, 2, bb);
        piece.add_block(level, west_stairs, 4, 10, 2, bb);

        piece.fill_with_outline(level, bb, false, WIDTH - 5, 0, 0, WIDTH - 1, 9, 4, ss, air);
        piece.fill_with_outline(level, bb, false, WIDTH - 4, 10, 1, WIDTH - 2, 10, 3, ss, ss);
        piece.add_block(level, north_stairs, WIDTH - 3, 10, 0, bb);
        piece.add_block(level, south_stairs, WIDTH - 3, 10, 4, bb);
        piece.add_block(level, east_stairs, WIDTH - 5, 10, 2, bb);
        piece.add_block(level, west_stairs, WIDTH - 1, 10, 2, bb);

        piece.fill_with_outline(level, bb, false, 8, 0, 0, 12, 4, 4, ss, air);
        piece.fill_with_outline(level, bb, false, 9, 1, 0, 11, 3, 4, air, air);
        piece.add_block(level, cut, 9, 1, 1, bb);
        piece.add_block(level, cut, 9, 2, 1, bb);
        piece.add_block(level, cut, 9, 3, 1, bb);
        piece.add_block(level, cut, 10, 3, 1, bb);
        piece.add_block(level, cut, 11, 3, 1, bb);
        piece.add_block(level, cut, 11, 2, 1, bb);
        piece.add_block(level, cut, 11, 1, 1, bb);

        piece.fill_with_outline(level, bb, false, 4, 1, 1, 8, 3, 3, ss, air);
        piece.fill_with_outline(level, bb, false, 4, 1, 2, 8, 2, 2, air, air);
        piece.fill_with_outline(level, bb, false, 12, 1, 1, 16, 3, 3, ss, air);
        piece.fill_with_outline(level, bb, false, 12, 1, 2, 16, 2, 2, air, air);

        piece.fill_with_outline(level, bb, false, 5, 4, 5, WIDTH - 6, 4, DEPTH - 6, ss, ss);
        piece.fill_with_outline(level, bb, false, 9, 4, 9, 11, 4, 11, air, air);

        piece.fill_with_outline(level, bb, false, 8, 1, 8, 8, 3, 8, cut, cut);
        piece.fill_with_outline(level, bb, false, 12, 1, 8, 12, 3, 8, cut, cut);
        piece.fill_with_outline(level, bb, false, 8, 1, 12, 8, 3, 12, cut, cut);
        piece.fill_with_outline(level, bb, false, 12, 1, 12, 12, 3, 12, cut, cut);

        piece.fill_with_outline(level, bb, false, 1, 1, 5, 4, 4, 11, ss, ss);
        piece.fill_with_outline(level, bb, false, WIDTH - 5, 1, 5, WIDTH - 2, 4, 11, ss, ss);

        piece.fill_with_outline(level, bb, false, 6, 7, 9, 6, 7, 11, ss, ss);
        piece.fill_with_outline(level, bb, false, WIDTH - 7, 7, 9, WIDTH - 7, 7, 11, ss, ss);
        piece.fill_with_outline(level, bb, false, 5, 5, 9, 5, 7, 11, cut, cut);
        piece.fill_with_outline(
            level,
            bb,
            false,
            WIDTH - 6,
            5,
            9,
            WIDTH - 6,
            7,
            11,
            cut,
            cut,
        );

        piece.add_block(level, air, 5, 5, 10, bb);
        piece.add_block(level, air, 5, 6, 10, bb);
        piece.add_block(level, air, 6, 6, 10, bb);
        piece.add_block(level, air, WIDTH - 6, 5, 10, bb);
        piece.add_block(level, air, WIDTH - 6, 6, 10, bb);
        piece.add_block(level, air, WIDTH - 7, 6, 10, bb);

        piece.fill_with_outline(level, bb, false, 2, 4, 4, 2, 6, 4, air, air);
        piece.fill_with_outline(level, bb, false, WIDTH - 3, 4, 4, WIDTH - 3, 6, 4, air, air);
        piece.add_block(level, north_stairs, 2, 4, 5, bb);
        piece.add_block(level, north_stairs, 2, 3, 4, bb);
        piece.add_block(level, north_stairs, WIDTH - 3, 4, 5, bb);
        piece.add_block(level, north_stairs, WIDTH - 3, 3, 4, bb);

        piece.fill_with_outline(level, bb, false, 1, 1, 3, 2, 2, 3, ss, ss);
        piece.fill_with_outline(level, bb, false, WIDTH - 3, 1, 3, WIDTH - 2, 2, 3, ss, ss);
        piece.add_block(level, ss, 1, 1, 2, bb);
        piece.add_block(level, ss, WIDTH - 2, 1, 2, bb);
        piece.add_block(level, slab, 1, 2, 2, bb);
        piece.add_block(level, slab, WIDTH - 2, 2, 2, bb);
        piece.add_block(level, west_stairs, 2, 1, 2, bb);
        piece.add_block(level, east_stairs, WIDTH - 3, 1, 2, bb);

        piece.fill_with_outline(level, bb, false, 4, 3, 5, 4, 3, 17, ss, ss);
        piece.fill_with_outline(level, bb, false, WIDTH - 5, 3, 5, WIDTH - 5, 3, 17, ss, ss);
        piece.fill_with_outline(level, bb, false, 3, 1, 5, 4, 2, 16, air, air);
        piece.fill_with_outline(
            level,
            bb,
            false,
            WIDTH - 6,
            1,
            5,
            WIDTH - 5,
            2,
            16,
            air,
            air,
        );

        for z in (5..=17).step_by(2) {
            piece.add_block(level, cut, 4, 1, z, bb);
            piece.add_block(level, chiseled, 4, 2, z, bb);
            piece.add_block(level, cut, WIDTH - 5, 1, z, bb);
            piece.add_block(level, chiseled, WIDTH - 5, 2, z, bb);
        }

        piece.add_block(level, orange, 10, 0, 7, bb);
        piece.add_block(level, orange, 10, 0, 8, bb);
        piece.add_block(level, orange, 9, 0, 9, bb);
        piece.add_block(level, orange, 11, 0, 9, bb);
        piece.add_block(level, orange, 8, 0, 10, bb);
        piece.add_block(level, orange, 12, 0, 10, bb);
        piece.add_block(level, orange, 7, 0, 10, bb);
        piece.add_block(level, orange, 13, 0, 10, bb);
        piece.add_block(level, orange, 9, 0, 11, bb);
        piece.add_block(level, orange, 11, 0, 11, bb);
        piece.add_block(level, orange, 10, 0, 12, bb);
        piece.add_block(level, orange, 10, 0, 13, bb);
        piece.add_block(level, blue, 10, 0, 10, bb);

        for x in [0, WIDTH - 1] {
            piece.add_block(level, cut, x, 2, 1, bb);
            piece.add_block(level, orange, x, 2, 2, bb);
            piece.add_block(level, cut, x, 2, 3, bb);
            piece.add_block(level, cut, x, 3, 1, bb);
            piece.add_block(level, orange, x, 3, 2, bb);
            piece.add_block(level, cut, x, 3, 3, bb);
            piece.add_block(level, orange, x, 4, 1, bb);
            piece.add_block(level, chiseled, x, 4, 2, bb);
            piece.add_block(level, orange, x, 4, 3, bb);
            piece.add_block(level, cut, x, 5, 1, bb);
            piece.add_block(level, orange, x, 5, 2, bb);
            piece.add_block(level, cut, x, 5, 3, bb);
            piece.add_block(level, orange, x, 6, 1, bb);
            piece.add_block(level, chiseled, x, 6, 2, bb);
            piece.add_block(level, orange, x, 6, 3, bb);
            piece.add_block(level, orange, x, 7, 1, bb);
            piece.add_block(level, orange, x, 7, 2, bb);
            piece.add_block(level, orange, x, 7, 3, bb);
            piece.add_block(level, cut, x, 8, 1, bb);
            piece.add_block(level, cut, x, 8, 2, bb);
            piece.add_block(level, cut, x, 8, 3, bb);
        }

        for x in [2, WIDTH - 3] {
            piece.add_block(level, cut, x - 1, 2, 0, bb);
            piece.add_block(level, orange, x, 2, 0, bb);
            piece.add_block(level, cut, x + 1, 2, 0, bb);
            piece.add_block(level, cut, x - 1, 3, 0, bb);
            piece.add_block(level, orange, x, 3, 0, bb);
            piece.add_block(level, cut, x + 1, 3, 0, bb);
            piece.add_block(level, orange, x - 1, 4, 0, bb);
            piece.add_block(level, chiseled, x, 4, 0, bb);
            piece.add_block(level, orange, x + 1, 4, 0, bb);
            piece.add_block(level, cut, x - 1, 5, 0, bb);
            piece.add_block(level, orange, x, 5, 0, bb);
            piece.add_block(level, cut, x + 1, 5, 0, bb);
            piece.add_block(level, orange, x - 1, 6, 0, bb);
            piece.add_block(level, chiseled, x, 6, 0, bb);
            piece.add_block(level, orange, x + 1, 6, 0, bb);
            piece.add_block(level, orange, x - 1, 7, 0, bb);
            piece.add_block(level, orange, x, 7, 0, bb);
            piece.add_block(level, orange, x + 1, 7, 0, bb);
            piece.add_block(level, cut, x - 1, 8, 0, bb);
            piece.add_block(level, cut, x, 8, 0, bb);
            piece.add_block(level, cut, x + 1, 8, 0, bb);
        }

        piece.fill_with_outline(level, bb, false, 8, 4, 0, 12, 6, 0, cut, cut);
        piece.add_block(level, air, 8, 6, 0, bb);
        piece.add_block(level, air, 12, 6, 0, bb);
        piece.add_block(level, orange, 9, 5, 0, bb);
        piece.add_block(level, chiseled, 10, 5, 0, bb);
        piece.add_block(level, orange, 11, 5, 0, bb);

        piece.fill_with_outline(level, bb, false, 8, -14, 8, 12, -11, 12, cut, cut);
        piece.fill_with_outline(level, bb, false, 8, -10, 8, 12, -10, 12, chiseled, chiseled);
        piece.fill_with_outline(level, bb, false, 8, -9, 8, 12, -9, 12, cut, cut);
        piece.fill_with_outline(level, bb, false, 8, -8, 8, 12, -1, 12, ss, ss);
        piece.fill_with_outline(level, bb, false, 9, -11, 9, 11, -1, 11, air, air);
        piece.add_block(
            level,
            Block::STONE_PRESSURE_PLATE.default_state,
            10,
            -11,
            10,
            bb,
        );
        piece.fill_with_outline(
            level,
            bb,
            false,
            9,
            -13,
            9,
            11,
            -13,
            11,
            Block::TNT.default_state,
            air,
        );

        piece.add_block(level, air, 8, -11, 10, bb);
        piece.add_block(level, air, 8, -10, 10, bb);
        piece.add_block(level, chiseled, 7, -10, 10, bb);
        piece.add_block(level, cut, 7, -11, 10, bb);
        piece.add_block(level, air, 12, -11, 10, bb);
        piece.add_block(level, air, 12, -10, 10, bb);
        piece.add_block(level, chiseled, 13, -10, 10, bb);
        piece.add_block(level, cut, 13, -11, 10, bb);
        piece.add_block(level, air, 10, -11, 8, bb);
        piece.add_block(level, air, 10, -10, 8, bb);
        piece.add_block(level, chiseled, 10, -10, 7, bb);
        piece.add_block(level, cut, 10, -11, 7, bb);
        piece.add_block(level, air, 10, -11, 12, bb);
        piece.add_block(level, air, 10, -10, 12, bb);
        piece.add_block(level, chiseled, 10, -10, 13, bb);
        piece.add_block(level, cut, 10, -11, 13, bb);

        let chests = [(10, 8), (12, 10), (10, 12), (8, 10)];
        for ((x, z), has_placed) in chests.into_iter().zip(&mut self.has_placed_chest) {
            if !*has_placed {
                let loot_table = "minecraft:chests/desert_pyramid";
                *has_placed = piece.add_chest(level, bb, random, x, -11, z, loot_table);
            }
        }

        self.add_cellar(level, bb);
    }
}
