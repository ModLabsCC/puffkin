use puffkin_data::{
    Block, BlockId, BlockState, BlockStateId, Property,
    processor_list::{
        StaticAxis, StaticBlockEntityModifier, StaticHeightmapType, StaticPosRuleTest,
        StaticProcessor, StaticProcessorList, StaticRottableBlocks, StaticRuleTest,
    },
    tag::{RegistryKey, Tag, Taggable, get_latest_map},
};
use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
use puffkin_util::{
    HeightMap,
    math::{int_provider::IntProvider, vector3::Vector3},
    random::{
        RandomDeriverImpl, RandomGenerator, RandomImpl, hash_block_pos, legacy_rand::LegacyRand,
    },
};
use serde::Deserialize;
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock},
};

use super::{BlockPlacer, BlockStateResolver, PaletteEntry};

/// Structure processors are used to dynamically transform blocks in structure templates
/// during world generation or placement.
///
/// See <https://minecraft.wiki/w/Processor_list> for specification.
#[derive(Clone, Debug)]
pub enum StructureProcessor {
    /// Replaces blocks matching rule tests with custom states and block entity modifiers.
    Rule(Vec<ProcessorRule>),
    /// Randomly removes blocks based on integrity, preserving preexisting world blocks.
    BlockRot {
        integrity: f32,
        rottable_blocks: Option<RottableBlocks>,
    },
    /// Ages stone, cobblestone, stairs, slabs, walls, and obsidian blocks with mossy/cracked variants.
    BlockAge { mossiness: f32 },
    /// Removes specified blocks (such as structure void / structure blocks / air), preserving preexisting world blocks.
    BlockIgnore(Vec<IgnoredBlock>),
    /// Modifies the Y-level of blocks relative to terrain heightmap.
    Gravity { heightmap: HeightMap, offset: i32 },
    /// Protects specific world blocks from being overridden by the structure.
    ProtectedBlocks(BlockTagFilter),
    /// Replaces stone variants with blackstone variants and iron bars with chains.
    BlackstoneReplace,
    /// Replaces jigsaw blocks with their target `final_state`.
    JigsawReplacement,
    /// Lava in the world stays where a block without a full outline would be placed.
    LavaSubmergedBlock,
    /// Limits the maximum number of blocks modified by a delegate processor.
    Capped {
        limit: IntProvider,
        delegate: Box<Self>,
    },
    /// No-op processor that leaves blocks unchanged.
    Nop,
}

#[derive(Clone, Debug)]
pub enum BlockTagFilter {
    Static(&'static Tag),
    Dynamic(String),
}

impl BlockTagFilter {
    #[must_use]
    pub fn from_tag_str(tag: &str) -> Self {
        let raw_tag = tag.strip_prefix('#').unwrap_or(tag);
        let built_in = get_latest_map(RegistryKey::Block);
        if let Some(&tag) = built_in.get(raw_tag) {
            return Self::Static(tag);
        }
        if !raw_tag.contains(':')
            && let Some(&tag) = built_in.get(format!("minecraft:{raw_tag}").as_str())
        {
            return Self::Static(tag);
        }
        Self::Dynamic(tag.to_string())
    }

