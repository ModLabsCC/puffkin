use std::sync::Arc;

use puffkin_data::{
    Block, BlockState, BlockStateId, Rotation,
    block_properties::{Axis, HorizontalAxis, NetherPortalLikeProperties},
    dimension::Dimension,
    entity::EntityType,
    environment_attribute::EnvironmentAttribute,
};
use puffkin_macros::puffkin_block;
use puffkin_util::{
    GameMode,
    math::{position::BlockPos, wrap_degrees},
};
use uuid::Uuid;

use puffkin_core::{
    block::{
        BlockBehaviour, GetStateForNeighborUpdateArgs, OnEntityCollisionArgs, OnStateReplacedArgs,
        RandomTickArgs,
    },
    entity::{
        EntityBase,
        mob::spawn::{EntitySpawnReason, finalize_spawn},
        r#type::from_type,
    },
    world::{
        World,
        natural_spawner::{any_player_close_enough_for_spawning, is_valid_spawn_floor},
        portal::nether::NetherPortal,
    },
};

#[puffkin_block("minecraft:nether_portal")]
pub struct NetherPortalBlock;

impl NetherPortalBlock {
    /// Gets the portal delay time based on entity type and gamemode
    #[must_use]
    pub fn get_portal_time(world: &Arc<World>, entity: &dyn EntityBase) -> u32 {
        let entity_type = entity.get_entity().entity_type;
        let level_info = world.level_info.load();
        match entity_type.id {
            id if id == EntityType::PLAYER.id => (world
                .get_player_by_id(entity.get_entity().entity_id))
            .map_or(80, |player| match player.gamemode.load() {
                GameMode::Creative => {
                    level_info.game_rules.players_nether_portal_creative_delay as u32
                }
                _ => level_info.game_rules.players_nether_portal_default_delay as u32,
            }),
            _ => 0,
        }
    }

    /// The spawn part of vanilla `NetherPortalBlock.randomTick`.
    fn spawn_zombified_piglin(world: &Arc<World>, mut pos: BlockPos) {
        while world.get_block(&pos) == &Block::NETHER_PORTAL {
            pos = pos.down();
        }
        if !is_valid_spawn_floor(world.get_block_state(&pos), &EntityType::ZOMBIFIED_PIGLIN) {
            return;
        }

        let mob = from_type(
            &EntityType::ZOMBIFIED_PIGLIN,
            pos.up().to_f64(),
            world,
            Uuid::new_v4(),
        );
        let entity = mob.get_entity();
        let yaw = wrap_degrees(world.random().next_f32() * 360.0);
        entity.set_rotation(yaw, 0.0);
        entity.body_yaw.store(yaw);
        finalize_spawn(&mob, world, EntitySpawnReason::Structure, None);
        if !world.spawn_entity(mob.clone()) {
            return;
        }
        if let Some(mob) = mob.get_mob() {
            mob.play_ambient_sound();
        }
        entity.set_portal_cooldown();
        if let Some(vehicle) = entity.get_vehicle() {
            vehicle.get_entity().set_portal_cooldown();
        }
    }
}

