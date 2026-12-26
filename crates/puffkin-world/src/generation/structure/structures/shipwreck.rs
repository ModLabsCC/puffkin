use std::sync::Arc;

use puffkin_data::Rotation;
use puffkin_util::{
    HeightMap,
    math::{block_box::BlockBox, vector3::Vector3},
    random::{RandomGenerator, RandomImpl},
};

use crate::generation::{
    positions::chunk_pos::{start_block_x, start_block_z},
    structure::{
        piece::StructurePieceType,
        structures::{
            StructureGenerator, StructureGeneratorContext, StructurePiecesCollector,
            StructurePosition,
        },
        template::{
            BlockPlacer, StructurePlaceSettings, StructureProcessor, TemplatePiece,
            TemplateStructurePiece, set_block_entity_loot_table,
        },
    },
};

const NUMBER_OF_BLOCKS_ALLOWED_IN_WORLD_GEN_REGION: i32 = 32;
pub const PIVOT: Vector3<i32> = Vector3::new(4, 0, 15);

const STRUCTURE_LOCATION_BEACHED: &[&str] = &[
    "shipwreck/with_mast",
    "shipwreck/sideways_full",
    "shipwreck/sideways_fronthalf",
    "shipwreck/sideways_backhalf",
    "shipwreck/rightsideup_full",
    "shipwreck/rightsideup_fronthalf",
    "shipwreck/rightsideup_backhalf",
    "shipwreck/with_mast_degraded",
    "shipwreck/rightsideup_full_degraded",
    "shipwreck/rightsideup_fronthalf_degraded",
    "shipwreck/rightsideup_backhalf_degraded",
];

const STRUCTURE_LOCATION_OCEAN: &[&str] = &[
    "shipwreck/with_mast",
    "shipwreck/upsidedown_full",
    "shipwreck/upsidedown_fronthalf",
    "shipwreck/upsidedown_backhalf",
    "shipwreck/sideways_full",
    "shipwreck/sideways_fronthalf",
    "shipwreck/sideways_backhalf",
    "shipwreck/rightsideup_full",
    "shipwreck/rightsideup_fronthalf",
    "shipwreck/rightsideup_backhalf",
    "shipwreck/with_mast_degraded",
    "shipwreck/upsidedown_full_degraded",
    "shipwreck/upsidedown_fronthalf_degraded",
    "shipwreck/upsidedown_backhalf_degraded",
    "shipwreck/sideways_full_degraded",
    "shipwreck/sideways_fronthalf_degraded",
    "shipwreck/sideways_backhalf_degraded",
    "shipwreck/rightsideup_full_degraded",
    "shipwreck/rightsideup_fronthalf_degraded",
    "shipwreck/rightsideup_backhalf_degraded",
];

const MARKERS_TO_LOOT: &[(&str, &str)] = &[
    ("map_chest", "minecraft:chests/shipwreck_map"),
    ("treasure_chest", "minecraft:chests/shipwreck_treasure"),
    ("supply_chest", "minecraft:chests/shipwreck_supply"),
];

pub struct ShipwreckGenerator {
    pub is_beached: bool,
}

impl StructureGenerator for ShipwreckGenerator {
    fn get_structure_position(
        &self,
        mut context: StructureGeneratorContext<'_>,
    ) -> Option<StructurePosition> {
        let start_pos = context.on_top_of_chunk_center(if self.is_beached {
            HeightMap::WorldSurfaceWg
        } else {
            HeightMap::OceanFloorWg
        });

        let rotation_idx = context.random.next_bounded_i32(4) as u8;
        let rotation = Rotation::from_index(rotation_idx);

        let start_x = start_block_x(context.chunk_x);
        let start_z = start_block_z(context.chunk_z);
        let position = Vector3::new(start_x, 90, start_z);

        let pool = if self.is_beached {
            STRUCTURE_LOCATION_BEACHED
        } else {
            STRUCTURE_LOCATION_OCEAN
        };
        let template_idx = context.random.next_bounded_i32(pool.len() as i32) as usize;
        let template_name = pool[template_idx];
        let mut piece = ShipwreckPiece::new(template_name, position, rotation, self.is_beached)?;

        if piece.is_too_big_to_fit_in_world_gen_region() {
            let bb = piece.template.piece.bounding_box;
            let (span_x, span_z) = (bb.max.x - bb.min.x + 1, bb.max.z - bb.min.z + 1);
            let height = if self.is_beached {
                // Vanilla passes the arguments in this order.
                let min_y = context.lowest_y(bb.min.x, span_x, bb.min.z, span_z);
                piece.calculate_beached_position(min_y, &mut context.random)
            } else {
                context.mean_first_occupied_height(bb.min.x, span_x, bb.min.z, span_z)
            };

            piece.adjust_position_height(height);
        }

        let mut collector = StructurePiecesCollector::default();
        collector.add_piece(Box::new(piece));

        Some(StructurePosition {
            start_pos,
            collector: Arc::new(collector.into()),
        })
    }
}