    #[must_use]
    pub fn matches(&self, block_id: BlockId) -> bool {
        match self {
            Self::Static(tag) => tag.contains(block_id.as_u16()),
            Self::Dynamic(tag) => check_block_has_tag(block_id, tag),
        }
    }
}

#[derive(Clone, Debug)]
pub enum RottableBlocks {
    Tag(BlockTagFilter),
    Block(BlockId),
    List(Vec<BlockId>),
}

impl RottableBlocks {
    #[must_use]
    pub fn matches(&self, block_id: BlockId) -> bool {
        match self {
            Self::Tag(tag) => tag.matches(block_id),
            Self::Block(id) => *id == block_id,
            Self::List(list) => list.contains(&block_id),
        }
    }
}

#[derive(Clone, Debug)]
pub struct IgnoredBlock {
    pub block_id: BlockId,
    pub properties: Option<Vec<Property>>,
}

impl IgnoredBlock {
    #[must_use]
    pub fn matches(&self, state: &'static BlockState) -> bool {
        if state.id.to_block_id() != self.block_id {
            return false;
        }
        if let Some(props) = &self.properties {
            let block = Block::from_id(self.block_id);
            if let Some(state_props) = block.properties(state.id) {
                let actual = state_props.to_props();
                for p in props {
                    if !actual.iter().any(|ap| ap.matches_property(*p)) {
                        return false;
                    }
                }
            } else {
                return false;
            }
        }
        true
    }
}

#[derive(Clone, Debug)]
pub struct ProcessorRule {
    pub position_predicate: PosRuleTest,
    pub input_predicate: RuleTest,
    pub location_predicate: RuleTest,
    pub output_state: &'static BlockState,
    pub block_entity_modifier: Option<BlockEntityModifier>,
}

impl ProcessorRule {
    /// A rule for blocks that match, wherever they are.
    #[must_use]
    pub const fn new(input_predicate: RuleTest, output_state: &'static BlockState) -> Self {
        Self {
            position_predicate: PosRuleTest::AlwaysTrue,
            input_predicate,
            location_predicate: RuleTest::AlwaysTrue,
            output_state,
            block_entity_modifier: None,
        }
    }
}

#[derive(Clone, Debug)]
pub enum RuleTest {
    AlwaysTrue,
    BlockMatch(BlockId),
    BlockStateMatch(BlockStateMatch),
    RandomBlockMatch {
        block: BlockId,
        probability: f32,
    },
    RandomBlockStateMatch {
        match_state: BlockStateMatch,
        probability: f32,
    },
    TagMatch(BlockTagFilter),
}

#[derive(Clone, Debug)]
pub struct BlockStateMatch {
    pub block_id: BlockId,
    pub properties: Vec<Property>,
}

impl BlockStateMatch {
    #[must_use]
    pub fn matches(&self, state: &'static BlockState) -> bool {
        if state.id.to_block_id() != self.block_id {
            return false;
        }
        if self.properties.is_empty() {
            return true;
        }
        let block = Block::from_id(self.block_id);
        if let Some(state_props) = block.properties(state.id) {
            let actual = state_props.to_props();
            for p in &self.properties {
                if !actual.iter().any(|ap| ap.matches_property(*p)) {
                    return false;
                }
            }
            true
        } else {
            false
        }
    }
}

impl RuleTest {
    #[must_use]
    pub fn test(&self, state: &'static BlockState, rng: &mut impl RandomImpl) -> bool {
        match self {
            Self::AlwaysTrue => true,
            Self::BlockMatch(block_id) => state.id.to_block_id() == *block_id,
            Self::BlockStateMatch(matcher) => matcher.matches(state),
            Self::RandomBlockMatch { block, probability } => {
                state.id.to_block_id() == *block && rng.next_f32() < *probability
            }
            Self::RandomBlockStateMatch {
                match_state,
                probability,
            } => match_state.matches(state) && rng.next_f32() < *probability,
            Self::TagMatch(tag) => tag.matches(state.id.to_block_id()),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub enum PosRuleTest {
    #[default]
    AlwaysTrue,
    LinearPos {
        min_dist: i32,
        max_dist: i32,
        min_chance: f32,
        max_chance: f32,
    },
    AxisAlignedLinearPos {
        axis: Axis,
        min_dist: i32,
        max_dist: i32,
        min_chance: f32,
        max_chance: f32,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Axis {
    X,
    #[default]
    Y,
    Z,
}

impl PosRuleTest {
    #[must_use]
    pub fn test(
        &self,
        pos: Vector3<i32>,
        structure_start: Vector3<i32>,
        rng: &mut impl RandomImpl,
    ) -> bool {
        match self {
            Self::AlwaysTrue => true,
            Self::LinearPos {
                min_dist,
                max_dist,
                min_chance,
                max_chance,
            } => {
                let dx = (pos.x - structure_start.x).abs();
                let dy = (pos.y - structure_start.y).abs();
                let dz = (pos.z - structure_start.z).abs();
                let dist = dx + dy + dz;
                let chance =
                    calculate_linear_chance(dist, *min_dist, *max_dist, *min_chance, *max_chance);
                rng.next_f32() <= chance
            }
            Self::AxisAlignedLinearPos {
                axis,
                min_dist,
                max_dist,
                min_chance,
                max_chance,
            } => {
                let dist = match axis {
                    Axis::X => (pos.x - structure_start.x).abs(),
                    Axis::Y => (pos.y - structure_start.y).abs(),
                    Axis::Z => (pos.z - structure_start.z).abs(),
                };
                let chance =
                    calculate_linear_chance(dist, *min_dist, *max_dist, *min_chance, *max_chance);
                rng.next_f32() <= chance
            }
        }
    }
}

fn calculate_linear_chance(
    dist: i32,
    min_dist: i32,
    max_dist: i32,
    min_chance: f32,
    max_chance: f32,
) -> f32 {
    if max_dist <= min_dist {
        if dist <= min_dist {
            min_chance.clamp(0.0, 1.0)
        } else {
            max_chance.clamp(0.0, 1.0)
        }
    } else if dist <= min_dist {
        min_chance.clamp(0.0, 1.0)
    } else if dist >= max_dist {
        max_chance.clamp(0.0, 1.0)
    } else {
        let t = (dist - min_dist) as f32 / (max_dist - min_dist) as f32;
        (t * (max_chance - min_chance) + min_chance).clamp(0.0, 1.0)
    }
}

#[derive(Clone, Debug)]
pub enum BlockEntityModifier {
    AppendLoot { loot_table: String },
    AppendStatic { data: NbtCompound },
    Clear,
    Passthrough,
}

impl BlockEntityModifier {
    pub fn apply(&self, nbt: &mut Option<NbtCompound>, rng: &mut impl RandomImpl) {
        match self {
            Self::AppendLoot { loot_table } => {
                let compound = nbt.get_or_insert_with(NbtCompound::new);
                compound.put_string("LootTable", loot_table.clone());
                compound.put_long("LootTableSeed", rng.next_i64());
            }
            Self::AppendStatic { data } => {
                let compound = nbt.get_or_insert_with(NbtCompound::new);
                for (k, v) in &data.child_tags {
                    compound.child_tags.insert(k.clone(), v.clone());
                }
            }
            Self::Clear => *nbt = Some(NbtCompound::new()),
            Self::Passthrough => {}
        }
    }
}

#[must_use]
pub fn check_block_has_tag(block_id: BlockId, tag: &str) -> bool {
    let raw_tag = tag.strip_prefix('#').unwrap_or(tag);
    let block = Block::from_id(block_id);
    if block.is_tagged_with(raw_tag).unwrap_or(false) {
        return true;
    }
    if !raw_tag.contains(':') {
        let with_namespace = format!("minecraft:{raw_tag}");
        if block.is_tagged_with(&with_namespace).unwrap_or(false) {
            return true;
        }
    }
    false
}

/// A block of a template on its way into the world, vanilla's `StructureBlockInfo`.
#[derive(Clone, Debug, PartialEq)]
pub struct ProcessedBlock {
    pub pos: Vector3<i32>,
    pub state: BlockStateId,
    pub nbt: Option<NbtCompound>,
}

/// What the processors of a template can ask for.
pub struct ProcessorContext<'a> {
    pub level: &'a dyn BlockPlacer,
    /// Position predicates measure their distances from here.
    pub reference_pos: Vector3<i32>,
    /// Vanilla `StructurePlaceSettings.random`. Without it every position has its own source.
    pub random: Option<&'a mut RandomGenerator>,
}

impl ProcessorContext<'_> {
    /// Vanilla `StructurePlaceSettings.getRandom`.
    fn with_random<R>(
        &mut self,
        pos: Vector3<i32>,
        draw: impl FnOnce(&mut RandomGenerator) -> R,
    ) -> R {
        match &mut self.random {
            Some(random) => draw(random),
            None => draw(&mut random_at(pos)),
        }
    }
}

/// Vanilla `RandomSource.create(Mth.getSeed(pos))`.
pub(super) const fn random_at(pos: Vector3<i32>) -> RandomGenerator {
    RandomGenerator::Legacy(LegacyRand::from_seed(
        hash_block_pos(pos.x, pos.y, pos.z) as u64
    ))
}

impl StructureProcessor {
    /// Vanilla `BlockIgnoreProcessor.STRUCTURE_BLOCK`.
    #[must_use]
    pub fn ignore_structure_blocks() -> Self {
        Self::ignore_blocks([Block::STRUCTURE_BLOCK.id])
    }

    /// Vanilla `BlockIgnoreProcessor.STRUCTURE_AND_AIR`.
    #[must_use]
    pub fn ignore_structure_blocks_and_air() -> Self {
        Self::ignore_blocks([Block::AIR.id, Block::STRUCTURE_BLOCK.id])
    }

    fn ignore_blocks<const N: usize>(blocks: [BlockId; N]) -> Self {
        Self::BlockIgnore(
            blocks
                .into_iter()
                .map(|block_id| IgnoredBlock {
                    block_id,
                    properties: None,
                })
                .collect(),
        )
    }

    /// Vanilla `StructureProcessor.evaluatesEntirePieceState`.
    #[must_use]
    pub const fn evaluates_entire_piece_state(&self) -> bool {
        matches!(self, Self::Capped { .. })
    }

    /// Vanilla `StructureProcessor.processBlock`: the block to place, or `None` to leave the
    /// world as it is.
    #[must_use]
    pub fn process_block(
        &self,
        context: &mut ProcessorContext<'_>,
        template_pos: Vector3<i32>,
        mut block: ProcessedBlock,
    ) -> Option<ProcessedBlock> {
        match self {
            Self::Rule(rules) => {
                let mut random = random_at(block.pos);
                let input = BlockState::from_id(block.state);
                let location = BlockState::from_id(context.level.get_block_state(&block.pos));
                if let Some(rule) = rules.iter().find(|rule| {
                    rule.input_predicate.test(input, &mut random)
                        && rule.location_predicate.test(location, &mut random)
                        && rule.position_predicate.test(
                            block.pos,
                            context.reference_pos,
                            &mut random,
                        )
                }) {
                    block.state = rule.output_state.id;
                    if let Some(modifier) = &rule.block_entity_modifier {
                        modifier.apply(&mut block.nbt, &mut random);
                    }
                }
            }
            Self::BlockRot {
                integrity,
                rottable_blocks,
            } => {
                let can_rot = rottable_blocks
                    .as_ref()
                    .is_none_or(|blocks| blocks.matches(block.state.to_block_id()));
                if can_rot && context.with_random(block.pos, RandomImpl::next_f32) > *integrity {
                    return None;
                }
            }
            Self::BlockAge { mossiness } => {
                let state = BlockState::from_id(block.state);
                block.state = context
                    .with_random(block.pos, |random| {
                        process_block_age(state, *mossiness, random)
                    })
                    .id;
            }
            Self::BlockIgnore(ignored_blocks) => {
                let state = BlockState::from_id(block.state);
                if ignored_blocks.iter().any(|ignored| ignored.matches(state)) {
                    return None;
                }
            }
            Self::Gravity { heightmap, offset } => {
                let height = (context.level).get_height(*heightmap, block.pos.x, block.pos.z);
                block.pos.y = height + offset + template_pos.y;
            }
            Self::ProtectedBlocks(tag) => {
                if tag.matches(context.level.get_block_state(&block.pos).to_block_id()) {
                    return None;
                }
            }
            Self::BlackstoneReplace => {
                block.state = process_blackstone_replace(BlockState::from_id(block.state)).id;
            }
            Self::JigsawReplacement => {
                if block.state.to_block_id() == BlockId::JIGSAW
                    && let Some(nbt) = &block.nbt
                {
                    let final_state = nbt.get_string("final_state").unwrap_or("minecraft:air");
                    let state = BlockStateResolver::resolve_simple(&PaletteEntry::from_string(
                        final_state,
                    ))?
                    .id;
                    if state.to_block_id() == BlockId::STRUCTURE_VOID {
                        return None;
                    }
                    block.state = state;
                    block.nbt = None;
                }
            }
            Self::LavaSubmergedBlock => {
                if context.level.get_block_state(&block.pos).to_block_id() == BlockId::LAVA
                    && !has_full_outline(BlockState::from_id(block.state))
                {
                    block.state = Block::LAVA.default_state.id;
                }
            }
            Self::Capped { .. } | Self::Nop => {}
        }
        Some(block)
    }

    /// Vanilla `StructureProcessor.finalizeProcessing`. `template_positions` are the positions the
    /// blocks have in the template.
    pub fn finalize_processing(
        &self,
        context: &mut ProcessorContext<'_>,
        position: Vector3<i32>,
        template_positions: &[Vector3<i32>],
        blocks: &mut [ProcessedBlock],
    ) {
        let Self::Capped { limit, delegate } = self else {
            return;
        };
        if limit.get_max() == 0 || blocks.is_empty() {
            return;
        }
        let mut random = LegacyRand::from_seed(context.level.world_seed() as u64)
            .next_splitter()
            .split_pos(position.x, position.y, position.z);
        let max_to_replace = (limit.get(&mut random).max(0) as usize).min(blocks.len());
        if max_to_replace == 0 {
            return;
        }
        let mut indices: Vec<usize> = (0..blocks.len()).collect();
        random.shuffle(&mut indices);

        let mut replaced = 0;
        for index in indices {
            if replaced == max_to_replace {
                break;
            }
            let altered =
                delegate.process_block(context, template_positions[index], blocks[index].clone());
            if let Some(altered) = altered
                && altered != blocks[index]
            {
                blocks[index] = altered;
                replaced += 1;
            }
        }
    }
}

/// Vanilla `Block.isShapeFullBlock(state.getShape(level, pos))`.
fn has_full_outline(state: &BlockState) -> bool {
    let mut shapes = state.get_block_outline_shapes();
    shapes.next().is_some_and(|shape| {
        shape.min == Vector3::new(0.0, 0.0, 0.0) && shape.max == Vector3::new(1.0, 1.0, 1.0)
    }) && shapes.next().is_none()
}

fn replace_preserving_properties(
    old_state: &'static BlockState,
    target_block: &'static Block,
) -> &'static BlockState {
    let old_block = Block::from_id(old_state.id.to_block_id());
    old_block
        .properties(old_state.id)
        .map_or(target_block.default_state, |props_source| {
            let props = props_source.to_props();
            let new_state_id = target_block
                .from_properties(&props)
                .to_state_id(target_block);
            BlockState::from_id(new_state_id)
        })
}

fn get_random_facing_stairs(
    rng: &mut impl RandomImpl,
    stair_block: &'static Block,
) -> &'static BlockState {
    use puffkin_data::block_properties::{Facing, Half};
    let facings = [Facing::North, Facing::East, Facing::South, Facing::West];
    let halves = [Half::Top, Half::Bottom];
    let facing = facings[rng.next_bounded_i32(4) as usize];
    let half = halves[rng.next_bounded_i32(2) as usize];
    let props = [Property::Facing(facing), Property::Half(half)];
    let state_id = stair_block.from_properties(&props).to_state_id(stair_block);
    BlockState::from_id(state_id)
}

/// Vanilla `BlockAgeProcessor.getRandomBlock` with a `mossiness`.
fn random_age(
    rng: &mut impl RandomImpl,
    mossiness: f32,
    non_mossy: [&'static BlockState; 2],
    mossy: [&'static BlockState; 2],
) -> &'static BlockState {
    let states = if rng.next_f32() < mossiness {
        mossy
    } else {
        non_mossy
    };
    states[rng.next_bounded_i32(2) as usize]
}

fn process_block_age(
    state: &'static BlockState,
    mossiness: f32,
    rng: &mut impl RandomImpl,
) -> &'static BlockState {
    const PROBABILITY_OF_REPLACING_FULL_BLOCK: f32 = 0.5;
    const PROBABILITY_OF_REPLACING_STAIRS: f32 = 0.5;
    const PROBABILITY_OF_REPLACING_OBSIDIAN: f32 = 0.15;

    match state.id.to_block_id() {
        BlockId::STONE_BRICKS | BlockId::STONE | BlockId::CHISELED_STONE_BRICKS => {
            if rng.next_f32() >= PROBABILITY_OF_REPLACING_FULL_BLOCK {
                return state;
            }
            let non_mossy = [
                Block::CRACKED_STONE_BRICKS.default_state,
                get_random_facing_stairs(rng, &Block::STONE_BRICK_STAIRS),
            ];
            let mossy = [
                Block::MOSSY_STONE_BRICKS.default_state,
                get_random_facing_stairs(rng, &Block::MOSSY_STONE_BRICK_STAIRS),
            ];
            random_age(rng, mossiness, non_mossy, mossy)
        }
        block if block.has_tag(puffkin_data::tag::Block::MINECRAFT_STAIRS) => {
            if rng.next_f32() >= PROBABILITY_OF_REPLACING_STAIRS {
                return state;
            }
            random_age(
                rng,
                mossiness,
                [
                    Block::STONE_SLAB.default_state,
                    Block::STONE_BRICK_SLAB.default_state,
                ],
                [
                    replace_preserving_properties(state, &Block::MOSSY_STONE_BRICK_STAIRS),
                    Block::MOSSY_STONE_BRICK_SLAB.default_state,
                ],
            )
        }
        block if block.has_tag(puffkin_data::tag::Block::MINECRAFT_SLABS) => {
            if rng.next_f32() < mossiness {
                replace_preserving_properties(state, &Block::MOSSY_STONE_BRICK_SLAB)
            } else {
                state
            }
        }
        block if block.has_tag(puffkin_data::tag::Block::MINECRAFT_WALLS) => {
            if rng.next_f32() < mossiness {
                replace_preserving_properties(state, &Block::MOSSY_STONE_BRICK_WALL)
            } else {
                state
            }
        }
        BlockId::OBSIDIAN if rng.next_f32() < PROBABILITY_OF_REPLACING_OBSIDIAN => {
            Block::CRYING_OBSIDIAN.default_state
        }
        _ => state,
    }
}

fn process_blackstone_replace(state: &'static BlockState) -> &'static BlockState {
    let new_block = match state.id.to_block_id() {
        BlockId::COBBLESTONE | BlockId::MOSSY_COBBLESTONE => &Block::BLACKSTONE,
        BlockId::STONE => &Block::POLISHED_BLACKSTONE,
        BlockId::STONE_BRICKS | BlockId::MOSSY_STONE_BRICKS => &Block::POLISHED_BLACKSTONE_BRICKS,
        BlockId::COBBLESTONE_STAIRS | BlockId::MOSSY_COBBLESTONE_STAIRS => {
            &Block::BLACKSTONE_STAIRS
        }
        BlockId::STONE_STAIRS => &Block::POLISHED_BLACKSTONE_STAIRS,
        BlockId::STONE_BRICK_STAIRS | BlockId::MOSSY_STONE_BRICK_STAIRS => {
            &Block::POLISHED_BLACKSTONE_BRICK_STAIRS
        }
        BlockId::COBBLESTONE_SLAB | BlockId::MOSSY_COBBLESTONE_SLAB => &Block::BLACKSTONE_SLAB,
        BlockId::SMOOTH_STONE_SLAB | BlockId::STONE_SLAB => &Block::POLISHED_BLACKSTONE_SLAB,
        BlockId::STONE_BRICK_SLAB | BlockId::MOSSY_STONE_BRICK_SLAB => {
            &Block::POLISHED_BLACKSTONE_BRICK_SLAB
        }
        BlockId::STONE_BRICK_WALL | BlockId::MOSSY_STONE_BRICK_WALL => {
            &Block::POLISHED_BLACKSTONE_BRICK_WALL
        }
        BlockId::COBBLESTONE_WALL | BlockId::MOSSY_COBBLESTONE_WALL => &Block::BLACKSTONE_WALL,
        BlockId::CHISELED_STONE_BRICKS => &Block::CHISELED_POLISHED_BLACKSTONE,
        BlockId::CRACKED_STONE_BRICKS => &Block::CRACKED_POLISHED_BLACKSTONE_BRICKS,
        BlockId::IRON_BARS => &Block::IRON_CHAIN,
        _ => return state,
    };
    let kept: Vec<Property> = state
        .id
        .to_block()
        .properties(state.id)
        .map(|properties| properties.to_props())
        .unwrap_or_default()
        .into_iter()
        .filter(|property| {
            matches!(
                property,
                Property::Facing(_) | Property::Half(_) | Property::SlabType(_)
            )
        })
        .collect();
    if kept.is_empty() {
        return new_block.default_state;
    }
    BlockState::from_id(new_block.from_properties(&kept).to_state_id(new_block))
}

#[derive(Deserialize, Debug)]
#[serde(untagged)]
enum RawProcessorListWrapper {
    Object { processors: Vec<RawProcessor> },
    Array(Vec<RawProcessor>),
}

#[derive(Deserialize, Debug)]
#[serde(tag = "processor_type")]
enum RawProcessor {
    #[serde(rename = "minecraft:rule", alias = "rule")]
    Rule { rules: Vec<RawRule> },
    #[serde(rename = "minecraft:block_rot", alias = "block_rot")]
    BlockRot {
        integrity: f32,
        #[serde(default)]
        rottable_blocks: Option<RawRottableBlocks>,
    },
    #[serde(rename = "minecraft:block_age", alias = "block_age")]
    BlockAge { mossiness: f32 },
    #[serde(rename = "minecraft:block_ignore", alias = "block_ignore")]
    BlockIgnore { blocks: Vec<RawBlockStateOrName> },
    #[serde(rename = "minecraft:gravity", alias = "gravity")]
    Gravity {
        #[serde(default = "default_gravity_heightmap")]
        heightmap: String,
        #[serde(default)]
        offset: i32,
    },
    #[serde(rename = "minecraft:protected_blocks", alias = "protected_blocks")]
    ProtectedBlocks { value: String },
    #[serde(rename = "minecraft:blackstone_replace", alias = "blackstone_replace")]
    BlackstoneReplace,
    #[serde(rename = "minecraft:jigsaw_replacement", alias = "jigsaw_replacement")]
    JigsawReplacement,
    #[serde(
        rename = "minecraft:lava_submerged_block",
        alias = "lava_submerged_block"
    )]
    LavaSubmergedBlock,
    #[serde(rename = "minecraft:capped", alias = "capped")]
    Capped {
        #[serde(alias = "value")]
        limit: IntProvider,
        delegate: Box<Self>,
    },
    #[serde(rename = "minecraft:nop", alias = "nop")]
    Nop,
}

fn default_gravity_heightmap() -> String {
    "WORLD_SURFACE_WG".to_string()
}

#[derive(Deserialize, Debug)]
#[serde(untagged)]
enum RawRottableBlocks {
    Single(String),
    List(Vec<String>),
}

#[derive(Deserialize, Debug)]
#[serde(untagged)]
enum RawBlockStateOrName {
    State(RawOutputState),
    Name(String),
}

#[derive(Deserialize, Debug)]
struct RawRule {
    #[serde(default)]
    position_predicate: Option<RawPosRuleTest>,
    input_predicate: RawRuleTest,
    #[serde(default)]
    location_predicate: Option<RawRuleTest>,
    output_state: RawOutputState,
    #[serde(default)]
    block_entity_modifier: Option<RawBlockEntityModifier>,
}

/// 26.4 renamed the block state keys from Name and Properties to id and properties, and writes a
/// state without properties as just its name.
#[derive(Deserialize, Debug)]
#[serde(untagged)]
enum RawOutputStateRepr {
    Name(String),
    Full {
        #[serde(alias = "Name")]
        id: String,
        #[serde(alias = "Properties", default)]
        properties: HashMap<String, String>,
    },
}

#[derive(Deserialize, Debug)]
#[serde(from = "RawOutputStateRepr")]
struct RawOutputState {
    name: String,
    properties: HashMap<String, String>,
}

impl From<RawOutputStateRepr> for RawOutputState {
    fn from(repr: RawOutputStateRepr) -> Self {
        match repr {
            RawOutputStateRepr::Name(name) => Self {
                name,
                properties: HashMap::new(),
            },
            RawOutputStateRepr::Full { id, properties } => Self {
                name: id,
                properties,
            },
        }
    }
}

#[derive(Deserialize, Debug)]
#[serde(tag = "predicate_type")]
enum RawRuleTest {
    #[serde(rename = "minecraft:always_true", alias = "always_true")]
    AlwaysTrue,
    #[serde(rename = "minecraft:block_match", alias = "block_match")]
    BlockMatch { block: String },
    #[serde(rename = "minecraft:blockstate_match", alias = "blockstate_match")]
    BlockStateMatch {
        #[serde(default)]
        block: Option<String>,
        #[serde(default)]
        block_state: Option<RawOutputState>,
    },
    #[serde(rename = "minecraft:random_block_match", alias = "random_block_match")]
    RandomBlockMatch { block: String, probability: f32 },
    #[serde(
        rename = "minecraft:random_blockstate_match",
        alias = "random_blockstate_match"
    )]
    RandomBlockStateMatch {
        #[serde(default)]
        block: Option<String>,
        #[serde(default)]
        block_state: Option<RawOutputState>,
        probability: f32,
    },
    #[serde(rename = "minecraft:tag_match", alias = "tag_match")]
    TagMatch { tag: String },
}

