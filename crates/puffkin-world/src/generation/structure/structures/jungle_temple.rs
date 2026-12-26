use std::sync::Arc;

use puffkin_data::{
    Block, BlockState,
    block_properties::{
        AttachFace, EastRedstone, Facing, HorizontalFacing, LeverLikeProperties, NorthRedstone,
        RedstoneWireLikeProperties, RepeaterLikeProperties, SouthRedstone,
        StickyPistonLikeProperties, TripwireHookLikeProperties, TripwireLikeProperties,
        VineLikeProperties, WestRedstone, WhiteWoolStairsLikeProperties,
    },
};
use puffkin_util::{
    BlockDirection,
    math::{block_box::BlockBox, vector3::Vector3},
    random::{RandomGenerator, RandomImpl},
};

use crate::generation::{
    positions::chunk_pos::{start_block_x, start_block_z},
    structure::{
        piece::StructurePieceType,
        shiftable_piece::ShiftableStructurePiece,
        structures::{
            BlockRandomizer, StructureGenerator, StructureGeneratorContext, StructurePiece,
            StructurePieceBase, StructurePiecesCollector, StructurePosition,
        },
        template::BlockPlacer,
    },
};

const WIDTH: i32 = 12;
const HEIGHT: i32 = 10;
const DEPTH: i32 = 15;
const CHEST_LOOT: &str = "minecraft:chests/jungle_temple";
const DISPENSER_LOOT: &str = "minecraft:chests/jungle_temple_dispenser";

pub struct JungleTempleGenerator;

impl StructureGenerator for JungleTempleGenerator {
    fn get_structure_position(
        &self,
        mut context: StructureGeneratorContext<'_>,
    ) -> Option<StructurePosition> {
        let start_pos = context.single_piece_start(WIDTH, DEPTH)?;
        let facing = BlockDirection::get_random_horizontal_direction(&mut context.random);
        let mut shiftable = ShiftableStructurePiece::new(
            StructurePieceType::JungleTemple,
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
        collector.add_piece(Box::new(JungleTemplePiece {
            shiftable,
            placed_main_chest: false,
            placed_hidden_chest: false,
            placed_trap_1: false,
            placed_trap_2: false,
        }));

        Some(StructurePosition {
            start_pos,
            collector: Arc::new(collector.into()),
        })
    }
}

pub struct JungleTemplePiece {
    shiftable: ShiftableStructurePiece,
    placed_main_chest: bool,
    placed_hidden_chest: bool,
    placed_trap_1: bool,
    placed_trap_2: bool,
}

impl StructurePieceBase for JungleTemplePiece {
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
        if !self.shiftable.adjust_to_average_height(level, chunk_box) {
            return;
        }
        let bb = chunk_box;
        let piece = &self.shiftable.piece;
        let air = Block::AIR.default_state;
        let mossy_cobblestone = Block::MOSSY_COBBLESTONE.default_state;
        let tripwire_ew =
            Self::attached_tripwire_bidirectional(HorizontalFacing::East, HorizontalFacing::West);
        let tripwire_ns =
            Self::attached_tripwire_bidirectional(HorizontalFacing::North, HorizontalFacing::South);
        let redstone_wire_up = {
            let mut props = RedstoneWireLikeProperties::default(&Block::REDSTONE_WIRE);
            props.south = SouthRedstone::Up;
            props.north = NorthRedstone::Side;
            BlockState::from_id(props.to_state_id(&Block::REDSTONE_WIRE))
        };
        let redstone_wire_cross = {
            let mut props = RedstoneWireLikeProperties::default(&Block::REDSTONE_WIRE);
            props.north = NorthRedstone::Side;
            props.south = SouthRedstone::Side;
            props.east = EastRedstone::Side;
            props.west = WestRedstone::Side;
            BlockState::from_id(props.to_state_id(&Block::REDSTONE_WIRE))
        };
        let repeater = {
            let mut props = RepeaterLikeProperties::default(&Block::REPEATER);
            props.facing = HorizontalFacing::North;
            BlockState::from_id(props.to_state_id(&Block::REPEATER))
        };

