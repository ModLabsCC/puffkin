use std::sync::Arc;

use puffkin_data::block_properties::{BambooLeaves, BambooLikeProperties};
use puffkin_data::fluid::Fluid;
use puffkin_data::tag::Block::MINECRAFT_SUPPORTS_BAMBOO;
use puffkin_data::tag::Taggable;
use puffkin_data::tag::{self};
use puffkin_data::{Block, BlockDirection, BlockState, BlockStateId};
use puffkin_macros::puffkin_block;
use puffkin_util::math::position::BlockPos;
use puffkin_world::tick::TickPriority;
use puffkin_world::world::{BlockAccessor, BlockFlags};

use crate::plant::{PlantBlockBase, growth::may_grow};
use puffkin_core::block::{
    BlockBehaviour, CanPlaceAtArgs, GetStateForNeighborUpdateArgs, OnPlaceArgs,
    OnScheduledTickArgs, PathComputationType, RandomTickArgs,
};
use puffkin_core::world::World;

#[puffkin_block("minecraft:bamboo")]
pub struct BambooBlock;

impl BlockBehaviour for BambooBlock {
    fn is_valid_bonemeal_target(&self, args: puffkin_core::block::BonemealArgs<'_>) -> bool {
        let above = count_bamboo_above(args.world, args.position);
        let below = count_bamboo_below(args.world, args.position);
        let top = args.position.up_height(above as i32);
        let props = BambooLikeProperties::from_state_id(args.world.get_block_state_id(&top));
        above + below + 1 < 16
            && props.stage == 0
            && args.world.is_in_height_limit(top.up().0.y)
            && args.world.is_loaded(&top.up())
            && args.world.get_block_state(&top.up()).is_air()
    }

    fn perform_bonemeal(&self, args: puffkin_core::block::BonemealArgs<'_>) {
        bone_meal(args.world, args.position);
    }

    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        if *args.world.get_fluid(args.position) != Fluid::EMPTY {
            return Block::AIR.default_state.id;
        }
        let (block_below, state_id_below) =
            args.world.get_block_and_state_id(&args.position.down());

        if block_below.has_tag(&MINECRAFT_SUPPORTS_BAMBOO) {
            let mut props = BambooLikeProperties::from_state_id(Block::BAMBOO.default_state.id);
            if block_below == &Block::BAMBOO_SAPLING {
                return Block::BAMBOO.default_state.id;
            } else if block_below.works_like(&Block::BAMBOO) {
                let props_below = BambooLikeProperties::from_state_id(state_id_below);
                if props_below.age > 0 {
                    props.age = 1;
                }
            } else {
                let (block_above, state_id_above) =
                    args.world.get_block_and_state_id(&args.position.up());
                if block_above.works_like(&Block::BAMBOO) {
                    let props_above = BambooLikeProperties::from_state_id(state_id_above);
                    props.age = props_above.age;
                } else {
                    return Block::BAMBOO_SAPLING.default_state.id;
                }
            }
            return props.to_state_id(&Block::BAMBOO);
        }
        Block::AIR.default_state.id
    }

    fn can_place_at(&self, args: CanPlaceAtArgs<'_>) -> bool {
        if args.player.is_some()
            && Fluid::of_block_state(args.block_accessor.get_block_state_id(args.position))
                != &Fluid::EMPTY
        {
            return false;
        }
        <Self as PlantBlockBase>::can_place_at(self, args.block_accessor, args.position)
    }

    fn on_scheduled_tick(&self, args: OnScheduledTickArgs<'_>) {
        if !<Self as PlantBlockBase>::can_place_at(self, args.world.as_ref(), args.position) {
            args.world
                .break_block(args.position, None, BlockFlags::NOTIFY_ALL);
        }
    }

    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        if !<Self as PlantBlockBase>::can_place_at(self, args.level, args.position) {
            args.level
                .schedule_block_tick(args.block, *args.position, 1, TickPriority::Normal);
        }
        let neighbor_block = args.level.get_block(args.neighbor_position);
        if args.direction == BlockDirection::Up && neighbor_block.works_like(&Block::BAMBOO) {
            let neighbor_props = BambooLikeProperties::from_state_id(args.neighbor_state_id);
            let mut props = BambooLikeProperties::from_state_id(args.state_id);
            if neighbor_props.age > props.age {
                props.age = match props.age {
                    0 => 1,
                    _ => 0,
                };
                return props.to_state_id(args.block);
            }
        }
        args.state_id
    }

    fn random_tick(&self, args: RandomTickArgs<'_>) {
        let props =
            BambooLikeProperties::from_state_id(args.world.get_block_state_id(args.position));
        if props.stage == 0
            && args.world.random().next_bounded_i32(3) == 0
            && args.world.get_block_state(&args.position.up()).is_air()
            && args.world.get_raw_brightness(&args.position.up(), 0) >= 9
        {
            update_leaves_and_grow(args.world, args.position, false);
        }
    }

    fn is_pathfindable(&self, _state: &BlockState, _computation_type: PathComputationType) -> bool {
        false
    }
}

