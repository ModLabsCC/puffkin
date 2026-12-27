use puffkin_data::{
    BlockState,
    material_rule::{ConditionMaterialRule, MaterialCondition, MaterialRule, SequenceMaterialRule},
};

use super::MaterialRuleContext;
use crate::{
    ProtoChunk,
    chunk_system::generation_cache::SurfaceBiomeNeighborhood,
    generation::{
        noise::router::surface_height_sampler::SurfaceHeightEstimateSampler,
        surface::test_condition,
    },
};

enum Step {
    Apply(&'static MaterialRule),
    /// Continues at step `end` if the condition fails.
    Test {
        condition: &'static MaterialCondition,
        end: usize,
    },
}

/// A rule tree flattened into steps, without the branches of biomes that are not around the
/// chunk. The full tree holds hundreds of rules, mostly for other biomes. Without `biomes` it
/// keeps them all.
pub struct ChunkMaterialRules(Vec<Step>);

impl ChunkMaterialRules {
    pub(crate) fn new(
        rule: &'static MaterialRule,
        biomes: Option<&SurfaceBiomeNeighborhood>,
    ) -> Self {
        let mut rules = Self(Vec::new());
        rules.push(rule, biomes);
        rules
    }

    fn push(&mut self, rule: &'static MaterialRule, biomes: Option<&SurfaceBiomeNeighborhood>) {
        match rule {
            MaterialRule::Sequence(sequence) => {
                for rule in sequence.sequence {
                    self.push(rule, biomes);
                }
            }
            MaterialRule::Condition(condition) => {
                if let MaterialCondition::Biome(biome) = &condition.if_true
                    && let Some(biomes) = biomes
                {
                    if !biome.biome_is.iter().any(|b| biomes.contains_biome(b.id)) {
                        return;
                    }
                    if biomes.single_biome().is_some() {
                        self.push(condition.then_run, Some(biomes));
                        return;
                    }
                }
                let test = self.0.len();
                self.0.push(Step::Test {
                    condition: &condition.if_true,
                    end: 0,
                });
                self.push(condition.then_run, biomes);
                let steps = self.0.len();
                if steps == test + 1 {
                    self.0.pop();
                } else if let Step::Test { end, .. } = &mut self.0[test] {
                    *end = steps;
                }
            }
            _ => self.0.push(Step::Apply(rule)),
        }
    }

    /// Also returns down to which y the result holds, as long as the blocks in between are one
    /// run of solid ones.
    pub fn try_apply(
        &self,
        chunk: &mut ProtoChunk,
        context: &mut MaterialRuleContext,
        surface_height_estimate_sampler: &mut SurfaceHeightEstimateSampler,
    ) -> (Option<&'static BlockState>, i32) {
        context.run_bottom = i32::MIN;
        let state = self.find_state(chunk, context, surface_height_estimate_sampler);
        (state, context.run_bottom)
    }

    fn find_state(
        &self,
        chunk: &mut ProtoChunk,
        context: &mut MaterialRuleContext,
        surface_height_estimate_sampler: &mut SurfaceHeightEstimateSampler,
    ) -> Option<&'static BlockState> {
        let mut index = 0;
        while let Some(step) = self.0.get(index) {
            index += 1;
            match step {
                Step::Apply(rule) => {
                    let state = try_apply_material_rule(
                        rule,
                        chunk,
                        context,
                        surface_height_estimate_sampler,
                    );
                    if state.is_some() {
                        return state;
                    }
                }
                Step::Test { condition, end } => {
                    if !test_condition(condition, chunk, context, surface_height_estimate_sampler) {
                        index = *end;
                    }
                }
            }
        }
        None
    }
}

pub fn try_apply_material_rule(
    rule: &MaterialRule,
    chunk: &mut ProtoChunk,
    context: &mut MaterialRuleContext,
    surface_height_estimate_sampler: &mut SurfaceHeightEstimateSampler,
) -> Option<&'static BlockState> {
    match rule {
        MaterialRule::Badlands(_badlands) => Some(BadLandsMaterialRule::try_apply(context)),
        MaterialRule::Block(block) => Some(BlockMaterialRule::try_apply(block.result_state)),
        MaterialRule::Sequence(sequence) => {
            try_apply_sequence(sequence, chunk, context, surface_height_estimate_sampler)
        }
        MaterialRule::Condition(condition) => {
            try_apply_condition(condition, chunk, context, surface_height_estimate_sampler)
        }
        MaterialRule::OreVein(ore_vein) => context.try_apply_ore_vein(ore_vein),
    }
}

pub struct BadLandsMaterialRule;

impl BadLandsMaterialRule {
    pub fn try_apply(context: &mut MaterialRuleContext) -> &'static BlockState {
        // The bands change with every block.
        context.limit_run(context.block_pos_y);
        context.terrain_builder.get_terracotta_block(
            context.block_pos_x,
            context.block_pos_y,
            context.block_pos_z,
        )
    }
}

pub struct BlockMaterialRule;

impl BlockMaterialRule {
    pub const fn try_apply(state: &'static BlockState) -> &'static BlockState {
        state
    }
}

pub fn try_apply_sequence(
    rule: &SequenceMaterialRule,
    chunk: &mut ProtoChunk,
    context: &mut MaterialRuleContext,
    surface_height_estimate_sampler: &mut SurfaceHeightEstimateSampler,
) -> Option<&'static BlockState> {
    for seq in rule.sequence {
        if let Some(state) =
            try_apply_material_rule(seq, chunk, context, surface_height_estimate_sampler)
        {
            return Some(state);
        }
    }
    None
}

pub fn try_apply_condition(
    rule: &ConditionMaterialRule,
    chunk: &mut ProtoChunk,
    context: &mut MaterialRuleContext,
    surface_height_estimate_sampler: &mut SurfaceHeightEstimateSampler,
) -> Option<&'static BlockState> {
    if test_condition(
        &rule.if_true,
        chunk,
        context,
        surface_height_estimate_sampler,
    ) {
        return try_apply_material_rule(
            rule.then_run,
            chunk,
            context,
            surface_height_estimate_sampler,
        );
    }
    None
}