#[derive(Deserialize, Debug)]
#[serde(tag = "predicate_type")]
enum RawPosRuleTest {
    #[serde(rename = "minecraft:always_true", alias = "always_true")]
    AlwaysTrue,
    #[serde(rename = "minecraft:linear_pos", alias = "linear_pos")]
    LinearPos {
        #[serde(default)]
        min_dist: i32,
        #[serde(default)]
        max_dist: i32,
        #[serde(default)]
        min_chance: f32,
        #[serde(default)]
        max_chance: f32,
    },
    #[serde(
        rename = "minecraft:axis_aligned_linear_pos",
        alias = "axis_aligned_linear_pos"
    )]
    AxisAlignedLinearPos {
        #[serde(default = "default_axis")]
        axis: String,
        #[serde(default)]
        min_dist: i32,
        #[serde(default)]
        max_dist: i32,
        #[serde(default)]
        min_chance: f32,
        #[serde(default)]
        max_chance: f32,
    },
}

fn default_axis() -> String {
    "y".to_string()
}

#[derive(Deserialize, Debug)]
#[serde(tag = "type")]
enum RawBlockEntityModifier {
    #[serde(rename = "minecraft:append_loot", alias = "append_loot")]
    AppendLoot { loot_table: String },
    #[serde(rename = "minecraft:append_static", alias = "append_static")]
    AppendStatic { data: serde_json::Value },
    #[serde(rename = "minecraft:clear", alias = "clear")]
    Clear,
    #[serde(rename = "minecraft:passthrough", alias = "passthrough")]
    Passthrough,
}

