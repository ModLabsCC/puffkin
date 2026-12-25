use std::sync::Arc;

use puffkin_data::block_properties::TurtleEggLikeProperties;
use puffkin_data::entity::EntityType;
use puffkin_data::environment_attribute::DayTimeline;
use puffkin_data::sound::{Sound, SoundCategory};
use puffkin_data::tag::Taggable;
use puffkin_data::{Block, BlockStateId, tag};
use puffkin_macros::puffkin_block;
use puffkin_util::GameMode;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_world::world::{BlockAccessor, BlockFlags};
use uuid::Uuid;

use crate::block::{
    BlockBehaviour, BlockIsReplacing, BrokenArgs, CanUpdateAtArgs, OnEntityStepArgs,
    OnLandedUponArgs, OnPlaceArgs, RandomTickArgs,
};
use crate::entity::EntityBase;
use crate::entity::passive::turtle::TurtleEntity;
use crate::entity::r#type::from_type;
use crate::world::World;

type TurtleEggProperties = TurtleEggLikeProperties;

/// Default of vanilla's `EnvironmentAttributes.TURTLE_EGG_HATCH_CHANCE`.
const HATCH_CHANCE: f32 = 0.002;
/// Time of day in which the day timeline raises the hatch chance to 1.
const CERTAIN_HATCH_TIME: std::ops::Range<i64> = 21062..21905;

#[puffkin_block("minecraft:turtle_egg")]
pub struct TurtleEggBlock;

impl TurtleEggBlock {
    pub const MIN_EGGS: u8 = 1;
    pub const MAX_EGGS: u8 = 4;

    #[must_use]
    pub fn is_sand(world: &dyn BlockAccessor, pos: &BlockPos) -> bool {
        world.get_block(pos).has_tag(&tag::Block::MINECRAFT_SAND)
    }

    #[must_use]
    pub fn on_sand(world: &dyn BlockAccessor, pos: &BlockPos) -> bool {
        Self::is_sand(world, &pos.down())
    }

    #[must_use]
    pub fn can_destroy_egg(world: &World, pos: &BlockPos, entity: &dyn EntityBase) -> bool {
        let entity_type = entity.get_entity().entity_type;
        if entity_type.id == EntityType::TURTLE.id || entity_type.id == EntityType::BAT.id {
            return false;
        }
        if entity.get_living_entity().is_none() {
            return false;
        }
        if let Some(player) = entity.get_player() {
            return !world.is_in_spawn_protection(player, pos);
        }
        world.level_info.load().game_rules.mob_griefing
    }

    fn hatch_chance(world: &World) -> f32 {
        let follows_day_timeline = world.dimension.has_skylight && !world.dimension.has_fixed_time;
        let time = world
            .get_time_of_day()
            .rem_euclid(i64::from(DayTimeline::PERIOD_TICKS));
        if follows_day_timeline && CERTAIN_HATCH_TIME.contains(&time) {
            1.0
        } else {
            HATCH_CHANCE
        }
    }

    fn play_egg_sound(world: &World, sound: Sound, pos: &BlockPos) {
        let pitch = 0.9 + world.random().next_f32() * 0.2;
        world.play_sound_fine(
            sound,
            SoundCategory::Blocks,
            &pos.to_centered_f64(),
            0.7,
            pitch,
        );
    }

    pub fn decrease_eggs(
        world: &Arc<World>,
        pos: &BlockPos,
        state_id: BlockStateId,
        block: &Block,
    ) {
        Self::play_egg_sound(world, Sound::EntityTurtleEggBreak, pos);

        let props = TurtleEggProperties::from_state_id(state_id);
        if props.eggs <= 1 {
            // Vanilla destroys the last egg without drops.
            world.break_block(pos, None, BlockFlags::NOTIFY_ALL | BlockFlags::SKIP_DROPS);
        } else {
            let mut new_props = props;
            new_props.eggs -= 1;
            world.set_block_state(pos, new_props.to_state_id(block), BlockFlags::NOTIFY_ALL);
        }
    }

    pub fn destroy_egg(
        world: &Arc<World>,
        pos: &BlockPos,
        state_id: BlockStateId,
        block: &Block,
        entity: &dyn EntityBase,
        randomness: i32,
    ) {
        if Self::can_destroy_egg(world, pos, entity)
            && world.random().next_bounded_i32(randomness) == 0
        {
            Self::decrease_eggs(world, pos, state_id, block);
        }
    }
}

