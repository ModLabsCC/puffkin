use std::sync::Arc;

use puffkin_data::BlockState;
use puffkin_data::enchantment::{EffectBlockPredicate, LevelBasedValue};
use puffkin_data::game_event::GameEvent;
use puffkin_util::math::boundingbox::BoundingBox;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_world::world::BlockFlags;

use crate::world::World;
use crate::world::game_event::GameEventContext;

/// Enchantment entity effect that replaces a disk of blocks around an offset position.
pub struct ReplaceDisk {
    pub radius: LevelBasedValue,
    pub height: LevelBasedValue,
    pub offset: Vector3<i32>,
    pub predicate: Option<EffectBlockPredicate>,
    pub block_state: &'static BlockState,
    pub trigger_game_event: Option<GameEvent>,
}

pub trait EffectBlockPredicateExt {
    fn test(&self, world: &World, pos: &BlockPos) -> bool;
}

impl EffectBlockPredicateExt for EffectBlockPredicate {
    fn test(&self, world: &World, pos: &BlockPos) -> bool {
        match self {
            Self::MatchingBlockTag {
                offset,
                tag: blocks,
            }
            | Self::MatchingBlocks { offset, blocks } => {
                let state = world.get_block_state_id(&pos.offset(*offset));
                blocks.contains(state.to_block_id().as_u16())
            }
            Self::MatchingFluids {
                offset,
                fluids,
                source_only,
            } => {
                let (fluid, state) = world.get_fluid_and_fluid_state(&pos.offset(*offset));
                fluids.contains(fluid.id) && (!source_only || state.is_source)
            }
            Self::Replaceable { offset } => {
                world.get_block_state(&pos.offset(*offset)).replaceable()
            }
            Self::Unobstructed { offset } => world
                .get_all_at_box(&BoundingBox::from_block(&pos.offset(*offset)))
                .iter()
                .all(|other| other.is_spectator() || !other.get_entity().blocks_building),
            Self::AnyOf { predicates } => predicates.iter().any(|it| it.test(world, pos)),
            Self::AllOf { predicates } => predicates.iter().all(|it| it.test(world, pos)),
            Self::Not { predicate } => !predicate.test(world, pos),
            Self::True => true,
        }
    }
}

impl ReplaceDisk {
    #[must_use]
    pub fn calculate_radius(&self, level: i32) -> f32 {
        self.radius.calculate(level)
    }

    #[must_use]
    pub fn calculate_height(&self, level: i32) -> f32 {
        self.height.calculate(level)
    }

    #[must_use]
    pub fn center_position(&self, origin: Vector3<f64>) -> BlockPos {
        BlockPos::containing_vec(origin).offset(self.offset)
    }

    #[must_use]
    pub fn is_in_radius(pos: &BlockPos, position: Vector3<f64>, dist: i32) -> bool {
        pos.dist_to_center_sqr(position.x, f64::from(pos.0.y) + 0.5, position.z)
            < f64::from(dist * dist)
    }

    /// Iterates through all candidate block positions within the disk region.
    pub fn iterate_blocks(
        &self,
        level: i32,
        position: Vector3<f64>,
    ) -> impl Iterator<Item = BlockPos> {
        let center_block = self.center_position(position);
        let dist = self.radius.calculate(level) as i32;
        let height = self.height.calculate(level) as i32;
        let start = center_block.offset(Vector3::new(-dist, 0, -dist));
        let end = center_block.offset(Vector3::new(dist, (height - 1).min(0), dist));
        BlockPos::between_closed(start, end)
            .filter(move |pos| Self::is_in_radius(pos, position, dist))
    }

    /// Applies the replace disk effect on the given world and position.
    pub fn apply(
        &self,
        world: &Arc<World>,
        enchantment_level: i32,
        entity: Option<&crate::entity::Entity>,
        position: Vector3<f64>,
    ) {
        let mut changed = false;
        let source = entity.and_then(|entity| world.get_entity_by_id(entity.entity_id));
        if source
            .as_ref()
            .is_some_and(|source| source.get_mob().is_some())
            && !world.level_info.load().game_rules.mob_griefing
        {
            return;
        }
        for pos in self.iterate_blocks(enchantment_level, position) {
            let passes_predicate = self.predicate.as_ref().is_none_or(|p| p.test(world, &pos));
            if !passes_predicate {
                continue;
            }

            let new_state = self.block_state;
            let old_state_id = world.set_block_state(&pos, new_state.id, BlockFlags::NOTIFY_ALL);
            if old_state_id != new_state.id {
                changed = true;
                if let Some(event) = self.trigger_game_event {
                    world.emit_game_event_with_context(
                        event.name(),
                        pos.to_centered_f64(),
                        &GameEventContext::new(source.as_deref(), None),
                    );
                }
            }
        }
        if changed {
            world.flush_block_updates();
        }
    }
}

impl super::EnchantmentEntityEffectExt for ReplaceDisk {
    fn apply(
        &self,
        world: &Arc<World>,
        enchantment_level: i32,
        _owner: Option<&Arc<crate::entity::player::Player>>,
        entity: Option<&crate::entity::Entity>,
        position: Vector3<f64>,
    ) {
        self.apply(world, enchantment_level, entity, position);
    }
}
