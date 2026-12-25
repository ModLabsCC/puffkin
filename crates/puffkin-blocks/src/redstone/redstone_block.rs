use puffkin_macros::puffkin_block;

use puffkin_core::block::{BlockBehaviour, EmitsRedstonePowerArgs, GetRedstonePowerArgs};

#[puffkin_block("minecraft:redstone_block")]
pub struct RedstoneBlock;

impl BlockBehaviour for RedstoneBlock {
    fn get_weak_redstone_power(&self, _args: GetRedstonePowerArgs<'_>) -> u8 {
        15
    }

    fn emits_redstone_power(&self, _args: EmitsRedstonePowerArgs<'_>) -> bool {
        true
    }
}
