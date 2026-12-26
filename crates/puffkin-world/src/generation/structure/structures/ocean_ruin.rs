use std::sync::Arc;

use puffkin_data::{
    Block, BlockStateId, Mirror, Rotation, block_properties::ChestLikeProperties, fluid::Fluid,
    tag::Taggable,
};
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::{
    HeightMap,
    math::{block_box::BlockBox, int_provider::IntProvider, vector3::Vector3},
    random::{RandomGenerator, RandomImpl},
};

use crate::generation::structure::{
    piece::StructurePieceType,
    structures::{
        StructureGenerator, StructureGeneratorContext, StructurePiecesCollector, StructurePosition,
    },
    template::{
        BlockPlacer, StructurePlaceSettings, StructureProcessor, StructureTemplate, TemplatePiece,
        TemplateStructurePiece,
        processor::{BlockEntityModifier, ProcessorRule, RuleTest},
        set_block_entity_loot_table,
    },
};

const WARM_RUINS: &[&str] = &[
    "underwater_ruin/warm_1",
    "underwater_ruin/warm_2",
    "underwater_ruin/warm_3",
    "underwater_ruin/warm_4",
    "underwater_ruin/warm_5",
    "underwater_ruin/warm_6",
    "underwater_ruin/warm_7",
    "underwater_ruin/warm_8",
];

const BIG_WARM_RUINS: &[&str] = &[
    "underwater_ruin/big_warm_4",
    "underwater_ruin/big_warm_5",
    "underwater_ruin/big_warm_6",
    "underwater_ruin/big_warm_7",
];

const RUINS_BRICK: &[&str] = &[
    "underwater_ruin/brick_1",
    "underwater_ruin/brick_2",
    "underwater_ruin/brick_3",
    "underwater_ruin/brick_4",
    "underwater_ruin/brick_5",
    "underwater_ruin/brick_6",
    "underwater_ruin/brick_7",
    "underwater_ruin/brick_8",
];

const RUINS_CRACKED: &[&str] = &[
    "underwater_ruin/cracked_1",
    "underwater_ruin/cracked_2",
    "underwater_ruin/cracked_3",
    "underwater_ruin/cracked_4",
    "underwater_ruin/cracked_5",
    "underwater_ruin/cracked_6",
    "underwater_ruin/cracked_7",
    "underwater_ruin/cracked_8",
];

const RUINS_MOSSY: &[&str] = &[
    "underwater_ruin/mossy_1",
    "underwater_ruin/mossy_2",
    "underwater_ruin/mossy_3",
    "underwater_ruin/mossy_4",
    "underwater_ruin/mossy_5",
    "underwater_ruin/mossy_6",
    "underwater_ruin/mossy_7",
    "underwater_ruin/mossy_8",
];

const BIG_RUINS_BRICK: &[&str] = &[
    "underwater_ruin/big_brick_1",
    "underwater_ruin/big_brick_2",
    "underwater_ruin/big_brick_3",
    "underwater_ruin/big_brick_8",
];

const BIG_RUINS_CRACKED: &[&str] = &[
    "underwater_ruin/big_cracked_1",
    "underwater_ruin/big_cracked_2",
    "underwater_ruin/big_cracked_3",
    "underwater_ruin/big_cracked_8",
];

const BIG_RUINS_MOSSY: &[&str] = &[
    "underwater_ruin/big_mossy_1",
    "underwater_ruin/big_mossy_2",
    "underwater_ruin/big_mossy_3",
    "underwater_ruin/big_mossy_8",
];

pub struct OceanRuinGenerator {
    pub is_warm: bool,
}

impl StructureGenerator for OceanRuinGenerator {
    fn get_structure_position(
        &self,
        mut context: StructureGeneratorContext<'_>,
    ) -> Option<StructurePosition> {
        let start_x = context.chunk_x << 4;
        let start_z = context.chunk_z << 4;
        let position = Vector3::new(start_x, 90, start_z);

        let start_pos = context.on_top_of_chunk_center(HeightMap::OceanFloorWg);
        let rotation_idx = context.random.next_bounded_i32(4) as u8;
        let rotation = Rotation::from_index(rotation_idx);

        let mut collector = StructurePiecesCollector::default();
        add_pieces(
            &mut collector,
            position,
            rotation,
            &mut context.random,
            self.is_warm,
            0.3,
            0.9,
        );

        Some(StructurePosition {
            start_pos,
            collector: Arc::new(collector.into()),
        })
    }
}

fn add_pieces(
    collector: &mut StructurePiecesCollector,
    position: Vector3<i32>,
    rotation: Rotation,
    random: &mut RandomGenerator,
    is_warm: bool,
    large_probability: f32,
    cluster_probability: f32,
) {
    let is_large = random.next_f32() <= large_probability;
    let base_integrity = if is_large { 0.9 } else { 0.8 };
    add_piece(
        collector,
        position,
        rotation,
        random,
        is_warm,
        is_large,
        base_integrity,
    );
    if is_large && random.next_f32() <= cluster_probability {
        add_cluster_ruins(collector, random, rotation, position, is_warm);
    }
}

