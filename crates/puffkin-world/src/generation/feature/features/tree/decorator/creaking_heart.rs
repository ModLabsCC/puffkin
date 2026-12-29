use puffkin_data::{
    Block, BlockDirection, BlockState,
    block_properties::{Axis, CreakingHeartLikeProperties, CreakingHeartState},
    tag,
};
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::{math::position::BlockPos, random::RandomImpl};

use super::DecoratorContext;
use crate::generation::proto_chunk::GenerationCache;

#[derive(Debug)]
pub struct CreakingHeartTreeDecorator {
    pub probability: f32,
}

impl CreakingHeartTreeDecorator {
    pub fn place<T: GenerationCache>(&self, context: &mut DecoratorContext<'_, T>) {
        if context.logs.is_empty() || context.random.next_f32() >= self.probability {
            return;
        }

        let mut logs = context.logs.to_vec();
        context.random.shuffle(&mut logs);
        let is_surrounded_by_logs = |pos: &&BlockPos| {
            BlockDirection::all().iter().all(|direction| {
                let neighbor = context.block_id(pos.offset(direction.to_offset()));
                neighbor.has_tag(tag::Block::MINECRAFT_LOGS)
            })
        };
        let Some(&pos) = logs.iter().find(is_surrounded_by_logs) else {
            return;
        };

        let heart = CreakingHeartLikeProperties {
            axis: Axis::Y,
            creaking_heart_state: CreakingHeartState::Dormant,
            natural: true,
        };
        let state = BlockState::from_id(heart.to_state_id(&Block::CREAKING_HEART));
        context.set_block(pos, state);

        let mut nbt = NbtCompound::new();
        nbt.put_string("id", "minecraft:creaking_heart".to_string());
        nbt.put_int("x", pos.0.x);
        nbt.put_int("y", pos.0.y);
        nbt.put_int("z", pos.0.z);
        context.level.add_block_entity(&pos.0, nbt);
    }
}
