use std::sync::Arc;

use puffkin_data::{
    Block, BlockDirection, BlockState,
    entity::EntityType,
    tag::{Block as BlockTag, Taggable},
};
use puffkin_util::math::{
    boundingbox::{BoundingBox, EntityDimensions},
    position::BlockPos,
    vector3::Vector3,
    wrap_degrees,
};

use crate::entity::r#type::from_entity;
use crate::entity::{Entity, EntityBase, mob::spawn::EntitySpawnReason};
use crate::world::World;

#[derive(Clone, Copy)]
pub enum SpawnStrategy {
    OnTopOfCollider,
    OnTopOfColliderNoLeaves,
    LegacyIronGolem,
}

impl SpawnStrategy {
    fn can_spawn_on(self, state: &BlockState, above_state: &BlockState) -> bool {
        match self {
            Self::OnTopOfCollider | Self::OnTopOfColliderNoLeaves => {
                above_state.get_block_collision_shapes().next().is_none()
                    && (!matches!(self, Self::OnTopOfColliderNoLeaves)
                        || !state.id.to_block().has_tag(&BlockTag::MINECRAFT_LEAVES))
                    && state.is_collision_face_full(BlockDirection::Up)
            }
            Self::LegacyIronGolem => {
                let block = Block::from_state_id(state.id);
                let forbidden = block.works_like(&Block::COBWEB)
                    || block.works_like(&Block::CACTUS)
                    || block.works_like(&Block::GLASS_PANE)
                    || block.name.ends_with("_stained_glass_pane")
                    || block.name.ends_with("_stained_glass")
                    || block.has_tag(&BlockTag::MINECRAFT_LEAVES)
                    || block.works_like(&Block::CONDUIT)
                    || block.works_like(&Block::ICE)
                    || block.works_like(&Block::TNT)
                    || block.works_like(&Block::GLOWSTONE)
                    || block.works_like(&Block::BEACON)
                    || block.works_like(&Block::SEA_LANTERN)
                    || block == &Block::FROSTED_ICE
                    || block.works_like(&Block::TINTED_GLASS)
                    || block.works_like(&Block::GLASS);
                !forbidden
                    && (above_state.is_air() || above_state.is_liquid())
                    && (state.is_solid() || block.works_like(&Block::POWDER_SNOW))
            }
        }
    }
}

#[expect(clippy::too_many_arguments)]
pub fn try_spawn_mob(
    entity_type: &'static EntityType,
    reason: EntitySpawnReason,
    world: &Arc<World>,
    start: &BlockPos,
    spawn_attempts: i32,
    spawn_range_xz: i32,
    spawn_range_y: i32,
    strategy: SpawnStrategy,
    check_collisions: bool,
) -> Option<Arc<dyn EntityBase>> {
    let random = world.random();
    for _ in 0..spawn_attempts {
        let dx = random.next_inbetween_i32(-spawn_range_xz, spawn_range_xz);
        let dz = random.next_inbetween_i32(-spawn_range_xz, spawn_range_xz);
        let search_pos = start.add(dx, spawn_range_y, dz);
        let in_border = world
            .worldborder
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains_block(search_pos.0.x, search_pos.0.z);
        if !in_border {
            continue;
        }
        let Some(spawn_pos) =
            move_to_possible_spawn_position(world, spawn_range_y, search_pos, strategy)
        else {
            continue;
        };

        let position = Vector3::new(
            f64::from(spawn_pos.0.x) + 0.5,
            f64::from(spawn_pos.0.y),
            f64::from(spawn_pos.0.z) + 0.5,
        );
        if check_collisions {
            let dimensions = EntityDimensions::new(
                entity_type.dimension[0],
                entity_type.dimension[1],
                entity_type.eye_height,
            );
            let bounding_box =
                BoundingBox::new_from_pos(position.x, position.y, position.z, &dimensions);
            if !world.is_space_empty(bounding_box) {
                continue;
            }
        }

        let spawned = from_entity(Entity::new(world.clone(), position, entity_type));
        let mob = spawned.get_mob()?;
        let entity = mob.get_entity();
        entity.set_rotation(wrap_degrees(random.next_f32() * 360.0), 0.0);
        entity.body_yaw.store(entity.yaw.load());
        mob.finalize_spawn(world, reason, None);
        if check_collisions
            && !world
                .no_entity_collision(Some(spawned.as_ref()), mob.get_entity().bounding_box.load())
        {
            continue;
        }
        if !mob.check_spawn_obstruction(world) {
            continue;
        }
        if !world.spawn_entity(spawned.clone()) {
            return None;
        }
        mob.play_ambient_sound();
        return Some(spawned);
    }

    None
}

fn move_to_possible_spawn_position(
    world: &World,
    spawn_range_y: i32,
    mut search_pos: BlockPos,
    strategy: SpawnStrategy,
) -> Option<BlockPos> {
    let mut above_state = world.get_block_state(&search_pos);

    for _ in -spawn_range_y..=spawn_range_y {
        search_pos = search_pos.down();
        let current_state = world.get_block_state(&search_pos);
        if strategy.can_spawn_on(current_state, above_state) {
            return Some(search_pos.up());
        }
        above_state = current_state;
    }

    None
}

#[cfg(test)]
mod tests {
    use puffkin_data::block_properties::{Half, WhiteWoolStairsLikeProperties};

    use super::*;

    #[test]
    fn creaking_spawn_support_uses_the_whole_top_collision_face() {
        let block = &Block::OAK_STAIRS;
        let mut props = WhiteWoolStairsLikeProperties::from_state_id(block.default_state.id);
        let strategy = SpawnStrategy::OnTopOfColliderNoLeaves;
        let air = Block::AIR.default_state;
        assert!(SpawnStrategy::OnTopOfCollider.can_spawn_on(Block::OAK_LEAVES.default_state, air));
        assert!(!strategy.can_spawn_on(Block::OAK_LEAVES.default_state, air));
        props.half = Half::Bottom;
        assert!(!strategy.can_spawn_on(props.to_state_id(block).to_state(), air));
        props.half = Half::Top;
        assert!(strategy.can_spawn_on(props.to_state_id(block).to_state(), air));
    }
}