fn resolve_output_state(raw: &RawOutputState) -> Option<&'static BlockState> {
    let name = raw.name.strip_prefix("minecraft:").unwrap_or(&raw.name);
    let block = Block::from_name(name).or_else(|| Block::from_registry_key(name))?;
    if raw.properties.is_empty() {
        Some(block.default_state)
    } else {
        let props_vec: Vec<Property> = raw
            .properties
            .iter()
            .filter_map(|(k, v)| Property::from_str_pair(k, v))
            .collect();
        let state_id = block.from_properties(&props_vec).to_state_id(block);
        Some(BlockState::from_id(state_id))
    }
}

fn json_to_nbt(value: serde_json::Value) -> NbtTag {
    match value {
        serde_json::Value::Null => NbtTag::Byte(0),
        serde_json::Value::Bool(b) => NbtTag::Byte(i8::from(b)),
        serde_json::Value::Number(num) => num.as_i64().map_or_else(
            || num.as_f64().map_or(NbtTag::Int(0), NbtTag::Double),
            |i| i32::try_from(i).map_or(NbtTag::Long(i), NbtTag::Int),
        ),
        serde_json::Value::String(s) => NbtTag::String(s.into_boxed_str()),
        serde_json::Value::Array(arr) => {
            let tags: Vec<NbtTag> = arr.into_iter().map(json_to_nbt).collect();
            NbtTag::List(tags)
        }
        serde_json::Value::Object(map) => {
            let mut compound = NbtCompound::new();
            for (k, v) in map {
                compound.child_tags.insert(k.into(), json_to_nbt(v));
            }
            NbtTag::Compound(compound)
        }
    }
}

