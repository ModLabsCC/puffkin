//! Where slimes, striders and bats spawn.

use crate::entity::mob::{
    MobEntity,
    spawn::{EntitySpawnReason, SpawnRuleLevel},
};
use puffkin_data::entity::EntityType;
use puffkin_data::tag::{self, Taggable, WorldgenBiome};
use puffkin_util::Difficulty;
use puffkin_util::math::position::BlockPos;
use puffkin_util::random::RandomImpl;
use puffkin_world::chunk::ChunkHeightmapType;

pub fn check_slime_spawn_rules(
    entity_type: &'static EntityType,
    world: &dyn SpawnRuleLevel,
    pos: &BlockPos,
    reason: EntitySpawnReason,
) -> bool {
    if world.world().level_info.load().difficulty == Difficulty::Peaceful {
        return false;
    }
    if reason.is_spawner() {
        return MobEntity::check_mob_spawn_rules(entity_type, world, pos, reason);
    }

    let random = world.random();
    if world
        .get_biome(pos)
        .has_tag(&WorldgenBiome::MINECRAFT_ALLOWS_SURFACE_SLIME_SPAWNS)
        && pos.0.y > 50
        && pos.0.y < 70
    {
        let surface_slime_spawn_chance = world.world().surface_slime_spawn_chance(pos);
        if random.next_f32() < surface_slime_spawn_chance
            && i32::from(world.get_max_local_raw_brightness(pos)) <= random.next_bounded_i32(8)
        {
            return MobEntity::check_mob_spawn_rules(entity_type, world, pos, reason);
        }
    }

    let chunk_pos = pos.chunk_position();
    let world_seed = world.world().level.seed.0;
    let slime_seed =
        puffkin_util::random::seed_slime_chunk(chunk_pos.x, chunk_pos.y, world_seed, 987_234_911);
    let mut slime_rand = puffkin_util::random::legacy_rand::LegacyRand::from_seed(slime_seed);

    if random.next_bounded_i32(10) == 0 && slime_rand.next_bounded_i32(10) == 0 && pos.0.y < 40 {
        return MobEntity::check_mob_spawn_rules(entity_type, world, pos, reason);
    }

    false
}

#[must_use]
pub fn check_strider_spawn_rules(
    _entity_type: &'static EntityType,
    world: &dyn SpawnRuleLevel,
    pos: &BlockPos,
    _reason: EntitySpawnReason,
) -> bool {
    let mut check_pos = pos.up();
    while world
        .get_fluid(&check_pos)
        .has_tag(&tag::Fluid::MINECRAFT_LAVA)
    {
        check_pos = check_pos.up();
    }
    world.get_block(&check_pos).is_air()
}

#[must_use]
pub fn check_bat_spawn_rules(
    entity_type: &'static EntityType,
    world: &dyn SpawnRuleLevel,
    pos: &BlockPos,
    reason: EntitySpawnReason,
) -> bool {
    if pos.0.y
        > world
            .world()
            .get_heightmap_height(ChunkHeightmapType::WorldSurface, pos.0.x, pos.0.z)
    {
        return false;
    }
    let random = world.random();
    if random.next_bool() {
        return false;
    }
    if i32::from(world.get_max_local_raw_brightness(pos)) > random.next_bounded_i32(4) {
        return false;
    }
    let below_pos = BlockPos::new(pos.0.x, pos.0.y - 1, pos.0.z);
    if !world
        .get_block(&below_pos)
        .has_tag(&tag::Block::MINECRAFT_BATS_SPAWNABLE_ON)
    {
        return false;
    }
    MobEntity::check_mob_spawn_rules(entity_type, world, pos, reason)
}
