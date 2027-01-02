use std::sync::Arc;

use puffkin_data::{
    Block, BlockDirection, BlockStateId,
    block_properties::ChorusFlowerLikeProperties,
    tag::{self, Taggable},
    world::WorldEvent,
};
use puffkin_macros::puffkin_block;
use puffkin_util::math::{position::BlockPos, vector3::Vector3};
use puffkin_world::{
    tick::TickPriority,
    world::{BlockAccessor, BlockFlags},
};

use super::{chorus_plant, growth::may_grow};
use puffkin_core::entity::projectile::{may_break, may_interact};
use puffkin_core::{
    block::{
        BlockBehaviour, CanPlaceAtArgs, GetStateForNeighborUpdateArgs, OnProjectileHitArgs,
        OnScheduledTickArgs, RandomTickArgs,
    },
    world::World,
};

pub const DEAD_AGE: u8 = 5;

/// Vanilla `Direction.Plane.HORIZONTAL`.
const HORIZONTAL_DIRECTIONS: [BlockDirection; 4] = [
    BlockDirection::North,
    BlockDirection::East,
    BlockDirection::South,
    BlockDirection::West,
];

#[puffkin_block("minecraft:chorus_flower")]
pub struct ChorusFlowerBlock;

impl BlockBehaviour for ChorusFlowerBlock {
    fn can_place_at(&self, args: CanPlaceAtArgs<'_>) -> bool {
        can_survive(args.block_accessor, args.position)
    }

    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        if args.direction != BlockDirection::Up && !can_survive(args.level, args.position) {
            args.level
                .schedule_block_tick(args.block, *args.position, 1, TickPriority::Normal);
        }
        args.state_id
    }

    fn on_scheduled_tick(&self, args: OnScheduledTickArgs<'_>) {
        if !can_survive(args.world.as_ref(), args.position) {
            args.world
                .break_block(args.position, None, BlockFlags::NOTIFY_ALL);
        }
    }

    fn on_projectile_hit(&self, args: OnProjectileHitArgs<'_>) {
        if may_interact(args.projectile, args.world, args.position)
            && may_break(args.projectile, args.world)
        {
            args.world
                .break_block(args.position, None, BlockFlags::NOTIFY_ALL);
        }
    }

    fn random_tick(&self, args: RandomTickArgs<'_>) {
        let above = args.position.up();
        let max_y = args.world.dimension.min_y + args.world.dimension.height - 1;
        if args.world.get_block(&above).default_state.is_air() && above.0.y <= max_y {
            let state_id = args.world.get_block_state_id(args.position);
            let state_props = ChorusFlowerLikeProperties::from_state_id(state_id);
            let current_age = state_props.age;
            if current_age < DEAD_AGE {
                let mut grow_upwards = false;
                let mut pillar_on_support_block = false;
                let below_pos = args.position.down();
                let (below_block, _) = args.world.get_block_and_state(&below_pos);

                if below_block.has_tag(&tag::Block::MINECRAFT_SUPPORTS_CHORUS_FLOWER) {
                    grow_upwards = true;
                } else if below_block.works_like(&Block::CHORUS_PLANT) {
                    let mut height = 1;
                    for _ in 0..4 {
                        let test_pos = args.position.offset(Vector3::new(0, -(height + 1), 0));
                        let (test_block, _) = args.world.get_block_and_state(&test_pos);
                        if !test_block.works_like(&Block::CHORUS_PLANT) {
                            if test_block.has_tag(&tag::Block::MINECRAFT_SUPPORTS_CHORUS_FLOWER) {
                                pillar_on_support_block = true;
                            }
                            break;
                        }
                        height += 1;
                    }

                    let max_chance = if pillar_on_support_block { 5 } else { 4 };
                    if height < 2 || height <= args.world.random().next_bounded_i32(max_chance) {
                        grow_upwards = true;
                    }
                } else if below_block.default_state.is_air() {
                    grow_upwards = true;
                }

                let above_2 = args.position.offset(Vector3::new(0, 2, 0));
                if grow_upwards
                    && all_neighbors_empty(args.world.as_ref(), &above, None)
                    && args.world.get_block(&above_2).default_state.is_air()
                {
                    let flower = flower_with_age(current_age);
                    let Some(flower) = may_grow(args.world, args.position, &above, flower) else {
                        return;
                    };
                    put_plant(args.world, args.position);
                    place_grown_flower(args.world, &above, flower);
                } else if current_age < 4 {
                    let mut num_branch_attempts = args.world.random().next_bounded_i32(4);
                    if pillar_on_support_block {
                        num_branch_attempts += 1;
                    }

                    let mut created_branch = false;
                    let mut held_back = false;

                    for _ in 0..num_branch_attempts {
                        let direction = HORIZONTAL_DIRECTIONS
                            [args.world.random().next_index(HORIZONTAL_DIRECTIONS.len())];
                        let target = args.position.offset(direction.to_offset());
                        let target_below = target.down();

                        if args.world.get_block(&target).default_state.is_air()
                            && args.world.get_block(&target_below).default_state.is_air()
                            && all_neighbors_empty(
                                args.world.as_ref(),
                                &target,
                                Some(direction.opposite()),
                            )
                        {
                            let flower = flower_with_age(current_age + 1);
                            match may_grow(args.world, args.position, &target, flower) {
                                Some(flower) => {
                                    place_grown_flower(args.world, &target, flower);
                                    created_branch = true;
                                }
                                None => held_back = true,
                            }
                        }
                    }

                    if created_branch {
                        put_plant(args.world, args.position);
                    } else if !held_back {
                        die(args.world, args.position);
                    }
                } else {
                    die(args.world, args.position);
                }
            }
        }
    }
}