pub struct ShipwreckPiece {
    template: TemplatePiece,
    is_beached: bool,
    height_adjusted: bool,
}

impl ShipwreckPiece {
    #[must_use]
    pub fn new(
        template_name: &str,
        position: Vector3<i32>,
        rotation: Rotation,
        is_beached: bool,
    ) -> Option<Self> {
        let settings = StructurePlaceSettings::new()
            .set_rotation(rotation)
            .set_rotation_pivot(PIVOT)
            .add_processor(StructureProcessor::ignore_structure_blocks_and_air());
        let template = TemplatePiece::new(
            StructurePieceType::Shipwreck,
            template_name,
            settings,
            position,
        )?;
        Some(Self {
            template,
            is_beached,
            height_adjusted: false,
        })
    }

    #[must_use]
    pub fn is_too_big_to_fit_in_world_gen_region(&self) -> bool {
        let size = self.template.template.size;
        size.x > NUMBER_OF_BLOCKS_ALLOWED_IN_WORLD_GEN_REGION
            || size.y > NUMBER_OF_BLOCKS_ALLOWED_IN_WORLD_GEN_REGION
    }

    #[must_use]
    pub fn calculate_beached_position(&self, min_y: i32, random: &mut RandomGenerator) -> i32 {
        min_y - self.template.template.size.y / 2 - random.next_bounded_i32(3)
    }

    pub const fn adjust_position_height(&mut self, new_height: i32) {
        self.height_adjusted = true;
        self.template.template_position.y = new_height;
    }

    /// The lowest and the average height of the columns under the shipwreck before it is rotated.
    fn sample_heights(&self, level: &dyn BlockPlacer) -> (i32, i32) {
        let heightmap = if self.is_beached {
            HeightMap::WorldSurfaceWg
        } else {
            HeightMap::OceanFloorWg
        };
        let position = self.template.template_position;
        let size = self.template.template.size;
        let mut min_y = i32::MAX;
        let mut total = 0;
        for z in position.z..position.z + size.z {
            for x in position.x..position.x + size.x {
                let height = level.get_height(heightmap, x, z);
                total += height;
                min_y = min_y.min(height);
            }
        }
        (min_y, total / (size.x * size.z))
    }
}

impl TemplateStructurePiece for ShipwreckPiece {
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
        if let Some((_, loot_table)) = MARKERS_TO_LOOT.iter().find(|(name, _)| *name == marker) {
            let chest = pos - Vector3::new(0, 1, 0);
            set_block_entity_loot_table(level, random, chest, loot_table);
        }
    }

    fn post_process(
        &mut self,
        level: &mut dyn BlockPlacer,
        random: &mut RandomGenerator,
        chunk_box: &BlockBox,
        reference_pos: Vector3<i32>,
    ) {
        if !self.height_adjusted && !self.is_too_big_to_fit_in_world_gen_region() {
            let (min_y, mean) = self.sample_heights(level);
            let height = if self.is_beached {
                self.calculate_beached_position(min_y, random)
            } else {
                mean
            };
            self.adjust_position_height(height);
        }
        self.place_template(level, random, chunk_box, reference_pos);
    }
}
