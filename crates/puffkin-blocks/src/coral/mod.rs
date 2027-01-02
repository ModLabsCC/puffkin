use puffkin_data::Block;
use puffkin_data::BlockDirection;
use puffkin_data::fluid::Fluid;
use puffkin_data::tag::Taggable;
use puffkin_util::math::position::BlockPos;
use puffkin_world::tick::TickPriority;
use puffkin_world::world::{BlockAccessor, ShapeUpdateLevel};

pub mod coral_block;
pub mod coral_fan;
pub mod coral_plant;

pub fn scan_for_water(world: &dyn BlockAccessor, pos: &BlockPos) -> bool {
    for direction in BlockDirection::all() {
        let neighbor_pos = pos.offset(direction.to_offset());
        let fluid = Fluid::of_block_state(world.get_block_state_id(&neighbor_pos));
        if fluid.has_tag(&puffkin_data::tag::Fluid::MINECRAFT_WATER) {
            return true;
        }
    }
    false
}
fn is_dead_coral(block: &Block) -> bool {
    block.works_like(&Block::DEAD_BRAIN_CORAL)
        || block.works_like(&Block::DEAD_BUBBLE_CORAL)
        || block.works_like(&Block::DEAD_FIRE_CORAL)
        || block.works_like(&Block::DEAD_HORN_CORAL)
        || block.works_like(&Block::DEAD_TUBE_CORAL)
        || block.works_like(&Block::DEAD_BRAIN_CORAL_BLOCK)
        || block.works_like(&Block::DEAD_BUBBLE_CORAL_BLOCK)
        || block.works_like(&Block::DEAD_FIRE_CORAL_BLOCK)
        || block.works_like(&Block::DEAD_HORN_CORAL_BLOCK)
        || block.works_like(&Block::DEAD_TUBE_CORAL_BLOCK)
        || block.works_like(&Block::DEAD_BRAIN_CORAL_FAN)
        || block.works_like(&Block::DEAD_BRAIN_CORAL_WALL_FAN)
        || block.works_like(&Block::DEAD_BUBBLE_CORAL_FAN)
        || block.works_like(&Block::DEAD_BUBBLE_CORAL_WALL_FAN)
        || block.works_like(&Block::DEAD_FIRE_CORAL_FAN)
        || block.works_like(&Block::DEAD_FIRE_CORAL_WALL_FAN)
        || block.works_like(&Block::DEAD_HORN_CORAL_FAN)
        || block.works_like(&Block::DEAD_HORN_CORAL_WALL_FAN)
        || block.works_like(&Block::DEAD_TUBE_CORAL_FAN)
        || block.works_like(&Block::DEAD_TUBE_CORAL_WALL_FAN)
}
pub fn try_schedule_die_tick(block: &Block, world: &dyn ShapeUpdateLevel, pos: &BlockPos) {
    let tick_delay = 60 + world.next_bounded_i32(40);
    world.schedule_block_tick(block, *pos, tick_delay, TickPriority::Normal);
}