        for (from, to) in [
            ([0, -4, 0], [WIDTH - 1, 0, DEPTH - 1]),
            ([2, 1, 2], [9, 2, 2]),
            ([2, 1, 12], [9, 2, 12]),
            ([2, 1, 3], [2, 2, 11]),
            ([9, 1, 3], [9, 2, 11]),
            ([1, 3, 1], [10, 6, 1]),
            ([1, 3, 13], [10, 6, 13]),
            ([1, 3, 2], [1, 6, 12]),
            ([10, 3, 2], [10, 6, 12]),
            ([2, 3, 2], [9, 3, 12]),
            ([2, 6, 2], [9, 6, 12]),
            ([3, 7, 3], [8, 7, 11]),
            ([4, 8, 4], [7, 8, 10]),
        ] {
            Self::fill_stones(piece, level, random, bb, from, to);
        }
        for (from, to) in [
            ([3, 1, 3], [8, 2, 11]),
            ([4, 3, 6], [7, 3, 9]),
            ([2, 4, 2], [9, 5, 12]),
            ([4, 6, 5], [7, 6, 9]),
            ([5, 7, 6], [6, 7, 8]),
            ([5, 1, 2], [6, 2, 2]),
            ([5, 2, 12], [6, 2, 12]),
            ([5, 5, 1], [6, 5, 1]),
            ([5, 5, 13], [6, 5, 13]),
        ] {
            Self::fill_air(piece, level, bb, from, to);
        }
        piece.add_block(level, air, 1, 5, 5, bb);
        piece.add_block(level, air, 10, 5, 5, bb);
        piece.add_block(level, air, 1, 5, 9, bb);
        piece.add_block(level, air, 10, 5, 9, bb);
        for z in [0, 14] {
            Self::fill_stones(piece, level, random, bb, [2, 4, z], [2, 5, z]);
            Self::fill_stones(piece, level, random, bb, [4, 4, z], [4, 5, z]);
            Self::fill_stones(piece, level, random, bb, [7, 4, z], [7, 5, z]);
            Self::fill_stones(piece, level, random, bb, [9, 4, z], [9, 5, z]);
        }
        Self::fill_stones(piece, level, random, bb, [5, 6, 0], [6, 6, 0]);
        for x in [0, 11] {
            for z in (2..=12).step_by(2) {
                Self::fill_stones(piece, level, random, bb, [x, 4, z], [x, 5, z]);
            }
            Self::fill_stones(piece, level, random, bb, [x, 6, 5], [x, 6, 5]);
            Self::fill_stones(piece, level, random, bb, [x, 6, 9], [x, 6, 9]);
        }
        for (from, to) in [
            ([2, 7, 2], [2, 9, 2]),
            ([9, 7, 2], [9, 9, 2]),
            ([2, 7, 12], [2, 9, 12]),
            ([9, 7, 12], [9, 9, 12]),
            ([4, 9, 4], [4, 9, 4]),
            ([7, 9, 4], [7, 9, 4]),
            ([4, 9, 10], [4, 9, 10]),
            ([7, 9, 10], [7, 9, 10]),
            ([5, 9, 7], [6, 9, 7]),
        ] {
            Self::fill_stones(piece, level, random, bb, from, to);
        }
        let east_stairs = Self::cobblestone_stairs(HorizontalFacing::East);
        let west_stairs = Self::cobblestone_stairs(HorizontalFacing::West);
        let south_stairs = Self::cobblestone_stairs(HorizontalFacing::South);
        let north_stairs = Self::cobblestone_stairs(HorizontalFacing::North);
        piece.add_block(level, north_stairs, 5, 9, 6, bb);
        piece.add_block(level, north_stairs, 6, 9, 6, bb);
        piece.add_block(level, south_stairs, 5, 9, 8, bb);
        piece.add_block(level, south_stairs, 6, 9, 8, bb);
        piece.add_block(level, north_stairs, 4, 0, 0, bb);
        piece.add_block(level, north_stairs, 5, 0, 0, bb);
        piece.add_block(level, north_stairs, 6, 0, 0, bb);
        piece.add_block(level, north_stairs, 7, 0, 0, bb);
        piece.add_block(level, north_stairs, 4, 1, 8, bb);
        piece.add_block(level, north_stairs, 4, 2, 9, bb);
        piece.add_block(level, north_stairs, 4, 3, 10, bb);
        piece.add_block(level, north_stairs, 7, 1, 8, bb);
        piece.add_block(level, north_stairs, 7, 2, 9, bb);
        piece.add_block(level, north_stairs, 7, 3, 10, bb);
        for (from, to) in [
            ([4, 1, 9], [4, 1, 9]),
            ([7, 1, 9], [7, 1, 9]),
            ([4, 1, 10], [7, 2, 10]),
            ([5, 4, 5], [6, 4, 5]),
        ] {
            Self::fill_stones(piece, level, random, bb, from, to);
        }
        piece.add_block(level, east_stairs, 4, 4, 5, bb);
        piece.add_block(level, west_stairs, 7, 4, 5, bb);
        for i in 0..4 {
            piece.add_block(level, south_stairs, 5, 0 - i, 6 + i, bb);
            piece.add_block(level, south_stairs, 6, 0 - i, 6 + i, bb);
            Self::fill_air(piece, level, bb, [5, 0 - i, 7 + i], [6, 0 - i, 9 + i]);
        }
        Self::fill_air(piece, level, bb, [1, -3, 12], [10, -1, 13]);
        Self::fill_air(piece, level, bb, [1, -3, 1], [3, -1, 13]);
        Self::fill_air(piece, level, bb, [1, -3, 1], [9, -1, 5]);
        for z in (1..=13).step_by(2) {
            Self::fill_stones(piece, level, random, bb, [1, -3, z], [1, -2, z]);
        }
        for z in (2..=12).step_by(2) {
            Self::fill_stones(piece, level, random, bb, [1, -1, z], [3, -1, z]);
        }
        for (from, to) in [
            ([2, -2, 1], [5, -2, 1]),
            ([7, -2, 1], [9, -2, 1]),
            ([6, -3, 1], [6, -3, 1]),
            ([6, -1, 1], [6, -1, 1]),
        ] {
            Self::fill_stones(piece, level, random, bb, from, to);
        }
        piece.add_block(
            level,
            Self::attached_tripwire_hook_facing(HorizontalFacing::East),
            1,
            -3,
            8,
            bb,
        );
        piece.add_block(
            level,
            Self::attached_tripwire_hook_facing(HorizontalFacing::West),
            4,
            -3,
            8,
            bb,
        );
        piece.add_block(level, tripwire_ew, 2, -3, 8, bb);
        piece.add_block(level, tripwire_ew, 3, -3, 8, bb);
        let redstone_wire_ns =
            Self::redstone_wire_bidirectional(HorizontalFacing::North, HorizontalFacing::South);
        piece.add_block(level, redstone_wire_ns, 5, -3, 7, bb);
        piece.add_block(level, redstone_wire_ns, 5, -3, 6, bb);
        piece.add_block(level, redstone_wire_ns, 5, -3, 5, bb);
        piece.add_block(level, redstone_wire_ns, 5, -3, 4, bb);
        piece.add_block(level, redstone_wire_ns, 5, -3, 3, bb);
        piece.add_block(level, redstone_wire_ns, 5, -3, 2, bb);
        piece.add_block(
            level,
            Self::redstone_wire_bidirectional(HorizontalFacing::North, HorizontalFacing::West),
            5,
            -3,
            1,
            bb,
        );
        piece.add_block(
            level,
            Self::redstone_wire_bidirectional(HorizontalFacing::East, HorizontalFacing::West),
            4,
            -3,
            1,
            bb,
        );
        piece.add_block(level, mossy_cobblestone, 3, -3, 1, bb);
        if !self.placed_trap_1 {
            self.placed_trap_1 =
                piece.add_dispenser(level, bb, random, 3, -2, 1, Facing::North, DISPENSER_LOOT);
        }
        piece.add_block(level, Self::vine_facing(Facing::South), 3, -2, 2, bb);
        piece.add_block(
            level,
            Self::attached_tripwire_hook_facing(HorizontalFacing::North),
            7,
            -3,
            1,
            bb,
        );
        piece.add_block(
            level,
            Self::attached_tripwire_hook_facing(HorizontalFacing::South),
            7,
            -3,
            5,
            bb,
        );
        piece.add_block(level, tripwire_ns, 7, -3, 2, bb);
        piece.add_block(level, tripwire_ns, 7, -3, 3, bb);
        piece.add_block(level, tripwire_ns, 7, -3, 4, bb);
        piece.add_block(
            level,
            Self::redstone_wire_bidirectional(HorizontalFacing::East, HorizontalFacing::West),
            8,
            -3,
            6,
            bb,
        );
        piece.add_block(
            level,
            Self::redstone_wire_bidirectional(HorizontalFacing::West, HorizontalFacing::South),
            9,
            -3,
            6,
            bb,
        );
        piece.add_block(level, redstone_wire_up, 9, -3, 5, bb);
        piece.add_block(level, mossy_cobblestone, 9, -3, 4, bb);
        piece.add_block(level, redstone_wire_ns, 9, -2, 4, bb);
        if !self.placed_trap_2 {
            self.placed_trap_2 =
                piece.add_dispenser(level, bb, random, 9, -2, 3, Facing::West, DISPENSER_LOOT);
        }
        piece.add_block(level, Self::vine_facing(Facing::East), 8, -1, 3, bb);
        piece.add_block(level, Self::vine_facing(Facing::East), 8, -2, 3, bb);
        if !self.placed_main_chest {
            self.placed_main_chest = piece.add_chest(level, bb, random, 8, -3, 3, CHEST_LOOT);
        }
        piece.add_block(level, mossy_cobblestone, 9, -3, 2, bb);
        piece.add_block(level, mossy_cobblestone, 8, -3, 1, bb);
        piece.add_block(level, mossy_cobblestone, 4, -3, 5, bb);
        piece.add_block(level, mossy_cobblestone, 5, -2, 5, bb);
        piece.add_block(level, mossy_cobblestone, 5, -1, 5, bb);
        piece.add_block(level, mossy_cobblestone, 6, -3, 5, bb);
        piece.add_block(level, mossy_cobblestone, 7, -2, 5, bb);
        piece.add_block(level, mossy_cobblestone, 7, -1, 5, bb);
        piece.add_block(level, mossy_cobblestone, 8, -3, 5, bb);
        Self::fill_stones(piece, level, random, bb, [9, -1, 1], [9, -1, 5]);
        Self::fill_air(piece, level, bb, [8, -3, 8], [10, -1, 10]);
        piece.add_block(
            level,
            Block::CHISELED_STONE_BRICKS.default_state,
            8,
            -2,
            11,
            bb,
        );
        piece.add_block(
            level,
            Block::CHISELED_STONE_BRICKS.default_state,
            9,
            -2,
            11,
            bb,
        );
        piece.add_block(
            level,
            Block::CHISELED_STONE_BRICKS.default_state,
            10,
            -2,
            11,
            bb,
        );
        let lever = {
            let mut props = LeverLikeProperties::default(&Block::LEVER);
            props.facing = HorizontalFacing::North;
            props.face = AttachFace::Wall;
            BlockState::from_id(props.to_state_id(&Block::LEVER))
        };
        piece.add_block(level, lever, 8, -2, 12, bb);
        piece.add_block(level, lever, 9, -2, 12, bb);
        piece.add_block(level, lever, 10, -2, 12, bb);
        Self::fill_stones(piece, level, random, bb, [8, -3, 8], [8, -3, 10]);
        Self::fill_stones(piece, level, random, bb, [10, -3, 8], [10, -3, 10]);
        piece.add_block(level, mossy_cobblestone, 10, -2, 9, bb);
        piece.add_block(level, redstone_wire_ns, 8, -2, 9, bb);
        piece.add_block(level, redstone_wire_ns, 8, -2, 10, bb);
        piece.add_block(level, redstone_wire_cross, 10, -1, 9, bb);
        piece.add_block(level, Self::sticky_piston_facing(Facing::Up), 9, -2, 8, bb);
        piece.add_block(
            level,
            Self::sticky_piston_facing(Facing::West),
            10,
            -2,
            8,
            bb,
        );
        piece.add_block(
            level,
            Self::sticky_piston_facing(Facing::West),
            10,
            -1,
            8,
            bb,
        );
        piece.add_block(level, repeater, 10, -2, 10, bb);
        if !self.placed_hidden_chest {
            self.placed_hidden_chest = piece.add_chest(level, bb, random, 9, -3, 10, CHEST_LOOT);
        }
    }
}