impl BlockBehaviour for TurtleEggBlock {
    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        if !args.player.get_entity().is_sneaking()
            && let BlockIsReplacing::Itself(state_id) = args.replacing
        {
            let mut properties = TurtleEggProperties::from_state_id(state_id);
            if properties.eggs < Self::MAX_EGGS {
                properties.eggs += 1;
            }
            return properties.to_state_id(args.block);
        }

        let properties = TurtleEggProperties::default(args.block);
        properties.to_state_id(args.block)
    }

    fn can_update_at(&self, args: CanUpdateAtArgs<'_>) -> bool {
        let b = BlockAccessor::get_block(args.world, args.position);
        !args.player.get_entity().is_sneaking()
            && TurtleEggProperties::from_state_id(args.state_id).eggs < Self::MAX_EGGS
            && args.block.id == b.id
    }

    fn on_entity_step(&self, args: OnEntityStepArgs<'_>) {
        if !args.entity.is_stepping_carefully() {
            Self::destroy_egg(
                args.world,
                args.position,
                args.state.id,
                args.block,
                args.entity,
                100,
            );
        }
    }

    fn on_landed_upon(&self, args: OnLandedUponArgs<'_>) {
        if !is_zombie(args.entity.get_entity().entity_type) {
            let entity_pos = args.entity.get_entity().pos.load();
            let pos = BlockPos(Vector3::new(
                entity_pos.x.floor() as i32,
                entity_pos.y.floor() as i32,
                entity_pos.z.floor() as i32,
            ));
            let (block, state) = args.world.get_block_and_state(&pos);
            if block == &Block::TURTLE_EGG {
                Self::destroy_egg(args.world, &pos, state.id, block, args.entity, 3);
            }
        }

        args.entity
            .cause_fall_damage(args.entity, args.fall_distance, 1.0);
    }

    fn random_tick(&self, args: RandomTickArgs<'_>) {
        if args.world.random().next_f32() >= Self::hatch_chance(args.world)
            || !Self::on_sand(args.world.as_ref(), args.position)
        {
            return;
        }

        let state_id = args.world.get_block_state_id(args.position);
        let mut props = TurtleEggProperties::from_state_id(state_id);

        if props.hatch < 2 {
            Self::play_egg_sound(args.world, Sound::EntityTurtleEggCrack, args.position);
            props.hatch += 1;
            args.world.set_block_state(
                args.position,
                props.to_state_id(args.block),
                BlockFlags::NOTIFY_LISTENERS,
            );
        } else {
            Self::play_egg_sound(args.world, Sound::EntityTurtleEggHatch, args.position);
            args.world
                .break_block(args.position, None, BlockFlags::SKIP_DROPS);

            if args.world.level_info.load().game_rules.spawn_mobs {
                for i in 0..props.eggs {
                    let spawn_pos = Vector3::new(
                        args.position.0.x as f64 + 0.3 + f64::from(i) * 0.2,
                        args.position.0.y as f64,
                        args.position.0.z as f64 + 0.3,
                    );
                    let turtle =
                        from_type(&EntityType::TURTLE, spawn_pos, args.world, Uuid::new_v4());
                    if let Some(mob) = turtle.get_mob() {
                        mob.spawn_as_baby();
                    }
                    if let Some(turtle) = turtle.cast_any().downcast_ref::<TurtleEntity>() {
                        turtle.set_home_pos(*args.position);
                    }
                    args.world.spawn_entity(turtle);
                }
            }
        }
    }

    fn broken(&self, args: BrokenArgs<'_>) {
        // Vanilla `playerDestroy`, which creative players skip.
        if args.player.gamemode.load() != GameMode::Creative {
            Self::play_egg_sound(args.world, Sound::EntityTurtleEggBreak, args.position);
        }
    }
}

/// Entities that are a `Zombie` in vanilla.
fn is_zombie(entity_type: &EntityType) -> bool {
    [
        EntityType::ZOMBIE.id,
        EntityType::HUSK.id,
        EntityType::DROWNED.id,
        EntityType::ZOMBIE_VILLAGER.id,
        EntityType::ZOMBIFIED_PIGLIN.id,
        EntityType::FROSTBITE.id,
    ]
    .contains(&entity_type.id)
}