fn convert_raw_rule_test(raw: RawRuleTest) -> Option<RuleTest> {
    match raw {
        RawRuleTest::AlwaysTrue => Some(RuleTest::AlwaysTrue),
        RawRuleTest::BlockMatch { block } => {
            let block_name = block.strip_prefix("minecraft:").unwrap_or(&block);
            let block_obj =
                Block::from_name(block_name).or_else(|| Block::from_registry_key(block_name))?;
            Some(RuleTest::BlockMatch(block_obj.id))
        }
        RawRuleTest::BlockStateMatch { block, block_state } => {
            if let Some(raw_state) = block_state {
                let name = raw_state
                    .name
                    .strip_prefix("minecraft:")
                    .unwrap_or(&raw_state.name);
                let block_obj =
                    Block::from_name(name).or_else(|| Block::from_registry_key(name))?;
                Some(RuleTest::BlockStateMatch(BlockStateMatch {
                    block_id: block_obj.id,
                    properties: raw_state
                        .properties
                        .into_iter()
                        .filter_map(|(k, v)| Property::from_str_pair(&k, &v))
                        .collect(),
                }))
            } else if let Some(b) = block {
                let block_name = b.strip_prefix("minecraft:").unwrap_or(&b);
                let block_obj = Block::from_name(block_name)
                    .or_else(|| Block::from_registry_key(block_name))?;
                Some(RuleTest::BlockMatch(block_obj.id))
            } else {
                None
            }
        }
        RawRuleTest::RandomBlockMatch { block, probability } => {
            let block_name = block.strip_prefix("minecraft:").unwrap_or(&block);
            let block_obj =
                Block::from_name(block_name).or_else(|| Block::from_registry_key(block_name))?;
            Some(RuleTest::RandomBlockMatch {
                block: block_obj.id,
                probability,
            })
        }
        RawRuleTest::RandomBlockStateMatch {
            block,
            block_state,
            probability,
        } => {
            if let Some(raw_state) = block_state {
                let name = raw_state
                    .name
                    .strip_prefix("minecraft:")
                    .unwrap_or(&raw_state.name);
                let block_obj =
                    Block::from_name(name).or_else(|| Block::from_registry_key(name))?;
                Some(RuleTest::RandomBlockStateMatch {
                    match_state: BlockStateMatch {
                        block_id: block_obj.id,
                        properties: raw_state
                            .properties
                            .into_iter()
                            .filter_map(|(k, v)| Property::from_str_pair(&k, &v))
                            .collect(),
                    },
                    probability,
                })
            } else if let Some(b) = block {
                let block_name = b.strip_prefix("minecraft:").unwrap_or(&b);
                let block_obj = Block::from_name(block_name)
                    .or_else(|| Block::from_registry_key(block_name))?;
                Some(RuleTest::RandomBlockMatch {
                    block: block_obj.id,
                    probability,
                })
            } else {
                None
            }
        }
        RawRuleTest::TagMatch { tag } => {
            Some(RuleTest::TagMatch(BlockTagFilter::from_tag_str(&tag)))
        }
    }
}

