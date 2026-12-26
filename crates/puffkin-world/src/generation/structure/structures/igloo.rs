use std::sync::Arc;

use puffkin_data::{Block, Mirror, Rotation};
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
            BlockPlacer, StructurePlaceSettings, StructureProcessor, StructureTemplate,
            TemplatePiece, TemplateStructurePiece, set_block_entity_loot_table,
        },
    },
};

pub const GENERATION_HEIGHT: i32 = 90;
pub const STRUCTURE_LOCATION_IGLOO: &str = "igloo/top";
pub const STRUCTURE_LOCATION_LADDER: &str = "igloo/middle";
pub const STRUCTURE_LOCATION_LABORATORY: &str = "igloo/bottom";

#[must_use]
pub const fn get_pivot(location: &str) -> Vector3<i32> {
    if const_str_eq(location, STRUCTURE_LOCATION_IGLOO) {
        Vector3::new(3, 5, 5)
    } else if const_str_eq(location, STRUCTURE_LOCATION_LADDER) {
        Vector3::new(1, 3, 1)
    } else if const_str_eq(location, STRUCTURE_LOCATION_LABORATORY) {
        Vector3::new(3, 6, 7)
    } else {
        Vector3::new(0, 0, 0)
    }
}

#[must_use]
pub const fn get_offset(location: &str) -> Vector3<i32> {
    if const_str_eq(location, STRUCTURE_LOCATION_IGLOO) {
        Vector3::new(0, 0, 0)
    } else if const_str_eq(location, STRUCTURE_LOCATION_LADDER) {
        Vector3::new(2, -3, 4)
    } else if const_str_eq(location, STRUCTURE_LOCATION_LABORATORY) {
        Vector3::new(0, -3, -2)
    } else {
        Vector3::new(0, 0, 0)
    }
}

const fn const_str_eq(a: &str, b: &str) -> bool {
    let a = a.as_bytes();
    let b = b.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

pub fn add_pieces(
    collector: &mut StructurePiecesCollector,
    position: Vector3<i32>,
    rotation: Rotation,
    random: &mut RandomGenerator,
) {
    let mut add_piece = |template_name, depth| {
        if let Some(piece) = IglooPiece::new(template_name, position, rotation, depth) {
            collector.add_piece(Box::new(piece));
        }
    };
    if random.next_f64() < 0.5 {
        let depth = random.next_bounded_i32(8) + 4;
        add_piece(STRUCTURE_LOCATION_LABORATORY, depth * 3);
        for i in 0..depth - 1 {
            add_piece(STRUCTURE_LOCATION_LADDER, i * 3);
        }
    }
    add_piece(STRUCTURE_LOCATION_IGLOO, 0);
}

pub struct IglooGenerator;

impl StructureGenerator for IglooGenerator {
    fn get_structure_position(
        &self,
        mut context: StructureGeneratorContext<'_>,
    ) -> Option<StructurePosition> {
        let block_pos = Vector3::new(
            start_block_x(context.chunk_x),
            GENERATION_HEIGHT,
            start_block_z(context.chunk_z),
        );
        let start_pos = context.on_top_of_chunk_center(HeightMap::WorldSurfaceWg);
        let rotation_idx = context.random.next_bounded_i32(4) as u8;
        let rotation = Rotation::from_index(rotation_idx);

        let mut collector = StructurePiecesCollector::default();
        add_pieces(&mut collector, block_pos, rotation, &mut context.random);

        Some(StructurePosition {
            start_pos,
            collector: Arc::new(collector.into()),
        })
    }
}

pub struct IglooPiece {
    template: TemplatePiece,
}

impl IglooPiece {
    #[must_use]
    pub fn new(
        template_name: &str,
        position: Vector3<i32>,
        rotation: Rotation,
        depth: i32,
    ) -> Option<Self> {
        let template = TemplatePiece::new(
            StructurePieceType::Igloo,
            template_name,
            make_settings(rotation, template_name),
            make_position(template_name, position, depth),
        )?;
        Some(Self { template })
    }
}

impl TemplateStructurePiece for IglooPiece {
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
        if marker == "chest" {
            level.set_block_state(&pos, Block::AIR.default_state);
            set_block_entity_loot_table(
                level,
                random,
                pos - Vector3::new(0, 1, 0),
                "minecraft:chests/igloo_chest",
            );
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
            template_name,
            place_settings,
            template_position,
            ..
        } = &mut self.template;
        let is_igloo = template_name == STRUCTURE_LOCATION_IGLOO;
        let offset = get_offset(template_name);
        let relative = |pos| StructureTemplate::calculate_relative_position(place_settings, pos);
        let entrance = *template_position + relative(Vector3::new(3 - offset.x, 0, -offset.z));
        let trap_door = relative(Vector3::new(3, 0, 5));
        let height = level.get_height(HeightMap::WorldSurfaceWg, entrance.x, entrance.z);

        let old_template_position = *template_position;
        template_position.y += height - GENERATION_HEIGHT - 1;
        let trap_door = *template_position + trap_door;
        self.place_template(level, random, chunk_box, reference_pos);
        if is_igloo {
            let below = level.get_block_state(&(trap_door - Vector3::new(0, 1, 0)));
            if !below.to_state().is_air() && below.to_block_id() != Block::LADDER.id {
                level.set_block_state(&trap_door, Block::SNOW_BLOCK.default_state);
            }
        }
        self.template.template_position = old_template_position;
    }
}

fn make_settings(rotation: Rotation, template_location: &str) -> StructurePlaceSettings {
    StructurePlaceSettings::new()
        .set_rotation(rotation)
        .set_mirror(Mirror::None)
        .set_rotation_pivot(get_pivot(template_location))
        .add_processor(StructureProcessor::ignore_structure_blocks())
        .set_apply_waterlogging(false)
}

fn make_position(template_location: &str, position: Vector3<i32>, depth: i32) -> Vector3<i32> {
    position + get_offset(template_location) - Vector3::new(0, depth, 0)
}
