use puffkin_data::data_component_impl::EquipmentSlot;
use puffkin_data::entity::EntityType;
use puffkin_data::item::Item;
use puffkin_data::particle::Particle;
use puffkin_data::tag::{self, Taggable};
use puffkin_data::{Block, BlockState};
use puffkin_macros::puffkin_block;
use puffkin_protocol::codec::var_int::VarInt;
use puffkin_protocol::java::client::play::{CParticle, ParticleRandomization};
use puffkin_util::math::boundingbox::BoundingBox;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_world::world::BlockFlags;

use crate::block::{
    BlockBehaviour, GetInsideCollisionShapeArgs, OnEntityCollisionArgs, OnLandedUponArgs,
    PathComputationType,
};
use crate::entity::EntityBase;
use crate::entity::block_effects::InsideBlockEffectType;
use crate::world::World;

#[puffkin_block("minecraft:powder_snow")]
pub struct PowderSnowBlock;

const FALLING_COLLISION_SHAPE: BoundingBox =
    BoundingBox::new_array([0.0, 0.0, 0.0], [1.0, 0.9, 1.0]);
const WALK_ON_EPSILON: f64 = 1.0e-7;
const STUCK_SPEED: Vector3<f64> = Vector3::new(0.9f32 as f64, 1.5, 0.9f32 as f64);

pub(crate) fn can_entity_walk_on_powder_snow(entity: &dyn EntityBase) -> bool {
    let base = entity.get_entity();
    if base
        .entity_type
        .has_tag(&tag::EntityType::MINECRAFT_POWDER_SNOW_WALKABLE_MOBS)
    {
        return true;
    }

    let Some(living) = entity.get_living_entity() else {
        return false;
    };

    living.entity_equipment.try_lock().is_ok_and(|equipment| {
        equipment
            .equipment
            .get(&EquipmentSlot::FEET)
            .is_some_and(|boots| boots.item == &Item::LEATHER_BOOTS)
    })
}

fn is_entity_above_block(entity: &crate::entity::Entity, position: &BlockPos) -> bool {
    let bb = entity.bounding_box.load();
    let block_top = f64::from(position.0.y) + 1.0;
    bb.min.y >= block_top - WALK_ON_EPSILON
}

pub(crate) fn collision_shape_for_entity(
    entity: &dyn EntityBase,
    position: &BlockPos,
) -> Option<BoundingBox> {
    let fall_distance = entity.get_entity().fall_distance.load();

    if fall_distance > 2.5 {
        return Some(FALLING_COLLISION_SHAPE);
    }

    let base = entity.get_entity();
    if base.entity_type == &EntityType::FALLING_BLOCK {
        return Some(BoundingBox::full_block());
    }

    if can_entity_walk_on_powder_snow(entity)
        && is_entity_above_block(base, position)
        && !base.is_sneaking()
    {
        return Some(BoundingBox::full_block());
    }

    None
}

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
        collision_shape_for_entity(args.entity, args.position)
            .unwrap_or_else(BoundingBox::full_block)
    }

    fn on_entity_collision(&self, args: OnEntityCollisionArgs<'_>) {
        let entity = args.entity.get_entity();
        if args.entity.get_living_entity().is_none()
            || args.world.get_block(&entity.block_pos.load()) == &Block::POWDER_SNOW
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