fn convert_raw_pos_rule_test(raw: Option<RawPosRuleTest>) -> PosRuleTest {
    match raw {
        None | Some(RawPosRuleTest::AlwaysTrue) => PosRuleTest::AlwaysTrue,
        Some(RawPosRuleTest::LinearPos {
            min_dist,
            max_dist,
            min_chance,
            max_chance,
        }) => PosRuleTest::LinearPos {
            min_dist,
            max_dist,
            min_chance,
            max_chance,
        },
        Some(RawPosRuleTest::AxisAlignedLinearPos {
            axis,
            min_dist,
            max_dist,
            min_chance,
            max_chance,
        }) => {
            let axis = match axis.to_lowercase().as_str() {
                "x" => Axis::X,
                "z" => Axis::Z,
                _ => Axis::Y,
            };
            PosRuleTest::AxisAlignedLinearPos {
                axis,
                min_dist,
                max_dist,
                min_chance,
                max_chance,
            }
        }
    }
}

#[expect(clippy::too_many_lines)]
fn convert_raw_processor(raw: RawProcessor) -> Option<StructureProcessor> {
    match raw {
        RawProcessor::BlockRot {
            integrity,
            rottable_blocks,
        } => {
            let rottable = rottable_blocks.and_then(|r| match r {
                RawRottableBlocks::Single(s) => {
                    if s.starts_with('#') {
                        Some(RottableBlocks::Tag(BlockTagFilter::from_tag_str(&s)))
                    } else {
                        let name = s.strip_prefix("minecraft:").unwrap_or(&s);
                        Block::from_name(name)
                            .or_else(|| Block::from_registry_key(name))
                            .map(|b| RottableBlocks::Block(b.id))
                            .or_else(|| Some(RottableBlocks::Tag(BlockTagFilter::from_tag_str(&s))))
                    }
                }
                RawRottableBlocks::List(list) => {
                    let ids: Vec<BlockId> = list
                        .into_iter()
                        .filter_map(|s| {
                            let name = s.strip_prefix("minecraft:").unwrap_or(&s);
                            Block::from_name(name)
                                .or_else(|| Block::from_registry_key(name))
                                .map(|b| b.id)
                        })
                        .collect();
                    Some(RottableBlocks::List(ids))
                }
            });
            Some(StructureProcessor::BlockRot {
                integrity,
                rottable_blocks: rottable,
            })
        }
        RawProcessor::BlockAge { mossiness } => Some(StructureProcessor::BlockAge { mossiness }),
        RawProcessor::BlockIgnore { blocks } => {
            let ignored: Vec<IgnoredBlock> = blocks
                .into_iter()
                .filter_map(|b| match b {
                    RawBlockStateOrName::State(raw_state) => {
                        let name = raw_state
                            .name
                            .strip_prefix("minecraft:")
                            .unwrap_or(&raw_state.name);
                        let block =
                            Block::from_name(name).or_else(|| Block::from_registry_key(name))?;
                        Some(IgnoredBlock {
                            block_id: block.id,
                            properties: if raw_state.properties.is_empty() {
                                None
                            } else {
                                Some(
                                    raw_state
                                        .properties
                                        .into_iter()
                                        .filter_map(|(k, v)| Property::from_str_pair(&k, &v))
                                        .collect(),
                                )
                            },
                        })
                    }
                    RawBlockStateOrName::Name(name_str) => {
                        let name = name_str.strip_prefix("minecraft:").unwrap_or(&name_str);
                        let block =
                            Block::from_name(name).or_else(|| Block::from_registry_key(name))?;
                        Some(IgnoredBlock {
                            block_id: block.id,
                            properties: None,
                        })
                    }
                })
                .collect();
            Some(StructureProcessor::BlockIgnore(ignored))
        }
        RawProcessor::Gravity { heightmap, offset } => {
            let heightmap = match heightmap.as_str() {
                "WORLD_SURFACE" => HeightMap::WorldSurface,
                "OCEAN_FLOOR_WG" => HeightMap::OceanFloorWg,
                "OCEAN_FLOOR" => HeightMap::OceanFloor,
                "MOTION_BLOCKING" => HeightMap::MotionBlocking,
                "MOTION_BLOCKING_NO_LEAVES" => HeightMap::MotionBlockingNoLeaves,
                _ => HeightMap::WorldSurfaceWg,
            };
            Some(StructureProcessor::Gravity { heightmap, offset })
        }
        RawProcessor::ProtectedBlocks { value } => Some(StructureProcessor::ProtectedBlocks(
            BlockTagFilter::from_tag_str(&value),
        )),
        RawProcessor::BlackstoneReplace => Some(StructureProcessor::BlackstoneReplace),
        RawProcessor::JigsawReplacement => Some(StructureProcessor::JigsawReplacement),
        RawProcessor::LavaSubmergedBlock => Some(StructureProcessor::LavaSubmergedBlock),
        RawProcessor::Rule { rules } => {
            let converted_rules: Vec<ProcessorRule> = rules
                .into_iter()
                .filter_map(|rule| {
                    let output_state = resolve_output_state(&rule.output_state)?;
                    let input_predicate = convert_raw_rule_test(rule.input_predicate)?;
                    let location_predicate = rule
                        .location_predicate
                        .and_then(convert_raw_rule_test)
                        .unwrap_or(RuleTest::AlwaysTrue);
                    let position_predicate = convert_raw_pos_rule_test(rule.position_predicate);
                    let block_entity_modifier = rule.block_entity_modifier.map(|m| match m {
                        RawBlockEntityModifier::AppendLoot { loot_table } => {
                            BlockEntityModifier::AppendLoot { loot_table }
                        }
                        RawBlockEntityModifier::AppendStatic { data } => {
                            if let NbtTag::Compound(compound) = json_to_nbt(data) {
                                BlockEntityModifier::AppendStatic { data: compound }
                            } else {
                                BlockEntityModifier::AppendStatic {
                                    data: NbtCompound::new(),
                                }
                            }
                        }
                        RawBlockEntityModifier::Clear => BlockEntityModifier::Clear,
                        RawBlockEntityModifier::Passthrough => BlockEntityModifier::Passthrough,
                    });

                    Some(ProcessorRule {
                        position_predicate,
                        input_predicate,
                        location_predicate,
                        output_state,
                        block_entity_modifier,
                    })
                })
                .collect();
            Some(StructureProcessor::Rule(converted_rules))
        }
        RawProcessor::Capped { limit, delegate } => {
            convert_raw_processor(*delegate).map(|proc| StructureProcessor::Capped {
                limit,
                delegate: Box::new(proc),
            })
        }
        RawProcessor::Nop => Some(StructureProcessor::Nop),
    }
}

