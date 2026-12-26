use std::sync::Arc;

use puffkin_data::{
    Block, BlockDirection, BlockId, BlockState, Mirror, Rotation, block_properties::Property,
    structures::StructureKeys, tag::Taggable,
};
use puffkin_util::{
    HeightMap,
    math::{block_box::BlockBox, position::BlockPos, vector3::Vector3},
    random::{RandomGenerator, RandomImpl},
};

use crate::generation::proto_chunk::ProtoChunk;
use crate::generation::structure::{
    piece::StructurePieceType,
    structures::{
        HeightSampler, StructureGenerator, StructureGeneratorContext, StructurePiecesCollector,
        StructurePosition,
    },
    template::{
        BlockPlacer, StructurePlaceSettings, TemplatePiece, TemplateStructurePiece, get_template,
        processor::{BlockTagFilter, ProcessorRule, RuleTest, StructureProcessor},
    },
};

const PROBABILITY_OF_GOLD_GONE: f32 = 0.3;
const PROBABILITY_OF_MAGMA_INSTEAD_OF_NETHERRACK: f32 = 0.07;
const PROBABILITY_OF_MAGMA_INSTEAD_OF_LAVA: f32 = 0.2;

const STRUCTURE_LOCATION_PORTALS: &[&str] = &[
    "ruined_portal/portal_1",
    "ruined_portal/portal_2",
    "ruined_portal/portal_3",
    "ruined_portal/portal_4",
    "ruined_portal/portal_5",
    "ruined_portal/portal_6",
    "ruined_portal/portal_7",
    "ruined_portal/portal_8",
    "ruined_portal/portal_9",
    "ruined_portal/portal_10",
];

const STRUCTURE_LOCATION_GIANT_PORTALS: &[&str] = &[
    "ruined_portal/giant_portal_1",
    "ruined_portal/giant_portal_2",
    "ruined_portal/giant_portal_3",
];

