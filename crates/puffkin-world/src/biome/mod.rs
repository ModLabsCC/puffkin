#![expect(
    clippy::inline_always,
    reason = "`with_avx2!` only compiles code that is inlined for AVX2"
)]

use rustc_hash::FxHashSet;
use sha2::{Digest, Sha256};
use std::cell::Cell;
use std::sync::LazyLock;

use puffkin_data::chunk::{Biome, BiomeTree, NETHER_BIOME_SOURCE, OVERWORLD_BIOME_SOURCE};
use puffkin_util::with_avx2;

use crate::generation::noise::router::multi_noise_sampler::MultiNoiseSampler;
use crate::world_info::BiomeSource;

/// Adds a biome with the content of the plains.
#[cfg(test)]
pub(crate) fn add_biome(id: u8, registry_id: &'static str) {
    puffkin_data::custom_biome::add(Biome {
        id,
        registry_id,
        ..Biome::PLAINS
    });
}

pub mod cached_chunk_resolver;
pub mod end;
pub mod multi_noise;
pub mod position_finder;

pub use position_finder::{
    Climate, ClimateSampler, DistanceMetric, FittestPositionFinder, FittestPositionFinderResult,
    ParameterList, RTree, RTreeLeaf, RTreeNode, RTreeSubTree, SpawnFinder, SpawnFinderResult,
};
pub use puffkin_data::chunk::{
    Parameter, ParameterPoint, ParameterRange, TargetPoint, quantize_coord, unquantize_coord,
};

/// Where the depth is in a climate.
const DEPTH: usize = 4;

/// How far `value` is outside of a range.
#[inline(always)]
fn distance_to_range(value: i32, min: i32, max: i32) -> i32 {
    (value - max + 1).max(min - value).max(0)
}

/// The bounds of a node without its depth. The lanes of the depth and behind the last parameter
/// are empty, so that the others fill a vector register.
#[repr(C, align(64))]
#[derive(Clone, Copy)]
struct FlatBounds {
    min: [i32; 8],
    max: [i32; 8],
}

impl FlatBounds {
    fn new(parameters: &[ParameterRange; 7]) -> Self {
        let lane = |i: usize| parameters.get(i).filter(|_| i != DEPTH);
        Self {
            min: std::array::from_fn(|i| lane(i).map_or(0, |range| range.min as i32)),
            max: std::array::from_fn(|i| lane(i).map_or(1, |range| range.max as i32)),
        }
    }

    fn union(self, other: &Self) -> Self {
        Self {
            min: std::array::from_fn(|i| self.min[i].min(other.min[i])),
            max: std::array::from_fn(|i| self.max[i].max(other.max[i])),
        }
    }

    #[inline(always)]
    fn squared_distance(&self, p: &[i32; 8]) -> i64 {
        let mut distance = 0;
        for i in 0..8 {
            let d = distance_to_range(p[i], self.min[i], self.max[i]);
            distance += i64::from(d) * i64::from(d);
        }
        distance
    }
}

/// The children of a branch, or a leaf.
#[derive(Clone, Copy)]
struct FlatLink {
    child_or_leaf: i32,
    len: u32,
}

struct FlatLeaf {
    biome: &'static Biome,
    node: usize,
    group: usize,
}

/// The leaves with the same range of depths.
///
/// Within a column of a chunk, only the depth changes. It moves all leaves of a group away by the
/// same distance, so one search in each group is enough for the whole column.
struct DepthGroup {
    min: i32,
    max: i32,
    root: FlatLink,
}

impl DepthGroup {
    #[inline]
    fn squared_distance(&self, depth: i32) -> i64 {
        i64::from(distance_to_range(depth, self.min, self.max)).pow(2)
    }
}

/// Vanilla's trees have 4.
const MAX_DEPTH_GROUPS: usize = 8;

/// The biome tree of vanilla, split into one tree for each range of depths.
struct FlatBiomeTree {
    bounds: Box<[FlatBounds]>,
    links: Box<[FlatLink]>,
    /// In the order in which vanilla's search finds them.
    leaves: Box<[FlatLeaf]>,
    groups: Box<[DepthGroup]>,
}

