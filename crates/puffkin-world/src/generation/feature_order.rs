use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use arc_swap::ArcSwapOption;
use puffkin_data::BlockState;
use puffkin_data::biome::Biome;
use puffkin_data::custom_biome;
use puffkin_data::placed_feature::PlacedFeature;
use puffkin_data::structures::GenerationStep;
use tracing::error;

use super::feature::features::fill_layer::FillLayerFeature;
use crate::world_info::FlatPresetSettings;

// The order of biomes in this array is used by FeatureSorter to break ties between otherwise independent features.
const OVERWORLD_BIOMES: &[&Biome] = &[
    &Biome::MUSHROOM_FIELDS,
    &Biome::DEEP_FROZEN_OCEAN,
    &Biome::FROZEN_OCEAN,
    &Biome::DEEP_COLD_OCEAN,
    &Biome::COLD_OCEAN,
    &Biome::DEEP_OCEAN,
    &Biome::OCEAN,
    &Biome::DEEP_LUKEWARM_OCEAN,
    &Biome::LUKEWARM_OCEAN,
    &Biome::WARM_OCEAN,
    &Biome::STONY_SHORE,
    &Biome::SWAMP,
    &Biome::MANGROVE_SWAMP,
    &Biome::SNOWY_SLOPES,
    &Biome::SNOWY_PLAINS,
    &Biome::SNOWY_BEACH,
    &Biome::WINDSWEPT_GRAVELLY_HILLS,
    &Biome::GROVE,
    &Biome::WINDSWEPT_HILLS,
    &Biome::SNOWY_TAIGA,
    &Biome::WINDSWEPT_FOREST,
    &Biome::TAIGA,
    &Biome::PLAINS,
    &Biome::MEADOW,
    &Biome::BEACH,
    &Biome::FOREST,
    &Biome::OLD_GROWTH_SPRUCE_TAIGA,
    &Biome::FLOWER_FOREST,
    &Biome::BIRCH_FOREST,
    &Biome::DARK_FOREST,
    &Biome::PALE_GARDEN,
    &Biome::SAVANNA_PLATEAU,
    &Biome::SAVANNA,
    &Biome::JUNGLE,
    &Biome::BADLANDS,
    &Biome::DESERT,
    &Biome::WOODED_BADLANDS,
    &Biome::JAGGED_PEAKS,
    &Biome::STONY_PEAKS,
    &Biome::FROZEN_RIVER,
    &Biome::RIVER,
    &Biome::ICE_SPIKES,
    &Biome::DAPPLED_FOREST,
    &Biome::OLD_GROWTH_PINE_TAIGA,
    &Biome::SUNFLOWER_PLAINS,
    &Biome::OLD_GROWTH_BIRCH_FOREST,
    &Biome::SPARSE_JUNGLE,
    &Biome::BAMBOO_JUNGLE,
    &Biome::ERODED_BADLANDS,
    &Biome::WINDSWEPT_SAVANNA,
    &Biome::CHERRY_GROVE,
    &Biome::FROZEN_PEAKS,
    &Biome::DRIPSTONE_CAVES,
    &Biome::LUSH_CAVES,
    &Biome::SULFUR_CAVES,
    &Biome::DEEP_DARK,
    &Biome::ICE_CAVES,
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct FeatureData {
    step: usize,
    encounter_index: usize,
    feature: PlacedFeature,
}

impl Ord for FeatureData {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (self.step, self.encounter_index, self.feature).cmp(&(
            other.step,
            other.encounter_index,
            other.feature,
        ))
    }
}