impl BlockBehaviour for NetherPortalBlock {
    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        let direction_axis = args.direction.to_axis();
        let state_axis = NetherPortalLikeProperties::from_state_id(args.state_id).axis;
        // Convert HorizontalAxis to Axis for comparison
        let state_axis_full: Axis = match state_axis {
            HorizontalAxis::X => Axis::X,
            HorizontalAxis::Z => Axis::Z,
        };
        // Vanilla logic: keep portal if direction is horizontal AND different from portal axis
        let is_horizontal_and_different =
            args.direction.is_horizontal() && direction_axis != state_axis_full;
        if is_horizontal_and_different
            || args.neighbor_state_id == args.state_id
            // Generated chunks have no portals.
            || args.world.is_none_or(|world| {
                NetherPortal::get_on_axis(world, args.position, state_axis)
                    .is_some_and(|e| e.was_already_valid())
            })
        {
            return args.state_id;
        }
        Block::AIR.default_state.id
    }

    fn random_tick(&self, args: RandomTickArgs<'_>) {
        if !args.world.should_spawn_monsters()
            || !args.world.environment_attributes().get_value_bool(
                EnvironmentAttribute::GameplayNetherPortalSpawnsPiglin,
                args.position,
            )
        {
            return;
        }

        let difficulty_id = args.world.level_info.load().difficulty as i32;
        if args.world.random().next_bounded_i32(2000) >= difficulty_id
            || !any_player_close_enough_for_spawning(args.world, args.position)
        {
            return;
        }

        Self::spawn_zombified_piglin(args.world, *args.position);
    }

    fn on_entity_collision(&self, args: OnEntityCollisionArgs<'_>) {
        let target_world =
            if args.world.dimension.minecraft_name == Dimension::THE_NETHER.minecraft_name {
                args.server.get_world_from_dimension(&Dimension::OVERWORLD)
            } else if let Some(nether) = args.server.get_loaded_world(&Dimension::THE_NETHER) {
                nether
            } else {
                return;
            };

        if Arc::ptr_eq(&target_world, args.world) {
            return;
        }

        tracing::debug!(
            "Nether portal collision at {:?}, targeting world {:?}",
            args.position,
            target_world.dimension.minecraft_name
        );
        args.entity.get_entity().try_use_portal(
            args.entity,
            target_world,
            *args.position,
            puffkin_core::world::portal::PortalType::Nether,
        );
    }

    fn on_state_replaced(&self, args: OnStateReplacedArgs<'_>) {
        // Remove from POI storage when portal block is replaced
        let mut poi_storage = args
            .world
            .portal_poi
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        poi_storage.remove(args.position);
    }

    fn rotate(
        &self,
        block: &Block,
        state_id: BlockStateId,
        rotation: Rotation,
    ) -> &'static BlockState {
        match rotation {
            Rotation::Clockwise90 | Rotation::CounterClockwise90 => {
                let mut props = NetherPortalLikeProperties::from_state_id(state_id);
                props.axis = match props.axis {
                    HorizontalAxis::X => HorizontalAxis::Z,
                    HorizontalAxis::Z => HorizontalAxis::X,
                };
                let new_state_id = props.to_state_id(block);
                BlockState::from_id(new_state_id)
            }
            _ => BlockState::from_id(state_id),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::world;
    use puffkin_data::attributes::Attributes;
    use puffkin_world::chunk::ChunkData;
    use puffkin_world::world::BlockFlags;
    use std::sync::atomic::Ordering;

    #[tokio::test]
    async fn portal_piglins_are_armed_and_need_a_spawnable_floor()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let world = world(&folder);
        let floor = BlockPos::new(0, 63, 0);
        world
            .level
            .loaded_chunks
            .insert(floor.chunk_position(), ChunkData::empty_sync(0, 0));
        for (pos, block) in [
            (floor, &Block::BEDROCK),
            (floor.up(), &Block::NETHER_PORTAL),
        ] {
            world.set_block_state(&pos, block.default_state.id, BlockFlags::empty());
        }

        NetherPortalBlock::spawn_zombified_piglin(&world, floor.up());
        assert!(world.entities.load().is_empty());

        world.set_block_state(
            &floor,
            Block::OBSIDIAN.default_state.id,
            BlockFlags::UPDATE_KNOWN_SHAPE,
        );
        NetherPortalBlock::spawn_zombified_piglin(&world, floor.up());
        let entities = world.entities.load_full();
        world.level.shutdown().await;

        let piglin = entities
            .iter()
            .find(|entity| entity.get_entity().entity_type == &EntityType::ZOMBIFIED_PIGLIN)
            .ok_or("expected a zombified piglin")?;
        assert_eq!(
            piglin.get_entity().portal_cooldown.load(Ordering::Relaxed),
            300
        );
        let living = piglin.get_living_entity().ok_or("expected a mob")?;
        let armed = living
            .attributes
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&Attributes::ATTACK_DAMAGE.id)
            .is_some_and(|damage| {
                damage
                    .modifiers
                    .iter()
                    .any(|modifier| modifier.id == "minecraft:base_attack_damage")
            });
        assert!(armed);
        Ok(())
    }
}
