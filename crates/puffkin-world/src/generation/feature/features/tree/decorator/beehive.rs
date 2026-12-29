use puffkin_data::{
    Block, BlockDirection, BlockState,
    block_properties::{BeehiveProperties, HorizontalFacing},
    data_component_impl::BeesImpl,
};
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::random::RandomImpl;

use super::DecoratorContext;
use crate::generation::proto_chunk::GenerationCache;

const WORLDGEN_FACING: BlockDirection = BlockDirection::South;
const SPAWN_DIRECTIONS: [BlockDirection; 3] = [
    BlockDirection::East,
    BlockDirection::South,
    BlockDirection::West,
];

#[derive(Debug)]
pub struct BeehiveTreeDecorator {
    pub probability: f32,
}

impl BeehiveTreeDecorator {
    pub fn place<T: GenerationCache>(&self, context: &mut DecoratorContext<'_, T>) {
        let (Some(first_log), Some(last_log)) = (context.logs.first(), context.logs.last()) else {
            return;
        };
        if context.random.next_f32() >= self.probability {
            return;
        }

        let hive_y = match context.leaves.first() {
            Some(leaf) => (leaf.0.y - 1).max(first_log.0.y + 1),
            None => (first_log.0.y + 1 + context.random.next_bounded_i32(3)).min(last_log.0.y),
        };
        let mut hive_placements: Vec<_> = context
            .logs
            .iter()
            .filter(|pos| pos.0.y == hive_y)
            .flat_map(|pos| SPAWN_DIRECTIONS.map(|direction| pos.offset(direction.to_offset())))
            .collect();
        if hive_placements.is_empty() {
            return;
        }
        context.random.shuffle(&mut hive_placements);

        let Some(&pos) = hive_placements.iter().find(|pos| {
            context.is_air(**pos) && context.is_air(pos.offset(WORLDGEN_FACING.to_offset()))
        }) else {
            return;
        };
        let mut hive = BeehiveProperties::default(&Block::BEE_NEST);
        hive.facing = HorizontalFacing::South;
        let state = BlockState::from_id(hive.to_state_id(&Block::BEE_NEST));
        context.set_block(pos, state);

        let bees = (0..2 + context.random.next_bounded_i32(2))
            .map(|_| {
                BeesImpl::bee_occupant(NbtCompound::new(), context.random.next_bounded_i32(599))
            })
            .collect();
        let mut nbt = NbtCompound::new();
        nbt.put_string("id", "minecraft:beehive".to_string());
        nbt.put_int("x", pos.0.x);
        nbt.put_int("y", pos.0.y);
        nbt.put_int("z", pos.0.z);
        nbt.put_list("bees", bees);
        context.level.add_block_entity(&pos.0, nbt);
    }
}