impl PartialOrd for FeatureData {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

const NETHER_BIOMES: &[&Biome] = &[
    &Biome::NETHER_WASTES,
    &Biome::SOUL_SAND_VALLEY,
    &Biome::CRIMSON_FOREST,
    &Biome::WARPED_FOREST,
    &Biome::BASALT_DELTAS,
];

const END_BIOMES: &[&Biome] = &[
    &Biome::THE_END,
    &Biome::END_HIGHLANDS,
    &Biome::END_MIDLANDS,
    &Biome::SMALL_END_ISLANDS,
    &Biome::END_BARRENS,
];

/// The features of all biomes that a dimension can have, in vanilla's order.
struct FeatureOrder {
    biome_ids: HashSet<u8>,
    features_per_step: Vec<Vec<PlacedFeature>>,
}

struct FeatureOrders {
    /// The [`custom_biome::version`] that they are for.
    version: u64,
    overworld: FeatureOrder,
    nether: FeatureOrder,
    end: FeatureOrder,
}

static FEATURE_ORDERS: ArcSwapOption<FeatureOrders> = ArcSwapOption::const_empty();

/// The orders for the biomes that are loaded now.
fn feature_orders() -> Arc<FeatureOrders> {
    let version = custom_biome::version();
    if let Some(orders) = &*FEATURE_ORDERS.load()
        && orders.version == version
    {
        return Arc::clone(orders);
    }
    let orders = Arc::new(FeatureOrders {
        version,
        overworld: FeatureOrder::of(OVERWORLD_BIOMES),
        nether: FeatureOrder::of(NETHER_BIOMES),
        end: FeatureOrder::of(END_BIOMES),
    });
    FEATURE_ORDERS.store(Some(Arc::clone(&orders)));
    orders
}

impl FeatureOrder {
    /// Generators can place added biomes in every dimension. Their features go behind all
    /// others, so that they don't change what grows in the biomes of vanilla.
    fn of(built_in: &[&Biome]) -> Self {
        let mut biomes: Vec<_> = built_in
            .iter()
            .filter_map(|biome| Biome::from_id(biome.id))
            .collect();
        let mut features_per_step = sort_features_per_step(&biomes);

        let added: Vec<_> = Biome::added().collect();
        for (step, features) in sort_features_per_step(&added).into_iter().enumerate() {
            if step == features_per_step.len() {
                features_per_step.push(Vec::new());
            }
            let of_step = &mut features_per_step[step];
            let known: HashSet<_> = of_step.iter().copied().collect();
            of_step.extend(
                features
                    .into_iter()
                    .filter(|feature| !known.contains(feature)),
            );
        }

        biomes.extend(added);
        Self {
            biome_ids: biomes.iter().map(|biome| biome.id).collect(),
            features_per_step,
        }
    }

    fn has_built_in(&self, biome_id: u8) -> bool {
        Biome::built_in(biome_id).is_some() && self.biome_ids.contains(&biome_id)
    }
}

/// The features that chunks are decorated with, and their order.
///
/// A feature's index in this order seeds its random numbers. Vanilla `FeatureSorter` makes the
/// order from all biomes that the world can have.
pub enum Decoration {
    /// Those of the biomes around a chunk, in the order of the whole dimension.
    BiomesOfDimension,
    /// The world has a single biome, so only its own features count.
    SingleBiome {
        features_per_step: Vec<Vec<PlacedFeature>>,
        /// These come after all other features.
        fill_layers: Vec<FillLayerFeature>,
    },
}

impl Decoration {
    /// Vanilla `FlatLevelGeneratorSettings.lakes`.
    pub(crate) const FLAT_WORLD_LAKES: [PlacedFeature; 2] = [
        PlacedFeature::LakeLavaUnderground,
        PlacedFeature::LakeLavaSurface,
    ];

    #[must_use]
    pub fn of_single_biome(biome: &Biome) -> Self {
        Self::SingleBiome {
            features_per_step: biome.features.iter().map(|step| step.to_vec()).collect(),
            fill_layers: Vec::new(),
        }
    }

