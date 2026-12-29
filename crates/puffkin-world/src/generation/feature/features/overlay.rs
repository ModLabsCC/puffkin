use puffkin_util::{math::position::BlockPos, random::RandomGenerator};

use crate::{
    generation::{feature::placed_features::PlacedFeatureWrapper, proto_chunk::GenerationCache},
    world::WorldPortalExt,
};

#[derive(Debug)]
pub struct OverlayFeature {
    pub features: Vec<PlacedFeatureWrapper>,
}

impl OverlayFeature {
    #[expect(clippy::too_many_arguments)]
    pub fn generate<T: GenerationCache>(
        &self,
        sequence: bool,
        chunk: &mut T,
        block_registry: &dyn WorldPortalExt,
        min_y: i16,
        height: u16,
        feature_name: puffkin_data::placed_feature::PlacedFeature,
        random: &mut RandomGenerator,
        origin: BlockPos,
    ) -> bool {
        let mut placed_any = false;
        for feature in &self.features {
            let placed = feature.generate(
                chunk,
                block_registry,
                min_y,
                height,
                feature_name,
                random,
                origin,
            );
            if sequence && !placed {
                return false;
            }
            placed_any |= placed;
        }
        sequence || placed_any
    }
}
