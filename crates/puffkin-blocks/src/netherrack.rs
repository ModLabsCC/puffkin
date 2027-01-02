use puffkin_core::block::BlockBehaviour;
use puffkin_data::block_state::BlockStateId;
use puffkin_data::tag::Taggable;
use puffkin_data::{Block, tag};
use puffkin_macros::puffkin_block;
use puffkin_util::math::position::BlockPos;
use puffkin_world::world::BlockFlags;

#[puffkin_block("minecraft:netherrack")]
pub struct NetherrackBlock;

impl BlockBehaviour for NetherrackBlock {
    fn is_valid_bonemeal_target(&self, args: puffkin_core::block::BonemealArgs<'_>) -> bool {
        // `propagatesSkylightDown` in Java, which is the only way to get a light dampening of 0.
        if args.world.get_block_state(&args.position.up()).opacity != 0 {
            return false;
        }

        for block_pos in BlockPos::iterate_outwards_ref(args.position, 1, 1, 1) {
            if args
                .world
                .get_block(&block_pos)
                .has_tag(&tag::Block::MINECRAFT_NYLIUM)
            {
                return true;
            }
        }

        false
    }

    fn perform_bonemeal(&self, args: puffkin_core::block::BonemealArgs<'_>) {
        let mut warped = false;
        let mut crimson = false;

        for block_pos in BlockPos::iterate_outwards_ref(args.position, 1, 1, 1) {
            let block = args.world.get_block(&block_pos);

            if block.works_like(&Block::WARPED_NYLIUM) {
                warped = true;
            }

            if block.works_like(&Block::CRIMSON_NYLIUM) {
                crimson = true;
            }

            if warped && crimson {
                break;
            }
        }

        if !warped && !crimson {
            return;
        }

        let end_block: BlockStateId = match (warped, crimson) {
            (true, true) => {
                if args.world.random().next_bool() {
                    Block::WARPED_NYLIUM.default_state.id
                } else {
                    Block::CRIMSON_NYLIUM.default_state.id
                }
            }
            (true, false) => Block::WARPED_NYLIUM.default_state.id,
            (false, true) => Block::CRIMSON_NYLIUM.default_state.id,
            (false, false) => Block::NETHERRACK.default_state.id,
        };

        args.world
            .set_block_state(args.position, end_block, BlockFlags::NOTIFY_ALL);
    }
}