fn flower_with_age(age: u8) -> BlockStateId {
    ChorusFlowerLikeProperties { age }.to_state_id(&Block::CHORUS_FLOWER)
}

pub fn place_grown_flower(world: &Arc<World>, pos: &BlockPos, flower: BlockStateId) {
    world.set_block_state(pos, flower, BlockFlags::NOTIFY_ALL);
    world.sync_world_event(WorldEvent::SoundChorusGrow, *pos, 0);
}

fn put_plant(world: &Arc<World>, pos: &BlockPos) {
    let state_id =
        chorus_plant::get_state_with_connections(world.as_ref(), &Block::CHORUS_PLANT, pos);
    world.set_block_state(pos, state_id, BlockFlags::NOTIFY_ALL);
}

/// Gets as old as it can, unless a plugin is against it.
fn die(world: &Arc<World>, pos: &BlockPos) {
    if let Some(flower) = may_grow(world, pos, pos, flower_with_age(DEAD_AGE)) {
        place_dead_flower(world, pos, flower);
    }
}

pub fn place_dead_flower(world: &Arc<World>, pos: &BlockPos, flower: BlockStateId) {
    world.set_block_state(pos, flower, BlockFlags::NOTIFY_ALL);
    world.sync_world_event(WorldEvent::SoundChorusDeath, *pos, 0);
}

#[must_use]
pub fn all_neighbors_empty(
    world: &dyn BlockAccessor,
    pos: &BlockPos,
    ignore: Option<BlockDirection>,
) -> bool {
    for direction in HORIZONTAL_DIRECTIONS {
        if Some(direction) != ignore {
            let neighbor_pos = pos.offset(direction.to_offset());
            if !world.get_block(&neighbor_pos).default_state.is_air() {
                return false;
            }
        }
    }
    true
}

#[must_use]
pub fn can_survive(block_accessor: &dyn BlockAccessor, pos: &BlockPos) -> bool {
    let (block_below, _) = block_accessor.get_block_and_state(&pos.down());

    if block_below.works_like(&Block::CHORUS_PLANT)
        || block_below.has_tag(&tag::Block::MINECRAFT_SUPPORTS_CHORUS_FLOWER)
    {
        return true;
    }

    if !block_below.default_state.is_air() {
        return false;
    }

    // Below is air: the flower is the tip of a horizontal branch.
    // Exactly one horizontal neighbor must be a chorus plant stem, and other horizontal neighbors must be air.
    let mut plant_count = 0u32;
    for dir in HORIZONTAL_DIRECTIONS {
        let neighbor = block_accessor.get_block(&pos.offset(dir.to_offset()));
        if neighbor.works_like(&Block::CHORUS_PLANT) {
            plant_count += 1;
            if plant_count > 1 {
                return false;
            }
        } else if !neighbor.default_state.is_air() {
            return false;
        }
    }

    plant_count == 1
}