fn add_cluster_ruins(
    collector: &mut StructurePiecesCollector,
    random: &mut RandomGenerator,
    rotation: Rotation,
    p: Vector3<i32>,
    is_warm: bool,
) {
    let parent_pos = Vector3::new(p.x, 90, p.z);
    let parent_corner = StructureTemplate::transform_block_pos(
        Vector3::new(15, 0, 15),
        Mirror::None,
        rotation,
        Vector3::new(0, 0, 0),
    ) + parent_pos;

    let parent_bb = BlockBox::new(
        parent_pos.x.min(parent_corner.x),
        parent_pos.y.min(parent_corner.y),
        parent_pos.z.min(parent_corner.z),
        parent_pos.x.max(parent_corner.x),
        parent_pos.y.max(parent_corner.y),
        parent_pos.z.max(parent_corner.z),
    );

    let parent_bottom_left = Vector3::new(
        parent_pos.x.min(parent_corner.x),
        parent_pos.y,
        parent_pos.z.min(parent_corner.z),
    );

    let mut all_positions = generate_cluster_positions(random, parent_bottom_left);
    let ruins_count = random.next_bounded_i32(5) + 4;

    for _ in 0..ruins_count {
        if all_positions.is_empty() {
            break;
        }
        let idx = random.next_bounded_i32(all_positions.len() as i32) as usize;
        let pos = all_positions.remove(idx);
        let next_rotation = Rotation::from_index(random.next_bounded_i32(4) as u8);
        let next_corner = StructureTemplate::transform_block_pos(
            Vector3::new(5, 0, 6),
            Mirror::None,
            next_rotation,
            Vector3::new(0, 0, 0),
        ) + pos;

        let next_bb = BlockBox::new(
            pos.x.min(next_corner.x),
            pos.y.min(next_corner.y),
            pos.z.min(next_corner.z),
            pos.x.max(next_corner.x),
            pos.y.max(next_corner.y),
            pos.z.max(next_corner.z),
        );

        if !next_bb.intersects(&parent_bb) {
            add_piece(collector, pos, next_rotation, random, is_warm, false, 0.8);
        }
    }
}

fn generate_cluster_positions(
    random: &mut RandomGenerator,
    origin: Vector3<i32>,
) -> Vec<Vector3<i32>> {
    vec![
        origin
            + Vector3::new(
                -16 + random.next_bounded_i32(8) + 1,
                0,
                16 + random.next_bounded_i32(7) + 1,
            ),
        origin
            + Vector3::new(
                -16 + random.next_bounded_i32(8) + 1,
                0,
                random.next_bounded_i32(7) + 1,
            ),
        origin
            + Vector3::new(
                -16 + random.next_bounded_i32(8) + 1,
                0,
                -16 + random.next_bounded_i32(5) + 4,
            ),
        origin
            + Vector3::new(
                random.next_bounded_i32(7) + 1,
                0,
                16 + random.next_bounded_i32(7) + 1,
            ),
        origin
            + Vector3::new(
                random.next_bounded_i32(7) + 1,
                0,
                -16 + random.next_bounded_i32(3) + 4,
            ),
        origin
            + Vector3::new(
                16 + random.next_bounded_i32(7) + 1,
                0,
                16 + random.next_bounded_i32(6) + 3,
            ),
        origin
            + Vector3::new(
                16 + random.next_bounded_i32(7) + 1,
                0,
                random.next_bounded_i32(7) + 1,
            ),
        origin
            + Vector3::new(
                16 + random.next_bounded_i32(7) + 1,
                0,
                -16 + random.next_bounded_i32(5) + 4,
            ),
    ]
}

fn add_piece(
    collector: &mut StructurePiecesCollector,
    position: Vector3<i32>,
    rotation: Rotation,
    random: &mut RandomGenerator,
    is_warm: bool,
    is_large: bool,
    base_integrity: f32,
) {
    let mut add = |template_name, integrity| {
        if let Some(piece) = OceanRuinPiece::new(
            template_name,
            position,
            rotation,
            integrity,
            is_warm,
            is_large,
        ) {
            collector.add_piece(Box::new(piece));
        }
    };
    if is_warm {
        let pool = if is_large { BIG_WARM_RUINS } else { WARM_RUINS };
        add(
            pool[random.next_bounded_i32(pool.len() as i32) as usize],
            base_integrity,
        );
    } else {
        let (bricks, cracked, mossy) = if is_large {
            (BIG_RUINS_BRICK, BIG_RUINS_CRACKED, BIG_RUINS_MOSSY)
        } else {
            (RUINS_BRICK, RUINS_CRACKED, RUINS_MOSSY)
        };
        let idx = random.next_bounded_i32(bricks.len() as i32) as usize;
        add(bricks[idx], base_integrity);
        add(cracked[idx], 0.7);
        add(mossy[idx], 0.5);
    }
}

pub struct OceanRuinPiece {
    template: TemplatePiece,
    is_large: bool,
}