static DYNAMIC_PROCESSORS: LazyLock<dashmap::DashMap<String, Arc<[StructureProcessor]>>> =
    LazyLock::new(dashmap::DashMap::new);

/// Reads the processors of a list that is no name.
pub fn read_processor_list(
    value: &serde_json::Value,
) -> Result<Vec<StructureProcessor>, serde_json::Error> {
    let raw_list = match RawProcessorListWrapper::deserialize(value)? {
        RawProcessorListWrapper::Object { processors }
        | RawProcessorListWrapper::Array(processors) => processors,
    };
    Ok(raw_list
        .into_iter()
        .filter_map(convert_raw_processor)
        .collect())
}

/// Registers a dynamically-loaded processor list from a runtime datapack.
pub fn register_dynamic_processor_list(
    name: &str,
    json: &str,
) -> Result<Arc<[StructureProcessor]>, serde_json::Error> {
    let processors: Arc<[_]> = read_processor_list(&serde_json::from_str(json)?)?.into();
    let name_key = name.strip_prefix("minecraft:").unwrap_or(name);
    DYNAMIC_PROCESSORS.insert(name_key.to_string(), Arc::clone(&processors));
    DYNAMIC_PROCESSORS.insert(format!("minecraft:{name_key}"), Arc::clone(&processors));
    Ok(processors)
}

/// Clears all dynamically registered processor lists.
pub fn clear_dynamic_processors() {
    DYNAMIC_PROCESSORS.clear();
}

fn convert_static_rule_test(rule: &StaticRuleTest) -> RuleTest {
    match rule {
        StaticRuleTest::AlwaysTrue => RuleTest::AlwaysTrue,
        StaticRuleTest::BlockMatch(id) => RuleTest::BlockMatch(*id),
        StaticRuleTest::BlockStateMatch {
            block_id,
            properties,
        } => RuleTest::BlockStateMatch(BlockStateMatch {
            block_id: *block_id,
            properties: properties.to_vec(),
        }),
        StaticRuleTest::RandomBlockMatch { block, probability } => RuleTest::RandomBlockMatch {
            block: *block,
            probability: *probability,
        },
        StaticRuleTest::RandomBlockStateMatch {
            block_id,
            properties,
            probability,
        } => RuleTest::RandomBlockStateMatch {
            match_state: BlockStateMatch {
                block_id: *block_id,
                properties: properties.to_vec(),
            },
            probability: *probability,
        },
        StaticRuleTest::TagMatch(tag) => RuleTest::TagMatch(BlockTagFilter::Static(tag)),
    }
}

