use puffkin_core::block::common::powder_snow;
use puffkin_data::particle::Particle;
use puffkin_data::{Block, BlockState};
use puffkin_macros::puffkin_block;
use puffkin_protocol::codec::var_int::VarInt;
use puffkin_protocol::java::client::play::{CParticle, ParticleRandomization};
use puffkin_util::math::boundingbox::BoundingBox;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_world::world::BlockFlags;

use puffkin_core::block::{
    BlockBehaviour, GetInsideCollisionShapeArgs, OnEntityCollisionArgs, OnLandedUponArgs,
    PathComputationType,
};
use puffkin_core::entity::block_effects::InsideBlockEffectType;
use puffkin_core::world::World;

#[puffkin_block("minecraft:powder_snow")]
pub struct PowderSnowBlock;

const STUCK_SPEED: Vector3<f64> = Vector3::new(0.9f32 as f64, 1.5, 0.9f32 as f64);

fn spawn_snowflake(world: &World, entity_pos: Vector3<f64>, position: &BlockPos) {
    let random = world.random();
    let speed = || random.next_inbetween_f32(-1.0, 1.0) * 0.083_333_336;
    let position = Vector3::new(entity_pos.x, f64::from(position.0.y + 1), entity_pos.z);
    let mut packet = CParticle::new(
        false,
        false,
        position,
        Vector3::default(),
        0.0,
        1,
        VarInt(i32::from(Particle::Snowflake.to_id())),
        &[],
    );
    packet.max_speed = Vector3::new(speed(), 0.05, speed());
    packet.randomization = ParticleRandomization::Alternative;
    world.broadcast_particle_in_range(&packet);
}

impl BlockBehaviour for PowderSnowBlock {
    fn on_landed_upon(&self, args: OnLandedUponArgs<'_>) {
        if args.entity.get_living_entity().is_some() && args.fall_distance >= 4.0 {
            let (small, big) = args.entity.get_fall_sounds();
            let sound = if args.fall_distance < 7.0 { small } else { big };
            args.entity.play_entity_sound(sound, 1.0, 1.0);
        }
    }

    fn get_inside_collision_shape(&self, args: GetInsideCollisionShapeArgs<'_>) -> BoundingBox {
        powder_snow::collision_shape_for_entity(args.entity, args.position)
            .unwrap_or_else(BoundingBox::full_block)
    }

    fn on_entity_collision(&self, args: OnEntityCollisionArgs<'_>) {
        let entity = args.entity.get_entity();
        if args.entity.get_living_entity().is_none()
            || args
                .world
                .get_block(&entity.block_pos.load())
                .works_like(&Block::POWDER_SNOW)
        {
            entity.slow_movement(args.state, STUCK_SPEED);
            let movement = args.entity.known_movement();
            if (movement.x != 0.0 || movement.z != 0.0) && args.world.random().next_bool() {
                spawn_snowflake(args.world, entity.pos.load(), args.position);
            }
        }

        let (world, position) = (args.world.clone(), *args.position);
        let effects = args.effects;
        effects.run_before(InsideBlockEffectType::Extinguish, move |entity| {
            let can_destroy =
                entity.get_player().is_some() || world.level_info.load().game_rules.mob_griefing;
            if entity.is_on_fire() && can_destroy {
                world.break_block(
                    &position,
                    None,
                    BlockFlags::NOTIFY_ALL | BlockFlags::SKIP_DROPS,
                );
            }
        });
        effects.apply(InsideBlockEffectType::Freeze);
        effects.apply(InsideBlockEffectType::Extinguish);
    }

    fn is_pathfindable(&self, _state: &BlockState, _computation_type: PathComputationType) -> bool {
        true
    }
}