const fn set_side_dir(props: &mut RedstoneWireLikeProperties, facing: HorizontalFacing) {
    match facing {
        HorizontalFacing::North => props.north = NorthRedstone::Side,
        HorizontalFacing::South => props.south = SouthRedstone::Side,
        HorizontalFacing::East => props.east = EastRedstone::Side,
        HorizontalFacing::West => props.west = WestRedstone::Side,
    }
}
impl JungleTemplePiece {
    fn fill_stones(
        piece: &StructurePiece,
        level: &mut dyn BlockPlacer,
        random: &mut RandomGenerator,
        bb: &BlockBox,
        [x0, y0, z0]: [i32; 3],
        [x1, y1, z1]: [i32; 3],
    ) {
        piece.fill_outline_random(
            x0,
            y0,
            z0,
            x1,
            y1,
            z1,
            &MossStoneSelector,
            level,
            false,
            random,
            bb,
        );
    }

    fn fill_air(
        piece: &StructurePiece,
        level: &mut dyn BlockPlacer,
        bb: &BlockBox,
        [x0, y0, z0]: [i32; 3],
        [x1, y1, z1]: [i32; 3],
    ) {
        let air = Block::AIR.default_state;
        piece.fill(level, bb, x0, y0, z0, x1, y1, z1, air);
    }