fn update_leaves_and_grow(world: &Arc<World>, position: &BlockPos, bone_meal: bool) {
    let above_pos = position.up();
    let below_pos = position.down();
    let two_below_pos = position.down_height(2);

    let (block, state_id) = world.get_block_and_state_id(position);
    let state_above = world.get_block_state(&above_pos);

    if !state_above.is_air() {
        return;
    }

    let mut props = BambooLikeProperties::from_state_id(state_id);
    if props.stage != 0 {
        return;
    }

    let height = count_bamboo_below(world, position) + 1;
    if height >= 16 {
        return;
    }
    let (block_below, state_id_below) = world.get_block_and_state_id(&below_pos);
    let (block_two_below, state_id_two_below) = world.get_block_and_state_id(&two_below_pos);

    let mut props_below = BambooLikeProperties::from_state_id(state_id_below);
    let mut leaves_below = None;

    if height >= 1 {
        let below_is_bamboo = block_below.works_like(&Block::BAMBOO);
        let below_has_leaves = props_below.leaves != BambooLeaves::None;

        props.leaves = if !below_is_bamboo || !below_has_leaves {
            BambooLeaves::Small
        } else {
            BambooLeaves::Large
        };

        if props.leaves == BambooLeaves::Large && block_two_below.works_like(&Block::BAMBOO) {
            props_below.leaves = BambooLeaves::Small;

            let mut props_two_below = BambooLikeProperties::from_state_id(state_id_two_below);
            props_two_below.leaves = BambooLeaves::None;

            leaves_below = Some([
                (below_pos, props_below.to_state_id(block_below)),
                (two_below_pos, props_two_below.to_state_id(block_two_below)),
            ]);
        }
    }

    props.age = u8::from(!(props.age != 1 && block_two_below.works_like(&Block::BAMBOO)));

    props.stage = u8::from(!((height < 11 || world.random().next_f32() >= 0.25) && height != 15));

    let mut new_state_id = props.to_state_id(block);
    if !bone_meal {
        let Some(chosen) = may_grow(world, position, &above_pos, new_state_id) else {
            return;
        };
        new_state_id = chosen;
    }
    for (pos, state_id) in leaves_below.into_iter().flatten() {
        world.set_block_state(&pos, state_id, BlockFlags::NOTIFY_ALL);
    }
    world.set_block_state(&above_pos, new_state_id, BlockFlags::NOTIFY_ALL);
}

fn count_bamboo_below(world: &World, pos: &BlockPos) -> usize {
    let mut bamboo_count = 0;
    let mut found_bamboo_below = true;
    let mut current_position = pos.down();
    while found_bamboo_below && bamboo_count < 16 {
        found_bamboo_below = false;
        if world
            .get_block(&current_position)
            .works_like(&Block::BAMBOO)
        {
            current_position = current_position.down();
            bamboo_count += 1;
            found_bamboo_below = true;
        }
    }
    bamboo_count
}

fn count_bamboo_above(world: &World, pos: &BlockPos) -> usize {
    let mut bamboo_count = 0;
    let mut found_bamboo_below = true;
    let mut current_position = pos.up();
    while found_bamboo_below && bamboo_count < 16 {
        found_bamboo_below = false;
        if world
            .get_block(&current_position)
            .works_like(&Block::BAMBOO)
        {
            current_position = current_position.up();
            bamboo_count += 1;
            found_bamboo_below = true;
        }
    }
    bamboo_count
}

fn bone_meal(world: &Arc<World>, position: &BlockPos) {
    let bamboo_below = count_bamboo_below(world, position);

    let growth_amount = 1 + world.random().next_bounded_i32(2);

    for (bamboo_above, _) in (count_bamboo_above(world, position)..).zip(0..growth_amount) {
        let current_total_height = bamboo_above + bamboo_below + 1;

        // `next_pos` is the topmost bamboo of the stalk, so the free space we grow into is the
        // block above it. Vanilla reads `STAGE` from the top stalk and grows from there too.
        let next_pos = position.up_height(bamboo_above as i32);
        let next_state = world.get_block_state(&next_pos);

        if current_total_height >= 16
            || !world.is_in_height_limit(next_pos.up().0.y)
            || !world.get_block_state(&next_pos.up()).is_air()
        {
            return;
        }

        let next_props = BambooLikeProperties::from_state_id(next_state.id);
        if next_props.stage == 1 {
            return;
        }

        update_leaves_and_grow(world, &next_pos, true);
    }
}

impl PlantBlockBase for BambooBlock {
    fn can_plant_on_top(
        &self,
        block_accessor: &dyn puffkin_world::world::BlockAccessor,
        pos: &puffkin_util::math::position::BlockPos,
    ) -> bool {
        let block = block_accessor.get_block(pos);
        block.has_tag(&tag::Block::MINECRAFT_SUPPORTS_BAMBOO)
    }

    fn can_place_at(&self, block_accessor: &dyn BlockAccessor, block_pos: &BlockPos) -> bool {
        <Self as PlantBlockBase>::can_plant_on_top(self, block_accessor, &block_pos.down())
    }
}