/// A squared distance and the leaf that has it. Vanilla takes the first of equally close leaves,
/// which is the lower one here.
type Closest = (i64, usize);

/// A climate without its depth, and the depth.
fn split_depth(point: &TargetPoint) -> ([i32; 8], i32) {
    let parameters = point.to_parameter_array();
    let mut climate = std::array::from_fn(|i| {
        parameters.get(i).map_or(0, |&value| {
            value.clamp(-1_000_000_000, 1_000_000_000) as i32
        })
    });
    let depth = std::mem::take(&mut climate[DEPTH]);
    (climate, depth)
}

impl FlatBiomeTree {
    fn from_tree(root: &'static BiomeTree) -> Self {
        fn collect_leaves(
            node: &'static BiomeTree,
            leaves: &mut Vec<(&'static [ParameterRange; 7], &'static Biome)>,
        ) {
            match node {
                BiomeTree::Leaf { parameters, biome } => leaves.push((parameters, biome)),
                BiomeTree::Branch { nodes, .. } => {
                    for node in *nodes {
                        collect_leaves(node, leaves);
                    }
                }
            }
        }

        /// Adds the part of `node` that has leaves of the depth. `next_leaf` counts all leaves.
        fn build(
            node: &'static BiomeTree,
            depth: &ParameterRange,
            next_leaf: &mut usize,
            nodes: &mut Vec<(FlatBounds, FlatLink)>,
        ) -> Option<(FlatBounds, FlatLink)> {
            match node {
                BiomeTree::Leaf { parameters, .. } => {
                    let leaf = *next_leaf;
                    *next_leaf += 1;
                    (parameters[DEPTH] == *depth).then(|| {
                        let link = FlatLink {
                            child_or_leaf: !(leaf as i32),
                            len: 0,
                        };
                        (FlatBounds::new(parameters), link)
                    })
                }
                BiomeTree::Branch {
                    nodes: children, ..
                } => {
                    let children: Vec<_> = children
                        .iter()
                        .filter_map(|child| build(child, depth, next_leaf, nodes))
                        .collect();
                    let bounds = children
                        .iter()
                        .map(|(bounds, _)| *bounds)
                        .reduce(|all, bounds| all.union(&bounds))?;
                    let link = FlatLink {
                        child_or_leaf: nodes.len() as i32,
                        len: children.len() as u32,
                    };
                    nodes.extend(children);
                    Some((bounds, link))
                }
            }
        }

        let mut leaves = Vec::new();
        collect_leaves(root, &mut leaves);
        let mut depths: Vec<&ParameterRange> = Vec::new();
        let mut leaves: Box<[FlatLeaf]> = leaves
            .into_iter()
            .map(|(parameters, biome)| {
                let depth = &parameters[DEPTH];
                let group = depths.iter().position(|&other| other == depth);
                let group = group.unwrap_or_else(|| {
                    depths.push(depth);
                    depths.len() - 1
                });
                FlatLeaf {
                    biome,
                    node: 0,
                    group,
                }
            })
            .collect();
        debug_assert!(depths.len() <= MAX_DEPTH_GROUPS);

        let mut nodes = Vec::with_capacity(leaves.len() * 5 / 4);
        let groups = depths
            .into_iter()
            .filter_map(|depth| {
                let (_, root) = build(root, depth, &mut 0, &mut nodes)?;
                Some(DepthGroup {
                    min: depth.min as i32,
                    max: depth.max as i32,
                    root,
                })
            })
            .collect();
        for (node, (_, link)) in nodes.iter().enumerate() {
            if link.child_or_leaf < 0 {
                leaves[!link.child_or_leaf as usize].node = node;
            }
        }
        let (bounds, links): (Vec<_>, Vec<_>) = nodes.into_iter().unzip();
        Self {
            bounds: bounds.into_boxed_slice(),
            links: links.into_boxed_slice(),
            leaves,
            groups,
        }
    }