const fn convert_static_pos_rule_test(pos: &StaticPosRuleTest) -> PosRuleTest {
    match pos {
        StaticPosRuleTest::AlwaysTrue => PosRuleTest::AlwaysTrue,
        StaticPosRuleTest::LinearPos {
            min_dist,
            max_dist,
            min_chance,
            max_chance,
        } => PosRuleTest::LinearPos {
            min_dist: *min_dist,
            max_dist: *max_dist,
            min_chance: *min_chance,
            max_chance: *max_chance,
        },
        StaticPosRuleTest::AxisAlignedLinearPos {
            axis,
            min_dist,
            max_dist,
            min_chance,
            max_chance,
        } => PosRuleTest::AxisAlignedLinearPos {
            axis: match axis {
                StaticAxis::X => Axis::X,
                StaticAxis::Y => Axis::Y,
                StaticAxis::Z => Axis::Z,
            },
            min_dist: *min_dist,
            max_dist: *max_dist,
            min_chance: *min_chance,
            max_chance: *max_chance,
        },
    }
}

impl StructureProcessor {
    #[must_use]
    pub fn from_static(proc: &StaticProcessor) -> Self {
        match proc {
            StaticProcessor::Rule(rules) => {
                let converted_rules = rules
                    .iter()
                    .map(|r| {
                        let output_state = if r.output_state.properties.is_empty() {
                            r.output_state.default_state
                        } else {
                            let block =
                                Block::from_id(r.output_state.default_state.id.to_block_id());
                            let state_id = block
                                .from_properties(r.output_state.properties)
                                .to_state_id(block);
                            BlockState::from_id(state_id)
                        };
                        let block_entity_modifier =
                            r.block_entity_modifier.as_ref().map(|m| match m {
                                StaticBlockEntityModifier::AppendLoot { loot_table } => {
                                    BlockEntityModifier::AppendLoot {
                                        loot_table: (*loot_table).to_string(),
                                    }
                                }
                                StaticBlockEntityModifier::Clear => BlockEntityModifier::Clear,
                                StaticBlockEntityModifier::Passthrough => {
                                    BlockEntityModifier::Passthrough
                                }
                            });
                        ProcessorRule {
                            position_predicate: convert_static_pos_rule_test(&r.position_predicate),
                            input_predicate: convert_static_rule_test(&r.input_predicate),
                            location_predicate: convert_static_rule_test(&r.location_predicate),
                            output_state,
                            block_entity_modifier,
                        }
                    })
                    .collect();
                Self::Rule(converted_rules)
            }
            StaticProcessor::BlockRot {
                integrity,
                rottable_blocks,
            } => Self::BlockRot {
                integrity: *integrity,
                rottable_blocks: rottable_blocks.as_ref().map(|r| match r {
                    StaticRottableBlocks::Tag(t) => RottableBlocks::Tag(BlockTagFilter::Static(t)),
                    StaticRottableBlocks::Block(b) => RottableBlocks::Block(*b),
                    StaticRottableBlocks::List(l) => RottableBlocks::List(l.to_vec()),
                }),
            },
            StaticProcessor::BlockAge { mossiness } => Self::BlockAge {
                mossiness: *mossiness,
            },
            StaticProcessor::BlockIgnore(blocks) => Self::BlockIgnore(
                blocks
                    .iter()
                    .map(|b| IgnoredBlock {
                        block_id: b.block_id,
                        properties: b.properties.map(<[Property]>::to_vec),
                    })
                    .collect(),
            ),
            StaticProcessor::Gravity { heightmap, offset } => Self::Gravity {
                heightmap: match heightmap {
                    StaticHeightmapType::WorldSurface => HeightMap::WorldSurface,
                    StaticHeightmapType::OceanFloorWg => HeightMap::OceanFloorWg,
                    StaticHeightmapType::OceanFloor => HeightMap::OceanFloor,
                    StaticHeightmapType::MotionBlocking => HeightMap::MotionBlocking,
                    StaticHeightmapType::MotionBlockingNoLeaves => {
                        HeightMap::MotionBlockingNoLeaves
                    }
                    StaticHeightmapType::WorldSurfaceWg => HeightMap::WorldSurfaceWg,
                },
                offset: *offset,
            },
            StaticProcessor::ProtectedBlocks(tag) => {
                Self::ProtectedBlocks(BlockTagFilter::Static(tag))
            }
            StaticProcessor::BlackstoneReplace => Self::BlackstoneReplace,
            StaticProcessor::JigsawReplacement => Self::JigsawReplacement,
            StaticProcessor::LavaSubmergedBlock => Self::LavaSubmergedBlock,
            StaticProcessor::Capped { limit, delegate } => Self::Capped {
                limit: IntProvider::Constant(*limit),
                delegate: Box::new(Self::from_static(delegate)),
            },
            StaticProcessor::Nop => Self::Nop,
        }
    }
}

#[must_use]
pub fn load_processor_list(name: &str) -> Arc<[StructureProcessor]> {
    static CACHE: LazyLock<dashmap::DashMap<String, Arc<[StructureProcessor]>>> =
        LazyLock::new(dashmap::DashMap::new);

    let name_key = name.strip_prefix("minecraft:").unwrap_or(name);

    if let Some(processors) = DYNAMIC_PROCESSORS.get(name_key) {
        return Arc::clone(&processors);
    }

    if let Some(processors) = CACHE.get(name_key) {
        return Arc::clone(&processors);
    }

    if let Some(static_list) = StaticProcessorList::get(name_key) {
        let processors: Arc<[StructureProcessor]> = static_list
            .iter()
            .map(StructureProcessor::from_static)
            .collect();
        CACHE.insert(name_key.to_string(), Arc::clone(&processors));
        CACHE.insert(format!("minecraft:{name_key}"), Arc::clone(&processors));
        return processors;
    }

    tracing::warn!("Unknown structure processor list: {name}");
    Arc::from([])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ancient_city_processor_lists() {
        assert_eq!(
            load_processor_list("minecraft:ancient_city_generic_degradation").len(),
            3
        );
        assert_eq!(
            load_processor_list("minecraft:ancient_city_start_degradation").len(),
            2
        );
        assert_eq!(
            load_processor_list("minecraft:ancient_city_walls_degradation").len(),
            3
        );
    }

    #[test]
    fn parses_street_processor_lists() {
        assert_eq!(load_processor_list("minecraft:street_plains").len(), 1);
        assert_eq!(load_processor_list("minecraft:street_savanna").len(), 1);
    }

    #[test]
    fn parses_trail_ruins_processor_lists() {
        assert_eq!(
            load_processor_list("minecraft:trail_ruins_houses_archaeology").len(),
            3
        );
    }

    #[test]
    fn parses_outpost_rot_without_a_block_filter() {
        let processors = load_processor_list("minecraft:outpost_rot");
        assert!(matches!(
            processors.as_ref(),
            [StructureProcessor::BlockRot {
                integrity,
                rottable_blocks: None,
            }] if (*integrity - 0.05).abs() < f32::EPSILON
        ));
    }
}
