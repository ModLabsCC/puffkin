use puffkin_data::block_properties::SnifferEggLikeProperties;
use puffkin_data::entity::EntityType;
use puffkin_data::sound::{Sound, SoundCategory};
use puffkin_data::tag::{self, Taggable};
use puffkin_data::{BlockState, BlockStateId};
use puffkin_macros::puffkin_block;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::wrap_degrees;
use puffkin_world::tick::TickPriority;
use puffkin_world::world::BlockFlags;
use uuid::Uuid;

use puffkin_core::block::{
    BlockBehaviour, OnPlaceArgs, OnScheduledTickArgs, PathComputationType, PlacedArgs,
};
use puffkin_core::entity::r#type::from_type;
use puffkin_core::world::World;

const REGULAR_HATCH_TIME_TICKS: i32 = 24000;
const BOOSTED_HATCH_TIME_TICKS: i32 = 12000;
const RANDOM_HATCH_OFFSET_TICKS: i32 = 300;

#[puffkin_block("minecraft:sniffer_egg")]
pub struct SnifferEggBlock;

impl SnifferEggBlock {
    fn hatch_boost(world: &dyn puffkin_world::world::BlockAccessor, pos: &BlockPos) -> bool {
        world
            .get_block(&pos.down())
            .has_tag(&tag::Block::MINECRAFT_SNIFFER_EGG_HATCH_BOOST)
    }

    /// Each of the three hatch stages takes a third of the hatch time.
    fn get_hatch_delay(world: &World, boosted: bool) -> i32 {
        let hatch_time = if boosted {
            BOOSTED_HATCH_TIME_TICKS
        } else {
            REGULAR_HATCH_TIME_TICKS
        };
        hatch_time / 3 + world.random().next_bounded_i32(RANDOM_HATCH_OFFSET_TICKS)
    }

    fn play_egg_sound(world: &World, sound: Sound, position: &BlockPos) {
        let pitch = 0.9 + world.random().next_f32() * 0.2;
        world.play_sound_fine(
            sound,
            SoundCategory::Blocks,
            &position.to_centered_f64(),
            0.7,
            pitch,
        );
    }
}

impl BlockBehaviour for SnifferEggBlock {
    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        let props = SnifferEggLikeProperties::default(args.block);
        props.to_state_id(args.block)
    }

    // Also runs for each hatch step, like vanilla's `onPlace`, and schedules the next one.
    fn on_state_placed(&self, args: PlacedArgs<'_>) {
        let boosted = Self::hatch_boost(args.world.as_ref(), args.position);
        let delay = Self::get_hatch_delay(args.world, boosted);
        args.world
            .schedule_block_tick(args.block, *args.position, delay, TickPriority::Normal);
    }

    fn on_scheduled_tick(&self, args: OnScheduledTickArgs<'_>) {
        let state_id = args.world.get_block_state_id(args.position);
        let mut props = SnifferEggLikeProperties::from_state_id(state_id);

        if props.hatch < 2 {
            Self::play_egg_sound(args.world, Sound::BlockSnifferEggCrack, args.position);
            props.hatch += 1;
            args.world.set_block_state(
                args.position,
                props.to_state_id(args.block),
                BlockFlags::NOTIFY_LISTENERS,
            );
        } else {
            Self::play_egg_sound(args.world, Sound::BlockSnifferEggHatch, args.position);
            args.world
                .break_block(args.position, None, BlockFlags::SKIP_DROPS);

            let sniffer = from_type(
                &EntityType::SNIFFER,
                args.position.to_centered_f64(),
                args.world,
                Uuid::new_v4(),
            );
            if let Some(mob) = sniffer.get_mob() {
                mob.spawn_as_baby();
            }
            let yaw = wrap_degrees(args.world.random().next_f32() * 360.0);
            sniffer.get_entity().set_rotation(yaw, 0.0);
            args.world.spawn_entity(sniffer);
        }
    }

    fn is_pathfindable(&self, _state: &BlockState, _computation_type: PathComputationType) -> bool {
        false
    }
}