    fn squared_distance(&self, leaf: usize, climate: &[i32; 8], depth: i32) -> i64 {
        let FlatLeaf { node, group, .. } = self.leaves[leaf];
        self.bounds[node].squared_distance(climate) + self.groups[group].squared_distance(depth)
    }

    /// The biome of one climate. `last` is the leaf of the previous one, which vanilla only
    /// leaves for a closer one.
    fn get(&self, point: &TargetPoint, last: &mut Option<usize>) -> &'static Biome {
        let (climate, depth) = split_depth(point);
        let last_distance = last.map_or(i64::MAX, |leaf| {
            self.squared_distance(leaf, &climate, depth)
        });
        let mut closest = (last_distance, last.unwrap_or(usize::MAX));
        for group in &self.groups {
            // Another leaf at the same distance can still be the first one.
            let bound = closest.0.min(last_distance - 1) + 1;
            let depth_distance = group.squared_distance(depth);
            if let Some((distance, leaf)) =
                search(self, group.root, &climate, bound - depth_distance)
            {
                closest = closest.min((distance + depth_distance, leaf));
            }
        }
        *last = Some(closest.1);
        self.leaves[closest.1].biome
    }

    #[inline(always)]
    fn search(&self, root: FlatLink, climate: &[i32; 8], bound: i64) -> Option<Closest> {
        let mut stack = [(0, 0); MAX_TREE_DEPTH];
        let mut depth = 0;
        let mut closest = None;
        let mut bound = bound;
        let children = |link: FlatLink| {
            let first = link.child_or_leaf as usize;
            (first, first + link.len as usize)
        };
        let (mut node, mut end) = children(root);
        loop {
            while node < end {
                let index = node;
                node += 1;
                let distance = self.bounds[index].squared_distance(climate);
                if distance >= bound {
                    continue;
                }
                let link = self.links[index];
                if link.child_or_leaf < 0 {
                    bound = distance;
                    closest = Some((distance, !link.child_or_leaf as usize));
                    if distance == 0 {
                        return closest;
                    }
                } else {
                    stack[depth] = (node, end);
                    depth += 1;
                    (node, end) = children(link);
                }
            }
            if depth == 0 {
                return closest;
            }
            depth -= 1;
            (node, end) = stack[depth];
        }
    }
}

/// Vanilla's trees have up to 6 children in every node.
const MAX_TREE_DEPTH: usize = 16;

with_avx2! {
    /// The first of the closest leaves below `root` that are closer than `bound`.
    fn search(
        tree: &FlatBiomeTree,
        root: FlatLink,
        climate: &[i32; 8],
        bound: i64,
    ) -> Option<Closest> {
        tree.search(root, climate, bound)
    }
}

/// The closest leaf of each depth group in one column.
#[derive(Clone, Copy)]
struct ColumnBiomes {
    climate: [i32; 8],
    closest: [Closest; MAX_DEPTH_GROUPS],
}

/// Looks up the biomes of a chunk one after another, with the same result as
/// [`MultiNoiseBiomeSupplier::biome`].
pub struct ChunkBiomeLookup {
    tree: &'static FlatBiomeTree,
    columns: [Option<ColumnBiomes>; BIOME_COLUMNS],
    last: Option<usize>,
}

/// How many columns of biomes a chunk has.
const BIOME_COLUMNS: usize = 16;