const NETHERRACK_PROBABILITY_BY_DISTANCE: &[f32] = &[
    1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.9, 0.9, 0.8, 0.7, 0.6, 0.4, 0.2,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerticalPlacement {
    OnLandSurface,
    PartlyBuried,
    OnOceanFloor,
    InMountain,
    Underground,
    InNether,
}

impl VerticalPlacement {
    #[must_use]
    pub const fn get_heightmap_type(self) -> HeightMap {
        match self {
            Self::OnOceanFloor => HeightMap::OceanFloorWg,
            _ => HeightMap::WorldSurfaceWg,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RuinedPortalSetup {
    pub placement: VerticalPlacement,
    pub air_pocket_probability: f32,
    pub mossiness: f32,
    pub overgrown: bool,
    pub vines: bool,
    pub can_be_cold: bool,
    pub replace_with_blackstone: bool,
    pub weight: f32,
}

impl RuinedPortalSetup {
    #[must_use]
    pub const fn setups_for_variant(variant: StructureKeys) -> &'static [Self] {
        match variant {
            StructureKeys::RuinedPortalNether => &[Self {
                placement: VerticalPlacement::InNether,
                air_pocket_probability: 0.0,
                mossiness: 0.0,
                overgrown: false,
                vines: false,
                can_be_cold: false,
                replace_with_blackstone: true,
                weight: 1.0,
            }],
            StructureKeys::RuinedPortalDesert => &[Self {
                placement: VerticalPlacement::PartlyBuried,
                air_pocket_probability: 0.0,
                mossiness: 0.0,
                overgrown: false,
                vines: false,
                can_be_cold: false,
                replace_with_blackstone: false,
                weight: 1.0,
            }],
            StructureKeys::RuinedPortalJungle => &[Self {
                placement: VerticalPlacement::OnLandSurface,
                air_pocket_probability: 0.0,
                mossiness: 0.8,
                overgrown: true,
                vines: true,
                can_be_cold: false,
                replace_with_blackstone: false,
                weight: 1.0,
            }],
            StructureKeys::RuinedPortalSwamp => &[Self {
                placement: VerticalPlacement::OnOceanFloor,
                air_pocket_probability: 0.0,
                mossiness: 0.5,
                overgrown: false,
                vines: true,
                can_be_cold: false,
                replace_with_blackstone: false,
                weight: 1.0,
            }],
            StructureKeys::RuinedPortalOcean => &[Self {
                placement: VerticalPlacement::OnOceanFloor,
                air_pocket_probability: 0.0,
                mossiness: 0.8,
                overgrown: false,
                vines: false,
                can_be_cold: true,
                replace_with_blackstone: false,
                weight: 1.0,
            }],
            StructureKeys::RuinedPortalMountain => &[
                Self {
                    placement: VerticalPlacement::InMountain,
                    air_pocket_probability: 1.0,
                    mossiness: 0.2,
                    overgrown: false,
                    vines: false,
                    can_be_cold: true,
                    replace_with_blackstone: false,
                    weight: 0.5,
                },
                Self {
                    placement: VerticalPlacement::OnLandSurface,
                    air_pocket_probability: 0.0,
                    mossiness: 0.2,
                    overgrown: false,
                    vines: false,
                    can_be_cold: true,
                    replace_with_blackstone: false,
                    weight: 0.5,
                },
            ],
            _ => &[
                Self {
                    placement: VerticalPlacement::Underground,
                    air_pocket_probability: 1.0,
                    mossiness: 0.2,
                    overgrown: false,
                    vines: false,
                    can_be_cold: true,
                    replace_with_blackstone: false,
                    weight: 0.5,
                },
                Self {
                    placement: VerticalPlacement::OnLandSurface,
                    air_pocket_probability: 0.0,
                    mossiness: 0.2,
                    overgrown: false,
                    vines: false,
                    can_be_cold: true,
                    replace_with_blackstone: false,
                    weight: 0.5,
                },
            ],
        }
    }
}

fn sample(random: &mut RandomGenerator, limit: f32) -> bool {
    if limit == 0.0 {
        false
    } else if (limit - 1.0).abs() < f32::EPSILON {
        true
    } else {
        random.next_f32() < limit
    }
}

fn get_random_within_interval(random: &mut RandomGenerator, min_preferred: i32, max: i32) -> i32 {
    if min_preferred < max {
        random.next_inbetween_i32(min_preferred, max)
    } else {
        max
    }
}

fn is_opaque(state: &BlockState, placement: VerticalPlacement) -> bool {
    if placement == VerticalPlacement::OnOceanFloor {
        ProtoChunk::counts_for_heightmap(
            HeightMap::OceanFloor,
            state,
            BlockId::from_state_id(state.id),
        )
    } else {
        !state.is_air()
    }
}

#[allow(clippy::too_many_arguments)]
fn find_suitable_y(
    random: &mut RandomGenerator,
    height_sampler: Option<&mut (dyn HeightSampler + '_)>,
    vertical_placement: VerticalPlacement,
    air_pocket: bool,
    surface_y_at_center: i32,
    y_span: i32,
    bounding_box: &BlockBox,
    world_min_y: i32,
) -> i32 {
    let min_y = world_min_y + 15;
    let new_y = match vertical_placement {
        VerticalPlacement::InNether => {
            if air_pocket {
                random.next_inbetween_i32(32, 100)
            } else if random.next_f32() < 0.5 {
                random.next_inbetween_i32(27, 29)
            } else {
                random.next_inbetween_i32(29, 100)
            }
        }
        VerticalPlacement::InMountain => {
            let max_y = surface_y_at_center - y_span;
            get_random_within_interval(random, 70, max_y)
        }
        VerticalPlacement::Underground => {
            let max_y = surface_y_at_center - y_span;
            get_random_within_interval(random, min_y, max_y)
        }
        VerticalPlacement::PartlyBuried => {
            surface_y_at_center - y_span + random.next_inbetween_i32(2, 8)
        }
        _ => surface_y_at_center,
    };

    let bottom_corners = [
        (bounding_box.min.x, bounding_box.min.z),
        (bounding_box.max.x, bounding_box.min.z),
        (bounding_box.min.x, bounding_box.max.z),
        (bounding_box.max.x, bounding_box.max.z),
    ];

    let mut projected_y = new_y;
    if let Some(sampler) = height_sampler {
        while projected_y > min_y {
            let mut corners_on_solid_ground = 0;
            for &(x, z) in &bottom_corners {
                if let Some(state) = sampler.sample_column_block(x, z, projected_y)
                    && is_opaque(state, vertical_placement)
                {
                    corners_on_solid_ground += 1;
                    if corners_on_solid_ground == 3 {
                        return projected_y;
                    }
                }
            }
            projected_y -= 1;
        }
    }

    projected_y
}

#[derive(Clone, Debug)]
pub struct RuinedPortalProperties {
    pub cold: bool,
    pub mossiness: f32,
    pub air_pocket: bool,
    pub overgrown: bool,
    pub vines: bool,
    pub replace_with_blackstone: bool,
}

pub struct RuinedPortalGenerator {
    pub variant: StructureKeys,
}

impl StructureGenerator for RuinedPortalGenerator {
    fn get_structure_position(
        &self,
        context: StructureGeneratorContext<'_>,
    ) -> Option<StructurePosition> {
        self.get_structure_position_in(context, |_| false)
    }
}

impl RuinedPortalGenerator {
    /// `is_cold` tells whether it is cold enough for snow at a position.
    pub fn get_structure_position_in(
        &self,
        mut context: StructureGeneratorContext<'_>,
        is_cold: impl FnOnce(BlockPos) -> bool,
    ) -> Option<StructurePosition> {
        let setups = RuinedPortalSetup::setups_for_variant(self.variant);
        let chosen_setup = if setups.len() > 1 {
            let mut total = 0.0;
            for s in setups {
                total += s.weight;
            }
            let mut pick = context.random.next_f32();
            let mut chosen = setups[0];
            for s in setups {
                pick -= s.weight / total;
                if pick < 0.0 {
                    chosen = *s;
                    break;
                }
            }
            chosen
        } else {
            setups[0]
        };

        let air_pocket = sample(&mut context.random, chosen_setup.air_pocket_probability);
        let template_name = if context.random.next_f32() < 0.05 {
            let idx = context
                .random
                .next_bounded_i32(STRUCTURE_LOCATION_GIANT_PORTALS.len() as i32)
                as usize;
            STRUCTURE_LOCATION_GIANT_PORTALS[idx]
        } else {
            let idx = context
                .random
                .next_bounded_i32(STRUCTURE_LOCATION_PORTALS.len() as i32)
                as usize;
            STRUCTURE_LOCATION_PORTALS[idx]
        };

        let template = get_template(template_name)?;
        let rotation = Rotation::from_index(context.random.next_bounded_i32(4) as u8);
        let mirror = if context.random.next_f32() < 0.5 {
            Mirror::None
        } else {
            Mirror::FrontBack
        };

        let pivot = Vector3::new(template.size.x / 2, 0, template.size.z / 2);
        let base_position = Vector3::new(context.chunk_x * 16, 0, context.chunk_z * 16);
        let bounding_box =
            template.get_bounding_box_with_pivot(base_position, rotation, pivot, mirror);
        let center = bounding_box.get_center();

        let surface_y = match chosen_setup.placement {
            VerticalPlacement::OnOceanFloor => context
                .height_sampler
                .as_deref_mut()
                .map_or(context.heights.sea_level, |s| {
                    s.estimate_ocean_floor_height(center.x, center.z) - 1
                }),
            _ => context
                .height_sampler
                .as_deref_mut()
                .map_or(64, |s| s.estimate_height(center.x, center.z) - 1),
        };

        let y_span = bounding_box.get_block_count_y();
        let projected_y = find_suitable_y(
            &mut context.random,
            context.height_sampler.as_deref_mut(),
            chosen_setup.placement,
            air_pocket,
            surface_y,
            y_span,
            &bounding_box,
            context.heights.world_min_y,
        );

        let origin = Vector3::new(base_position.x, projected_y, base_position.z);
        let properties = RuinedPortalProperties {
            cold: chosen_setup.can_be_cold && is_cold(BlockPos(origin)),
            mossiness: chosen_setup.mossiness,
            air_pocket,
            overgrown: chosen_setup.overgrown,
            vines: chosen_setup.vines,
            replace_with_blackstone: chosen_setup.replace_with_blackstone,
        };

        let piece = RuinedPortalPiece::new(
            template_name,
            origin,
            chosen_setup.placement,
            properties,
            rotation,
            mirror,
            pivot,
        )?;

        let mut collector = StructurePiecesCollector::default();
        collector.add_piece(Box::new(piece));

        Some(StructurePosition {
            start_pos: BlockPos::new(origin.x, origin.y, origin.z),
            collector: Arc::new(collector.into()),
        })
    }
}

pub struct RuinedPortalPiece {
    template: TemplatePiece,
    vertical_placement: VerticalPlacement,
    properties: RuinedPortalProperties,
}

impl RuinedPortalPiece {
    #[must_use]
    pub fn new(
        template_name: &str,
        template_position: Vector3<i32>,
        vertical_placement: VerticalPlacement,
        properties: RuinedPortalProperties,
        rotation: Rotation,
        mirror: Mirror,
        pivot: Vector3<i32>,
    ) -> Option<Self> {
        let template = TemplatePiece::new(
            StructurePieceType::RuinedPortal,
            template_name,
            make_settings(mirror, rotation, vertical_placement, pivot, &properties),
            template_position,
        )?;
        Some(Self {
            template,
            vertical_placement,
            properties,
        })
    }

    fn spread_netherrack(&self, random: &mut RandomGenerator, level: &mut dyn BlockPlacer) {
        const MAX_Y_DIFF: i32 = 3;

        let follow_ground_surface = matches!(
            self.vertical_placement,
            VerticalPlacement::OnLandSurface | VerticalPlacement::OnOceanFloor
        );
        let bounds = self.template.piece.bounding_box;
        let center = bounds.get_center();
        let max_distance = NETHERRACK_PROBABILITY_BY_DISTANCE.len() as i32;
        let average_width = i32::midpoint(
            bounds.max.x - bounds.min.x + 1,
            bounds.max.z - bounds.min.z + 1,
        );
        let distance_adjustment = random.next_bounded_i32((8 - average_width / 2).max(1));
        let heightmap = self.vertical_placement.get_heightmap_type();

        for x in center.x - max_distance..=center.x + max_distance {
            for z in center.z - max_distance..=center.z + max_distance {
                let distance = (x - center.x).abs() + (z - center.z).abs();
                let adjusted_distance = (distance + distance_adjustment).max(0);
                if adjusted_distance >= max_distance {
                    continue;
                }
                let probability = NETHERRACK_PROBABILITY_BY_DISTANCE[adjusted_distance as usize];
                if random.next_f64() >= f64::from(probability) {
                    continue;
                }
                let surface_y = level.get_height(heightmap, x, z) - 1;
                let y = if follow_ground_surface {
                    surface_y
                } else {
                    bounds.min.y.min(surface_y)
                };
                let pos = Vector3::new(x, y, z);
                if (y - bounds.min.y).abs() <= MAX_Y_DIFF
                    && self.can_block_be_replaced_by_netherrack_or_magma(level, pos)
                {
                    self.place_netherrack_or_magma(random, level, pos);
                    if self.properties.overgrown {
                        Self::maybe_add_leaves_above(random, level, pos);
                    }
                    self.add_netherrack_drip_column(random, level, pos - Vector3::new(0, 1, 0));
                }
            }
        }
    }

    fn can_block_be_replaced_by_netherrack_or_magma(
        &self,
        level: &dyn BlockPlacer,
        pos: Vector3<i32>,
    ) -> bool {
        let block = level.get_block_state(&pos).to_block();
        block != &Block::AIR
            && block != &Block::OBSIDIAN
            && !block.has_tag(&puffkin_data::tag::Block::MINECRAFT_FEATURES_CANNOT_REPLACE)
            && (self.vertical_placement == VerticalPlacement::InNether || block != &Block::LAVA)
    }

    fn place_netherrack_or_magma(
        &self,
        random: &mut RandomGenerator,
        level: &mut dyn BlockPlacer,
        pos: Vector3<i32>,
    ) {
        if self.can_block_be_replaced_by_netherrack_or_magma(level, pos) {
            let block = if !self.properties.cold
                && random.next_f32() < PROBABILITY_OF_MAGMA_INSTEAD_OF_NETHERRACK
            {
                Block::MAGMA_BLOCK
            } else {
                Block::NETHERRACK
            };
            level.set_block_state(&pos, block.default_state);
        }
    }

    fn add_netherrack_drip_columns_below_portal(
        &self,
        random: &mut RandomGenerator,
        level: &mut dyn BlockPlacer,
    ) {
        let bounds = self.template.piece.bounding_box;
        for x in bounds.min.x + 1..bounds.max.x {
            for z in bounds.min.z + 1..bounds.max.z {
                let pos = Vector3::new(x, bounds.min.y, z);
                if level.get_block_state(&pos).to_block_id() == Block::NETHERRACK.id {
                    self.add_netherrack_drip_column(random, level, pos - Vector3::new(0, 1, 0));
                }
            }
        }
    }

    fn add_netherrack_drip_column(
        &self,
        random: &mut RandomGenerator,
        level: &mut dyn BlockPlacer,
        mut pos: Vector3<i32>,
    ) {
        self.place_netherrack_or_magma(random, level, pos);
        let mut remaining_cap = 8;
        while remaining_cap > 0 && random.next_f32() < 0.5 {
            pos.y -= 1;
            remaining_cap -= 1;
            self.place_netherrack_or_magma(random, level, pos);
        }
    }

    fn maybe_add_vines(
        random: &mut RandomGenerator,
        level: &mut dyn BlockPlacer,
        pos: Vector3<i32>,
    ) {
        let state = level.get_block_state(&pos);
        if state.to_state().is_air() || state.to_block_id() == Block::VINE.id {
            return;
        }
        let direction =
            BlockDirection::from_cardinal_direction(BlockDirection::random_horizontal(random));
        let neighbor = pos + direction.to_offset();
        if level.get_block_state(&neighbor).to_state().is_air()
            && state.to_state().is_collision_face_full(direction)
        {
            let face = match direction {
                BlockDirection::North => Property::South(true),
                BlockDirection::East => Property::West(true),
                BlockDirection::South => Property::North(true),
                _ => Property::East(true),
            };
            let vine = Block::VINE
                .from_properties(&[face])
                .to_state_id(&Block::VINE);
            level.set_block_state(&neighbor, vine.to_state());
        }
    }

    fn maybe_add_leaves_above(
        random: &mut RandomGenerator,
        level: &mut dyn BlockPlacer,
        pos: Vector3<i32>,
    ) {
        let above = pos + Vector3::new(0, 1, 0);
        if random.next_f32() < 0.5
            && level.get_block_state(&pos).to_block_id() == Block::NETHERRACK.id
            && level.get_block_state(&above).to_state().is_air()
        {
            let leaves = Block::JUNGLE_LEAVES
                .from_properties(&[Property::Persistent(true)])
                .to_state_id(&Block::JUNGLE_LEAVES);
            level.set_block_state(&above, leaves.to_state());
        }
    }
}

impl TemplateStructurePiece for RuinedPortalPiece {
    fn template_piece(&self) -> &TemplatePiece {
        &self.template
    }

    fn template_piece_mut(&mut self) -> &mut TemplatePiece {
        &mut self.template
    }

    fn post_process(
        &mut self,
        level: &mut dyn BlockPlacer,
        random: &mut RandomGenerator,
        chunk_box: &BlockBox,
        reference_pos: Vector3<i32>,
    ) {
        let bounds = self.template.piece.bounding_box;
        if !chunk_box.contains_pos(&bounds.get_center()) {
            return;
        }
        let mut chunk_box = *chunk_box;
        chunk_box.encompass(&bounds);
        self.place_template(level, random, &chunk_box, reference_pos);
        self.spread_netherrack(random, level);
        self.add_netherrack_drip_columns_below_portal(random, level);
        if self.properties.vines || self.properties.overgrown {
            for pos in BlockPos::iterate(BlockPos(bounds.min), BlockPos(bounds.max)) {
                if self.properties.vines {
                    Self::maybe_add_vines(random, level, pos.0);
                }
                if self.properties.overgrown {
                    Self::maybe_add_leaves_above(random, level, pos.0);
                }
            }
        }
    }
}

fn make_settings(
    mirror: Mirror,
    rotation: Rotation,
    vertical_placement: VerticalPlacement,
    pivot: Vector3<i32>,
    properties: &RuinedPortalProperties,
) -> StructurePlaceSettings {
    let replace = |block: &Block, target: &Block| {
        ProcessorRule::new(RuleTest::BlockMatch(block.id), target.default_state)
    };
    let maybe_replace = |block: &Block, probability, target: &Block| {
        let block = block.id;
        let input = RuleTest::RandomBlockMatch { block, probability };
        ProcessorRule::new(input, target.default_state)
    };

    let ignore_processor = if properties.air_pocket {
        StructureProcessor::ignore_structure_blocks()
    } else {
        StructureProcessor::ignore_structure_blocks_and_air()
    };
    let mut rules = vec![
        maybe_replace(&Block::GOLD_BLOCK, PROBABILITY_OF_GOLD_GONE, &Block::AIR),
        if vertical_placement == VerticalPlacement::OnOceanFloor {
            replace(&Block::LAVA, &Block::MAGMA_BLOCK)
        } else if properties.cold {
            replace(&Block::LAVA, &Block::NETHERRACK)
        } else {
            maybe_replace(
                &Block::LAVA,
                PROBABILITY_OF_MAGMA_INSTEAD_OF_LAVA,
                &Block::MAGMA_BLOCK,
            )
        },
    ];
    if !properties.cold {
        rules.push(maybe_replace(
            &Block::NETHERRACK,
            PROBABILITY_OF_MAGMA_INSTEAD_OF_NETHERRACK,
            &Block::MAGMA_BLOCK,
        ));
    }

    let mut settings = StructurePlaceSettings::new()
        .set_rotation(rotation)
        .set_mirror(mirror)
        .set_rotation_pivot(pivot)
        .add_processor(ignore_processor)
        .add_processor(StructureProcessor::Rule(rules))
        .add_processor(StructureProcessor::BlockAge {
            mossiness: properties.mossiness,
        })
        .add_processor(StructureProcessor::ProtectedBlocks(BlockTagFilter::Static(
            &puffkin_data::tag::Block::MINECRAFT_FEATURES_CANNOT_REPLACE,
        )))
        .add_processor(StructureProcessor::LavaSubmergedBlock);

    if properties.replace_with_blackstone {
        settings = settings.add_processor(StructureProcessor::BlackstoneReplace);
    }

    settings
}
