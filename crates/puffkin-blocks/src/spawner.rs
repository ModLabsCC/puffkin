use puffkin_core::block::common::spawner;

use puffkin_macros::puffkin_block;

use puffkin_core::block::{BlockBehaviour, ExplodeArgs, OnSyncedBlockEventArgs};

#[puffkin_block("minecraft:spawner")]
pub struct SpawnerBlock;

impl BlockBehaviour for SpawnerBlock {
    fn on_synced_block_event(&self, args: OnSyncedBlockEventArgs<'_>) -> bool {
        args.r#type == 1
    }

    fn explode(&self, args: ExplodeArgs<'_>) {
        if args.explosion.destroys_blocks()
            && args
                .explosion
                .indirect_source()
                .is_some_and(|entity| entity.get_player().is_some())
        {
            spawner::spawn_after_break(args.world, args.position);
        }
    }
}