impl OceanRuinPiece {
    #[must_use]
    pub fn new(
        template_name: &str,
        position: Vector3<i32>,
        rotation: Rotation,
        integrity: f32,
        is_warm: bool,
        is_large: bool,
    ) -> Option<Self> {
        let settings = StructurePlaceSettings::new()
            .set_rotation(rotation)
            .add_processor(StructureProcessor::BlockRot {
                integrity,
                rottable_blocks: None,
            })
            .add_processor(StructureProcessor::ignore_structure_blocks_and_air())
            .add_processor(suspicious_block_processor(is_warm));
        let template = TemplatePiece::new(
            StructurePieceType::OceanTemple,
            template_name,
            settings,
            position,
        )?;
        Some(Self { template, is_large })
    }

    /// Vanilla `getHeight`: most of a ruin has to stand on the ground.
    fn sink_to_floor(pos: Vector3<i32>, corner: Vector3<i32>, level: &dyn BlockPlacer) -> i32 {
        let top_y = pos.y - 1;
        let mut min_y = 512;
        let mut area = 0;
        for z in pos.z.min(corner.z)..=pos.z.max(corner.z) {
            for x in pos.x.min(corner.x)..=pos.x.max(corner.x) {
                let mut floor_y = top_y;
                while floor_y > level.min_y() + 1
                    && is_above_floor(level.get_block_state(&Vector3::new(x, floor_y, z)))
                {
                    floor_y -= 1;
                }
                min_y = min_y.min(floor_y);
                if floor_y < top_y - 2 {
                    area += 1;
                }
            }
        }

        let width = (pos.x - corner.x).abs();
        if top_y - min_y > 2 && area > width - 2 {
            min_y + 1
        } else {
            pos.y
        }
    }
}

fn is_above_floor(state: BlockStateId) -> bool {
    state.to_state().is_air()
        || state
            .to_block()
            .has_tag(&puffkin_data::tag::Block::MINECRAFT_ICE)
        || is_water(state)
}

fn is_water(state: BlockStateId) -> bool {
    Fluid::fluid_state_of(state)
        .0
        .has_tag(&puffkin_data::tag::Fluid::MINECRAFT_WATER)
}

/// Vanilla `OceanRuinPieces.archyRuleProcessor`.
fn suspicious_block_processor(is_warm: bool) -> StructureProcessor {
    const LIMIT: i32 = 5;
    let (candidate, replacement, loot_table) = if is_warm {
        (
            Block::SAND,
            Block::SUSPICIOUS_SAND,
            "minecraft:archaeology/ocean_ruin_warm",
        )
    } else {
        (
            Block::GRAVEL,
            Block::SUSPICIOUS_GRAVEL,
            "minecraft:archaeology/ocean_ruin_cold",
        )
    };
    let mut rule = ProcessorRule::new(
        RuleTest::BlockMatch(candidate.id),
        replacement.default_state,
    );
    rule.block_entity_modifier = Some(BlockEntityModifier::AppendLoot {
        loot_table: loot_table.to_string(),
    });
    StructureProcessor::Capped {
        limit: IntProvider::Constant(LIMIT),
        delegate: Box::new(StructureProcessor::Rule(vec![rule])),
    }
}

impl TemplateStructurePiece for OceanRuinPiece {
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
        match marker {
            "chest" => {
                let mut chest = ChestLikeProperties::default(&Block::CHEST);
                chest.waterlogged = is_water(level.get_block_state(&pos));
                level.set_block_state(&pos, chest.to_state_id(&Block::CHEST).to_state());
                let loot_table = if self.is_large {
                    "minecraft:chests/underwater_ruin_big"
                } else {
                    "minecraft:chests/underwater_ruin_small"
                };
                set_block_entity_loot_table(level, random, pos, loot_table);
            }
            "drowned" => {
                let mut drowned = NbtCompound::new();
                drowned.put_string("id", "minecraft:drowned".to_string());
                let center = pos.to_f64() + Vector3::new(0.5, 0.0, 0.5);
                drowned.put_list(
                    "Pos",
                    vec![center.x.into(), center.y.into(), center.z.into()],
                );
                drowned.put_bool("PersistenceRequired", true);
                level.add_entity(drowned, true);
                let replacement = if pos.y > level.sea_level() {
                    Block::AIR
                } else {
                    Block::WATER
                };
                level.set_block_state(&pos, replacement.default_state);
            }
            _ => {}
        }
    }

    fn post_process(
        &mut self,
        level: &mut dyn BlockPlacer,
        random: &mut RandomGenerator,
        chunk_box: &BlockBox,
        reference_pos: Vector3<i32>,
    ) {
        let TemplatePiece {
            template,
            place_settings,
            template_position,
            ..
        } = &mut self.template;
        template_position.y = level.get_height(
            HeightMap::OceanFloorWg,
            template_position.x,
            template_position.z,
        );
        let corner = StructureTemplate::calculate_relative_position(
            place_settings,
            Vector3::new(template.size.x - 1, 0, template.size.z - 1),
        ) + *template_position;
        template_position.y = Self::sink_to_floor(*template_position, corner, level);
        self.place_template(level, random, chunk_box, reference_pos);
    }
}