    /// Vanilla `FlatLevelGeneratorSettings.adjustGenerationSettings`. `fill_layers` are the
    /// layers that only go in after everything else, with their height above the bottom of the
    /// world.
    #[must_use]
    pub fn of_flat_world(
        biome: &Biome,
        settings: &FlatPresetSettings,
        fill_layers: impl Iterator<Item = (i32, &'static BlockState)>,
        is_void: bool,
    ) -> Self {
        const LAKES: usize = GenerationStep::Lakes.ordinal();
        const UNDERGROUND_STRUCTURES: usize = GenerationStep::UndergroundStructures.ordinal();
        const SURFACE_STRUCTURES: usize = GenerationStep::SurfaceStructures.ordinal();

        let mut features_per_step = vec![Vec::new(); biome.features.len().max(LAKES + 1)];
        if settings.features && (!is_void || biome.id == Biome::THE_VOID.id) {
            for (step, features) in biome.features.iter().enumerate() {
                if !matches!(step, UNDERGROUND_STRUCTURES | SURFACE_STRUCTURES) {
                    features_per_step[step] = features.to_vec();
                }
            }
        }
        if settings.lakes {
            features_per_step[LAKES] = Self::FLAT_WORLD_LAKES.to_vec();
        }
        Self::SingleBiome {
            features_per_step,
            fill_layers: fill_layers
                .map(|(height, state)| FillLayerFeature { height, state })
                .collect(),
        }
    }
}

pub fn select_features(biome_ids: &[u8], step: usize) -> Vec<(usize, PlacedFeature)> {
    let orders = feature_orders();
    let order = [&orders.nether, &orders.end]
        .into_iter()
        .find(|order| biome_ids.iter().any(|id| order.has_built_in(*id)))
        .unwrap_or(&orders.overworld);
    let mut selected = HashSet::new();

    for biome_id in biome_ids {
        if !order.biome_ids.contains(biome_id) {
            continue;
        }
        if let Some(features) = Biome::from_id(*biome_id).and_then(|biome| biome.features.get(step))
        {
            selected.extend(features.iter().copied());
        }
    }

    order
        .features_per_step
        .get(step)
        .into_iter()
        .flatten()
        .copied()
        .enumerate()
        .filter(|(_, feature)| selected.contains(feature))
        .collect()
}

fn sort_features_per_step(biomes: &[&Biome]) -> Vec<Vec<PlacedFeature>> {
    let mut feature_indices = HashMap::new();
    let mut edges: BTreeMap<FeatureData, BTreeSet<FeatureData>> = BTreeMap::new();
    let mut max_steps = 0;

    for biome in biomes {
        max_steps = max_steps.max(biome.features.len());
        let mut biome_features = Vec::new();

        for (step, features) in biome.features.iter().enumerate() {
            for &feature in *features {
                let next_index = feature_indices.len();
                let encounter_index = *feature_indices.entry(feature).or_insert(next_index);
                let data = FeatureData {
                    step,
                    encounter_index,
                    feature,
                };
                edges.entry(data).or_default();
                biome_features.push(data);
            }
        }

        for pair in biome_features.windows(2) {
            edges.entry(pair[0]).or_default().insert(pair[1]);
        }
    }

    let mut discovered = BTreeSet::new();
    let mut visiting = BTreeSet::new();
    let mut sorted = Vec::with_capacity(edges.len());
    let mut has_cycle = false;
    for &feature in edges.keys() {
        has_cycle |= visit_feature(feature, &edges, &mut discovered, &mut visiting, &mut sorted);
    }
    if has_cycle {
        error!("Biomes list the same features in different orders");
    }
    sorted.reverse();

    let mut per_step = vec![Vec::new(); max_steps];
    for feature in sorted {
        per_step[feature.step].push(feature.feature);
    }
    per_step
}

/// Whether the features after this one lead back to it. Vanilla refuses to start then.
fn visit_feature(
    feature: FeatureData,
    edges: &BTreeMap<FeatureData, BTreeSet<FeatureData>>,
    discovered: &mut BTreeSet<FeatureData>,
    visiting: &mut BTreeSet<FeatureData>,
    sorted: &mut Vec<FeatureData>,
) -> bool {
    if discovered.contains(&feature) {
        return false;
    }
    if !visiting.insert(feature) {
        return true;
    }
    let mut has_cycle = false;
    if let Some(next_features) = edges.get(&feature) {
        for &next in next_features {
            has_cycle |= visit_feature(next, edges, discovered, visiting, sorted);
        }
    }
    visiting.remove(&feature);
    discovered.insert(feature);
    sorted.push(feature);
    has_cycle
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dry_grass_uses_vanilla_global_feature_index() {
        let orders = feature_orders();
        let step = &orders.overworld.features_per_step[9];
        assert_eq!(
            step.iter()
                .position(|feature| *feature == PlacedFeature::PatchDryGrassDesert),
            Some(72)
        );
        assert_eq!(
            step.iter()
                .position(|feature| *feature == PlacedFeature::PatchDryGrassBadlands),
            Some(74)
        );
        assert_eq!(
            step.iter()
                .position(|feature| *feature == PlacedFeature::TreesJungle),
            Some(10)
        );
    }

    #[test]
    fn biome_selection_keeps_global_indices_and_order() {
        let selected = select_features(&[Biome::SAVANNA.id, Biome::DESERT.id], 9);
        assert!(selected.windows(2).all(|pair| pair[0].0 < pair[1].0));
        assert!(selected.contains(&(72, PlacedFeature::PatchDryGrassDesert)));
        assert!(
            !selected
                .iter()
                .any(|(_, feature)| { *feature == PlacedFeature::PatchDryGrassBadlands })
        );

        let savanna_grass = selected
            .iter()
            .find(|(_, feature)| *feature == PlacedFeature::PatchGrassSavanna)
            .expect("savanna grass must be selected");
        assert_eq!(savanna_grass.0, 15);
    }

    #[test]
    fn features_of_added_biomes_come_after_all_others() {
        const FEATURES: &[&[PlacedFeature]] =
            &[&[PlacedFeature::Added(7), PlacedFeature::LakeLavaSurface]];
        let before = select_features(&[Biome::DESERT.id], 9);
        custom_biome::add(Biome {
            id: 230,
            registry_id: "puffkin_test:feature_order",
            features: FEATURES,
            ..Biome::PLAINS
        });

        assert_eq!(select_features(&[Biome::DESERT.id], 9), before);
        for neighbor in [Biome::DESERT.id, Biome::NETHER_WASTES.id] {
            let selected = select_features(&[neighbor, 230], 0);
            assert!(selected.ends_with(&[
                (selected[selected.len() - 2].0, PlacedFeature::Added(7)),
                (
                    selected[selected.len() - 2].0 + 1,
                    PlacedFeature::LakeLavaSurface
                ),
            ]));
        }
    }

    #[test]
    fn contradicting_orders_do_not_stop_the_server() {
        const FORWARD: &[&[PlacedFeature]] = &[&[PlacedFeature::Acacia, PlacedFeature::Bamboo]];
        const BACKWARD: &[&[PlacedFeature]] = &[&[PlacedFeature::Bamboo, PlacedFeature::Acacia]];
        let biome = |features| Biome {
            features,
            ..Biome::PLAINS
        };
        let sorted = sort_features_per_step(&[&biome(FORWARD), &biome(BACKWARD)]);
        assert_eq!(sorted[0].len(), 2);
    }

    #[test]
    fn selection_deduplicates_biomes_from_neighbor_chunks() {
        let once = select_features(&[Biome::DESERT.id], 9);
        let repeated = select_features(&[Biome::DESERT.id, Biome::DESERT.id, Biome::DESERT.id], 9);
        assert_eq!(once, repeated);
    }

    #[test]
    fn non_overworld_selection_preserves_local_indexing() {
        let selected = select_features(&[Biome::NETHER_WASTES.id], 9);
        assert!(!selected.is_empty());
        assert!(
            selected
                .iter()
                .enumerate()
                .all(|(index, (feature_index, _))| index == *feature_index)
        );
    }
}
