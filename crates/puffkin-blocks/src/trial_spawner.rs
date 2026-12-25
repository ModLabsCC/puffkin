use puffkin_macros::puffkin_block;

use puffkin_core::block::{BlockBehaviour, BrokenArgs};

#[puffkin_block("minecraft:trial_spawner")]
pub struct TrialSpawnerBlock;

impl BlockBehaviour for TrialSpawnerBlock {
    fn broken(&self, args: BrokenArgs<'_>) {
        args.world.remove_block_entity(args.position);
    }
}