    fn cobblestone_stairs(facing: HorizontalFacing) -> &'static BlockState {
        let mut props = WhiteWoolStairsLikeProperties::default(&Block::COBBLESTONE_STAIRS);
        props.facing = facing;
        BlockState::from_id(props.to_state_id(&Block::COBBLESTONE_STAIRS))
    }
    fn redstone_wire_bidirectional(
        facing_one: HorizontalFacing,
        facing_two: HorizontalFacing,
    ) -> &'static BlockState {
        let mut props = RedstoneWireLikeProperties::default(&Block::REDSTONE_WIRE);
        set_side_dir(&mut props, facing_one);
        set_side_dir(&mut props, facing_two);
        BlockState::from_id(props.to_state_id(&Block::REDSTONE_WIRE))
    }
    fn attached_tripwire_bidirectional(
        facing_one: HorizontalFacing,
        facing_two: HorizontalFacing,
    ) -> &'static BlockState {
        let mut props = TripwireLikeProperties::default(&Block::TRIPWIRE);
        match facing_one {
            HorizontalFacing::North => props.north = true,
            HorizontalFacing::South => props.south = true,
            HorizontalFacing::East => props.east = true,
            HorizontalFacing::West => props.west = true,
        }

        match facing_two {
            HorizontalFacing::North => props.north = true,
            HorizontalFacing::South => props.south = true,
            HorizontalFacing::East => props.east = true,
            HorizontalFacing::West => props.west = true,
        }
        props.attached = true;
        BlockState::from_id(props.to_state_id(&Block::TRIPWIRE))
    }
    fn sticky_piston_facing(facing: Facing) -> &'static BlockState {
        let mut props = StickyPistonLikeProperties::default(&Block::STICKY_PISTON);
        props.facing = facing;
        BlockState::from_id(props.to_state_id(&Block::STICKY_PISTON))
    }
    fn vine_facing(facing: Facing) -> &'static BlockState {
        let mut props = VineLikeProperties::default(&Block::VINE);
        match facing {
            Facing::North => props.north = true,
            Facing::East => props.east = true,
            Facing::West => props.west = true,
            Facing::South => props.south = true,
            Facing::Up => props.up = true,
            Facing::Down => {}
        }
        BlockState::from_id(props.to_state_id(&Block::VINE))
    }
    fn attached_tripwire_hook_facing(facing: HorizontalFacing) -> &'static BlockState {
        let mut props = TripwireHookLikeProperties::default(&Block::TRIPWIRE_HOOK);
        props.facing = facing;
        props.attached = true;
        BlockState::from_id(props.to_state_id(&Block::TRIPWIRE_HOOK))
    }
}

struct MossStoneSelector;

impl BlockRandomizer for MossStoneSelector {
    fn get_block(&self, random: &mut RandomGenerator, _is_border: bool) -> &BlockState {
        if random.next_f32() < 0.4 {
            Block::COBBLESTONE.default_state
        } else {
            Block::MOSSY_COBBLESTONE.default_state
        }
    }
}