impl ChunkBiomeLookup {
    /// `column` is any number for the column of `point`.
    pub fn biome(&mut self, column: usize, point: &TargetPoint) -> &'static Biome {
        let (climate, depth) = split_depth(point);
        let known = self.columns[column].filter(|column| column.climate == climate);
        let column = known.unwrap_or_else(|| {
            let found = self.search_column(column, climate);
            self.columns[column] = Some(found);
            found
        });
        let tree = self.tree;
        let closest = tree
            .groups
            .iter()
            .zip(column.closest)
            .map(|(group, (distance, leaf))| (distance + group.squared_distance(depth), leaf))
            .min();
        let Some((distance, mut leaf)) = closest else {
            return &Biome::PLAINS;
        };
        // Vanilla only leaves the last biome for a closer one.
        if let Some(last) = self.last
            && last != leaf
            && tree.squared_distance(last, &climate, depth) == distance
        {
            leaf = last;
        }
        self.last = Some(leaf);
        tree.leaves[leaf].biome
    }

    fn search_column(&self, column: usize, climate: [i32; 8]) -> ColumnBiomes {
        let tree = self.tree;
        // The leaves of the column next to it are close to this one too.
        let neighbor = column
            .checked_sub(1)
            .and_then(|column| self.columns[column]);
        let mut closest = [(i64::MAX, 0); MAX_DEPTH_GROUPS];
        for (i, (group, closest)) in tree.groups.iter().zip(&mut closest).enumerate() {
            let bound = neighbor.map_or(i64::MAX, |neighbor| {
                let node = tree.leaves[neighbor.closest[i].1].node;
                tree.bounds[node].squared_distance(&climate) + 1
            });
            if let Some(found) = search(tree, group.root, &climate, bound) {
                *closest = found;
            }
        }
        ColumnBiomes { climate, closest }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FlatTreeKind {
    Overworld,
    Nether,
}

static OVERWORLD_FLAT_TREE: LazyLock<FlatBiomeTree> =
    LazyLock::new(|| FlatBiomeTree::from_tree(&OVERWORLD_BIOME_SOURCE));
static NETHER_FLAT_TREE: LazyLock<FlatBiomeTree> =
    LazyLock::new(|| FlatBiomeTree::from_tree(&NETHER_BIOME_SOURCE));

thread_local! {
    /// The leaf of the last biome of this thread, with the tree it came from. Vanilla stores
    /// `lastResult` on the `RTree` itself rather than sharing one across all of them.
    static LAST_FLAT_LEAF: Cell<Option<(FlatTreeKind, usize)>> = const { Cell::new(None) };
}

pub fn reset_last_biome_leaf() {
    LAST_FLAT_LEAF.set(None);
}

pub trait BiomeSupplier {
    fn biome(&self, x: i32, y: i32, z: i32, noise: &mut MultiNoiseSampler<'_>) -> &'static Biome;
}

#[derive(Clone, Copy)]
pub struct MultiNoiseBiomeSupplier {
    source: &'static BiomeTree,
    flat_kind: FlatTreeKind,
}

impl MultiNoiseBiomeSupplier {
    pub const OVERWORLD: Self = Self::new(&OVERWORLD_BIOME_SOURCE, FlatTreeKind::Overworld);
    pub const NETHER: Self = Self::new(&NETHER_BIOME_SOURCE, FlatTreeKind::Nether);

    #[must_use]
    pub fn from_preset(preset: &str) -> Option<Self> {
        let preset = preset.strip_prefix("minecraft:").unwrap_or(preset);
        match preset {
            "overworld" | "large_biomes" | "amplified" => Some(Self::OVERWORLD),
            "nether" => Some(Self::NETHER),
            _ => None,
        }
    }

    const fn new(source: &'static BiomeTree, flat_kind: FlatTreeKind) -> Self {
        Self { source, flat_kind }
    }

    fn flat_tree(&self) -> &'static FlatBiomeTree {
        match self.flat_kind {
            FlatTreeKind::Overworld => &OVERWORLD_FLAT_TREE,
            FlatTreeKind::Nether => &NETHER_FLAT_TREE,
        }
    }

    #[must_use]
    pub fn chunk_lookup(&self) -> ChunkBiomeLookup {
        ChunkBiomeLookup {
            tree: self.flat_tree(),
            columns: [None; BIOME_COLUMNS],
            last: None,
        }
    }
}

impl BiomeSupplier for MultiNoiseBiomeSupplier {
    fn biome(&self, x: i32, y: i32, z: i32, noise: &mut MultiNoiseSampler<'_>) -> &'static Biome {
        let point = noise.sample(x, y, z);
        let mut last = LAST_FLAT_LEAF
            .get()
            .and_then(|(kind, leaf)| (kind == self.flat_kind).then_some(leaf));
        let biome = self.flat_tree().get(&point, &mut last);
        LAST_FLAT_LEAF.set(last.map(|leaf| (self.flat_kind, leaf)));
        biome
    }
}

#[derive(Clone, Copy)]
pub struct FixedBiomeSupplier {
    pub biome: &'static Biome,
}

impl FixedBiomeSupplier {
    #[must_use]
    pub const fn new(biome: &'static Biome) -> Self {
        Self { biome }
    }
}

impl BiomeSupplier for FixedBiomeSupplier {
    fn biome(
        &self,
        _x: i32,
        _y: i32,
        _z: i32,
        _noise: &mut MultiNoiseSampler<'_>,
    ) -> &'static Biome {
        self.biome
    }
}

#[derive(Clone, Copy)]
pub enum ActiveBiomeSupplier {
    MultiNoise(MultiNoiseBiomeSupplier),
    End(end::TheEndBiomeSupplier),
    Fixed(FixedBiomeSupplier),
}

impl BiomeSupplier for ActiveBiomeSupplier {
    fn biome(&self, x: i32, y: i32, z: i32, noise: &mut MultiNoiseSampler<'_>) -> &'static Biome {
        match self {
            Self::MultiNoise(supplier) => supplier.biome(x, y, z, noise),
            Self::End(supplier) => supplier.biome(x, y, z, noise),
            Self::Fixed(supplier) => supplier.biome(x, y, z, noise),
        }
    }
}

impl ActiveBiomeSupplier {
    #[must_use]
    pub fn possible_biomes(&self) -> FxHashSet<u16> {
        fn collect(tree: &BiomeTree, biomes: &mut FxHashSet<u16>) {
            match tree {
                BiomeTree::Leaf { biome, .. } => {
                    biomes.insert(u16::from(biome.id));
                }
                BiomeTree::Branch { nodes, .. } => {
                    for node in *nodes {
                        collect(node, biomes);
                    }
                }
            }
        }

        match self {
            Self::MultiNoise(supplier) => {
                let mut biomes = FxHashSet::default();
                collect(supplier.source, &mut biomes);
                biomes
            }
            Self::End(_) => end::TheEndBiomeSupplier::POSSIBLE_BIOMES
                .iter()
                .map(|biome| u16::from(biome.id))
                .collect(),
            Self::Fixed(supplier) => std::iter::once(u16::from(supplier.biome.id)).collect(),
        }
    }

    /// Whether this server knows the biomes of `source`.
    pub fn check(source: &BiomeSource) -> Result<(), String> {
        let unsupported = match source {
            BiomeSource::Fixed { biome, .. } => {
                (Biome::from_name(biome).is_none()).then(|| format!("there is no biome {biome}"))
            }
            BiomeSource::WithPreset { preset, .. } => MultiNoiseBiomeSupplier::from_preset(preset)
                .is_none()
                .then(|| format!("the biome preset {preset} is not supported")),
            BiomeSource::Simple { biome_type } => (biome_type != "minecraft:the_end")
                .then(|| format!("the biome source {biome_type} is not supported")),
        };
        unsupported.map_or(Ok(()), Err)
    }

    #[must_use]
    pub fn from_biome_source(
        source: Option<&BiomeSource>,
        dimension: &puffkin_data::dimension::Dimension,
    ) -> Self {
        match source {
            Some(BiomeSource::Fixed { biome, .. }) => {
                let resolved = puffkin_data::biome::Biome::from_name(biome)
                    .unwrap_or(&puffkin_data::biome::Biome::PLAINS);
                Self::Fixed(FixedBiomeSupplier::new(resolved))
            }
            Some(BiomeSource::WithPreset { preset, .. }) => {
                let clean = preset.strip_prefix("minecraft:").unwrap_or(preset);
                if clean == "nether" {
                    Self::MultiNoise(MultiNoiseBiomeSupplier::NETHER)
                } else {
                    Self::MultiNoise(MultiNoiseBiomeSupplier::OVERWORLD)
                }
            }
            Some(BiomeSource::Simple { biome_type }) => {
                let clean = biome_type.strip_prefix("minecraft:").unwrap_or(biome_type);
                if clean == "the_end" {
                    Self::End(end::TheEndBiomeSupplier)
                } else if clean == "the_nether" {
                    Self::MultiNoise(MultiNoiseBiomeSupplier::NETHER)
                } else {
                    Self::from_dimension(dimension)
                }
            }
            None => Self::from_dimension(dimension),
        }
    }

    #[must_use]
    pub fn from_dimension(dimension: &puffkin_data::dimension::Dimension) -> Self {
        if dimension == &puffkin_data::dimension::Dimension::THE_END {
            Self::End(end::TheEndBiomeSupplier)
        } else if dimension == &puffkin_data::dimension::Dimension::THE_NETHER {
            Self::MultiNoise(MultiNoiseBiomeSupplier::NETHER)
        } else {
            Self::MultiNoise(MultiNoiseBiomeSupplier::OVERWORLD)
        }
    }
}

#[must_use]
pub fn hash_seed(seed: u64) -> i64 {
    let mut hasher = Sha256::new();
    hasher.update(seed.to_le_bytes());
    let result = hasher.finalize();
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&result[..8]);
    i64::from_le_bytes(bytes)
}

#[cfg(test)]
mod test {
    use puffkin_data::{chunk::Biome, dimension::Dimension};
    use puffkin_util::random::{RandomImpl, legacy_rand::LegacyRand};
    use serde::Deserialize;

    use crate::{
        ProtoChunk, chunk::palette::VANILLA_BIOME_BITS,
        generation::noise::router::multi_noise_sampler::MultiNoiseSampler,
    };

    use super::{BIOME_COLUMNS, BiomeSupplier, MultiNoiseBiomeSupplier, TargetPoint, hash_seed};

    #[test]
    fn biome_desert() {
        use crate::generation::generator::{GeneratorInit, VanillaGenerator};
        use puffkin_util::world_seed::Seed;
        let seed = 13579;
        let generator = VanillaGenerator::new(Seed(seed as u64), Dimension::OVERWORLD);
        let mut sampler = MultiNoiseSampler::generate(&generator.base_router.multi_noise);
        let biome = MultiNoiseBiomeSupplier::OVERWORLD.biome(-24, 1, 8, &mut sampler);
        assert_eq!(biome, &Biome::DESERT);
    }

    #[test]
    fn wide_area_surface() {
        use crate::generation::generator::{GeneratorInit, VanillaGenerator, WorldGenerator};
        use crate::generation::noise::router::multi_noise_sampler::MultiNoiseSampler;
        use puffkin_util::world_seed::Seed;
        #[derive(Deserialize)]
        struct BiomeData {
            x: i32,
            z: i32,
            data: Vec<(i32, i32, i32, u8)>,
        }

        let expected_data: Vec<BiomeData> =
            include_json!("../../../../assets/tests/biome_no_blend_no_beard_0.json");

        let seed = 0;
        let world_gen = WorldGenerator::Noise(std::sync::Arc::new(VanillaGenerator::new(
            Seed(seed as u64),
            Dimension::OVERWORLD,
        )));
        let WorldGenerator::Noise(generator) = &world_gen else {
            unreachable!()
        };

        for data in expected_data {
            let chunk_x = data.x;
            let chunk_z = data.z;

            let mut chunk = ProtoChunk::new(chunk_x, chunk_z, &world_gen);

            let mut multi_noise_sampler =
                MultiNoiseSampler::generate(&generator.base_router.multi_noise);

            chunk.populate_biomes(generator, &mut multi_noise_sampler);

            for (biome_x, biome_y, biome_z, biome_id) in data.data {
                let calculated_biome = chunk.get_biome(biome_x, biome_y, biome_z);

                assert_eq!(
                    biome_id,
                    calculated_biome.id,
                    "Expected {:?} was {:?} at {},{},{} ({},{})",
                    Biome::from_id(biome_id),
                    calculated_biome,
                    biome_x,
                    biome_y,
                    biome_z,
                    data.x,
                    data.z
                );
            }
        }
    }

    /// With climates in large steps, so that many leaves are equally close.
    #[test]
    fn lookups_find_the_same_biomes_as_vanillas_search() {
        let mut random = LegacyRand::from_seed(1);
        for supplier in [
            MultiNoiseBiomeSupplier::OVERWORLD,
            MultiNoiseBiomeSupplier::NETHER,
        ] {
            let tree = supplier.flat_tree();
            let (mut vanilla_last, mut last) = (None, None);
            for _ in 0..200 {
                let mut lookup = supplier.chunk_lookup();
                let mut vanilla_chunk_last = None;
                let columns: [[i64; 5]; BIOME_COLUMNS] = std::array::from_fn(|_| {
                    std::array::from_fn(|_| i64::from(random.next_bounded_i32(51) - 25) * 500)
                });
                for depth in -5..=13 {
                    for (column, climate) in columns.iter().enumerate() {
                        let &[temperature, humidity, continentalness, erosion, weirdness] = climate;
                        let point = TargetPoint {
                            temperature,
                            humidity,
                            continentalness,
                            erosion,
                            depth: depth * 1000,
                            weirdness,
                        };
                        let parameters = point.to_parameter_array();
                        assert_eq!(
                            tree.get(&point, &mut last),
                            supplier.source.get(&parameters, &mut vanilla_last),
                            "{parameters:?}"
                        );
                        assert_eq!(
                            lookup.biome(column, &point),
                            supplier.source.get(&parameters, &mut vanilla_chunk_last),
                            "{parameters:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn hash_seed_test() {
        let hashed_seed = hash_seed(0);
        assert_eq!(8794265229978523055, hashed_seed);

        let hashed_seed = hash_seed((-777i64) as u64);
        assert_eq!(-1087248400229165450, hashed_seed);
    }

    #[test]
    fn proper_network_bits_per_entry() {
        let id_to_test = 1 << VANILLA_BIOME_BITS;
        assert!(
            Biome::from_id(id_to_test).is_none(),
            "We need to update our constants!"
        );
    }

    /// A leaf cached from one dimension's biome tree must never seed another dimension's
    /// search, or the Nether fills with overworld biomes (and their mobs and features).
    #[test]
    fn nether_chunks_only_contain_nether_biomes() {
        use crate::generation::generator::{GeneratorInit, VanillaGenerator, WorldGenerator};
        use crate::generation::noise::router::multi_noise_sampler::MultiNoiseSampler;
        use puffkin_util::world_seed::Seed;

        let fill = |dimension: Dimension, chunk_x: i32, chunk_z: i32| -> Vec<u8> {
            let world_gen = WorldGenerator::Noise(std::sync::Arc::new(VanillaGenerator::new(
                Seed(0),
                dimension,
            )));
            let WorldGenerator::Noise(generator) = &world_gen else {
                unreachable!()
            };
            let mut chunk = ProtoChunk::new(chunk_x, chunk_z, &world_gen);
            let mut sampler = MultiNoiseSampler::generate(&generator.base_router.multi_noise);
            chunk.populate_biomes(generator, &mut sampler);
            let mut biomes = Vec::new();
            for y in 0..8 {
                for x in 0..4 {
                    for z in 0..4 {
                        biomes.push(chunk.get_biome(x, y, z).id);
                    }
                }
            }
            biomes
        };

        // Warm the thread-local leaf cache with overworld leaves, then generate a Nether
        // chunk on the same thread.
        let _ = fill(Dimension::OVERWORLD, 0, 0);
        let nether = fill(Dimension::THE_NETHER, 0, 0);

        let nether_ids: Vec<u8> = [
            "nether_wastes",
            "soul_sand_valley",
            "crimson_forest",
            "warped_forest",
            "basalt_deltas",
        ]
        .iter()
        .map(|name| Biome::from_name(name).unwrap().id)
        .collect();

        let leaked: Vec<&str> = nether
            .iter()
            .filter(|id| !nether_ids.contains(id))
            .filter_map(|id| Biome::from_id(*id).map(|biome| biome.registry_id))
            .collect();
        assert!(
            leaked.is_empty(),
            "non-Nether biomes generated in a Nether chunk: {leaked:?}"
        );
    }
}
