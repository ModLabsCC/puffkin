use puffkin_data::{
    Block, BlockStateId,
    entity::EntityType,
    fluid::Fluid,
    sound::{Sound, SoundCategory},
    tag::{self, Taggable},
};
use puffkin_macros::puffkin_block;
use puffkin_util::math::{position::BlockPos, vector3::Vector3};
use puffkin_world::{
    tick::TickPriority,
    world::{BlockAccessor, BlockFlags},
};
use uuid::Uuid;

use puffkin_core::{
    block::{
        BlockBehaviour, CanPlaceAtArgs, GetStateForNeighborUpdateArgs, OnEntityCollisionArgs,
        OnScheduledTickArgs, PlacedArgs,
    },
    entity::r#type::from_type,
};

const MIN_TADPOLES_SPAWN: i32 = 2;
const MAX_TADPOLES_SPAWN: i32 = 5;
const TADPOLE_HITBOX_CENTER: f64 = 0.2f32 as f64;
const DEFAULT_MIN_HATCH_TICK_DELAY: i32 = 3600;
const DEFAULT_MAX_HATCH_TICK_DELAY: i32 = 12000;

#[puffkin_block("minecraft:frogspawn")]
pub struct FrogspawnBlock;

impl FrogspawnBlock {
    #[must_use]
    pub fn may_place_on(world: &dyn BlockAccessor, pos: &BlockPos) -> bool {
        let below = world.get_block_state_id(&pos.down());
        let (below_fluid, below_fluid_state) = Fluid::fluid_state_of(below);
        ((below_fluid.has_tag(&tag::Fluid::MINECRAFT_SUPPORTS_FROGSPAWN)
            && below_fluid_state.is_source)
            || below
                .to_block()
                .has_tag(&tag::Block::MINECRAFT_SUPPORTS_FROGSPAWN))
            && *Fluid::of_block_state(world.get_block_state_id(pos)) == Fluid::EMPTY
    }
}

impl BlockBehaviour for FrogspawnBlock {
    fn can_place_at(&self, args: CanPlaceAtArgs<'_>) -> bool {
        Self::may_place_on(args.block_accessor, args.position)
    }

    fn placed(&self, args: PlacedArgs<'_>) {
        args.world.schedule_block_tick(
            args.block,
            *args.position,
            args.world.random().next_inbetween_i32_exclusive(
                DEFAULT_MIN_HATCH_TICK_DELAY,
                DEFAULT_MAX_HATCH_TICK_DELAY,
            ),
            TickPriority::Normal,
        );
    }

    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        if !Self::may_place_on(args.level, args.position) {
            return Block::AIR.default_state.id;
        }
        args.state_id
    }

    fn on_scheduled_tick(&self, args: OnScheduledTickArgs<'_>) {
        if !Self::may_place_on(args.world.as_ref(), args.position) {
            args.world
                .break_block(args.position, None, BlockFlags::SKIP_DROPS);
            return;
        }
        args.world
            .break_block(args.position, None, BlockFlags::SKIP_DROPS);
        args.world.play_sound(
            Sound::BlockFrogspawnHatch,
            SoundCategory::Blocks,
            &args.position.to_f64(),
        );
        let random = args.world.random();
        let position_offset = || {
            random
                .next_f64()
                .clamp(TADPOLE_HITBOX_CENTER, 1.0 - TADPOLE_HITBOX_CENTER)
        };
        let count = random.next_inbetween_i32(MIN_TADPOLES_SPAWN, MAX_TADPOLES_SPAWN);
        for _ in 0..count {
            let x_offset = position_offset();
            let z_offset = position_offset();
            let spawn_pos = Vector3::new(
                f64::from(args.position.0.x) + x_offset,
                f64::from(args.position.0.y) - 0.5,
                f64::from(args.position.0.z) + z_offset,
            );
            let tadpole = from_type(&EntityType::TADPOLE, spawn_pos, args.world, Uuid::new_v4());
            let yaw = random.next_inbetween_i32_exclusive(1, 361) as f32;
            tadpole.get_entity().set_rotation(yaw, 0.0);
            if let Some(mob) = tadpole.get_mob() {
                mob.get_mob_entity()
                    .persistence_required
                    .store(true, std::sync::atomic::Ordering::Relaxed);
            }
            args.world.spawn_entity(tadpole);
        }
    }

    fn on_entity_collision(&self, args: OnEntityCollisionArgs<'_>) {
        if args.entity.get_entity().entity_type == &EntityType::FALLING_BLOCK {
            args.world
                .break_block(args.position, None, BlockFlags::SKIP_DROPS);
        }
    }
}
