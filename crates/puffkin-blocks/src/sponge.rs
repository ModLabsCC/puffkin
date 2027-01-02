use puffkin_macros::puffkin_block;
use puffkin_util::math::vector3::Vector3;
use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

use puffkin_core::block::{BlockBehaviour, OnNeighborUpdateArgs, PlacedArgs, drop_loot};
use puffkin_core::plugin::api::events::block::sponge_absorb::SpongeAbsorbEvent;
use puffkin_core::world::World;
use puffkin_core::world::loot::LootContextParameters;
use puffkin_data::fluid::Fluid;
use puffkin_data::particle::Particle;
use puffkin_data::sound::{Sound, SoundCategory};
use puffkin_data::tag::{self, Taggable};
use puffkin_data::{Block, BlockDirection, BlockStateId};
use puffkin_items::bucket::take_fluid_at;
use puffkin_util::math::position::BlockPos;
use puffkin_world::world::BlockFlags;

#[puffkin_block("minecraft:sponge")]
pub struct SpongeBlock;

impl SpongeBlock {
    /// Vanilla `tryAbsorbWater`.
    fn try_absorb_water(world: &Arc<World>, position: &BlockPos) {
        let touches_water = BlockDirection::all().into_iter().any(|direction| {
            let neighbor = position.offset(direction.to_offset());
            is_absorbable(world.get_block_state_id(&neighbor))
        });
        if !touches_water {
            return;
        }
        let mut event = SpongeAbsorbEvent::new(world.clone(), *position);
        if let Some(server) = world.server.upgrade() {
            event = server.plugin_manager.fire_blocking(&server, event);
        }
        if event.cancelled || !world.get_block(position).works_like(&Block::SPONGE) {
            return;
        }
        if remove_water_breadth_first_search(world, position) {
            world.set_block_state(
                position,
                Block::WET_SPONGE.default_state.id,
                BlockFlags::NOTIFY_LISTENERS,
            );
            world.play_block_sound(Sound::BlockSpongeAbsorb, SoundCategory::Blocks, *position);
        }
    }
}

/// Water a sponge takes. A barrier only gives its water to a creative player.
fn is_absorbable(state_id: BlockStateId) -> bool {
    Fluid::of_block_state(state_id).has_tag(&tag::Fluid::MINECRAFT_WATER)
        && !state_id.to_block().works_like(&Block::BARRIER)
}

/// Removes one block at a time, so its updates reach the blocks that are still to come.
fn remove_water_breadth_first_search(world: &Arc<World>, start: &BlockPos) -> bool {
    const MAX_DEPTH: u8 = 6;
    /// Includes the sponge itself.
    const MAX_COUNT: usize = 65;

    let mut nodes = VecDeque::from([(*start, 0)]);
    let mut visited = HashSet::new();
    let mut count = 0;
    while let Some((pos, depth)) = nodes.pop_front() {
        if !visited.insert(pos) || (pos != *start && !absorb(world, &pos)) {
            continue;
        }
        count += 1;
        if count >= MAX_COUNT {
            break;
        }
        if depth < MAX_DEPTH {
            nodes.extend(
                BlockDirection::all()
                    .map(|direction| (pos.offset(direction.to_offset()), depth + 1)),
            );
        }
    }
    count > 1
}

/// Takes the water out of one block. Returns whether there was any.
fn absorb(world: &Arc<World>, pos: &BlockPos) -> bool {
    let state_id = world.get_block_state_id(pos);
    if !is_absorbable(state_id) {
        return false;
    }
    if take_fluid_at(world, *pos).is_some() {
        return true;
    }
    let block = state_id.to_block();
    if block != &Block::WATER {
        // Kelp and seagrass
        let params = LootContextParameters {
            world: Some(world),
            position: Some(pos.to_centered_f64()),
            block_state: Some(state_id.to_state()),
            ..Default::default()
        };
        drop_loot(world, block, pos, true, &params);
    }
    world.set_block_state(pos, BlockStateId::AIR, BlockFlags::NOTIFY_ALL);
    true
}

impl BlockBehaviour for SpongeBlock {
    fn placed(&self, args: PlacedArgs<'_>) {
        Self::try_absorb_water(args.world, args.position);
    }

    fn on_neighbor_update(&self, args: OnNeighborUpdateArgs<'_>) {
        Self::try_absorb_water(args.world, args.position);
    }
}

#[puffkin_block("minecraft:wet_sponge")]
pub struct WetSpongeBlock;

impl BlockBehaviour for WetSpongeBlock {
    fn placed(&self, args: PlacedArgs<'_>) {
        {
            // Check if placed where water evaporates (EnvironmentAttributes.WATER_EVAPORATES), if so, dry out
            if args.world.water_evaporates(args.position) {
                args.world.set_block_state(
                    args.position,
                    Block::SPONGE.default_state.id,
                    BlockFlags::NOTIFY_ALL,
                );

                // Play dry sound and spawn smoke particles
                let pitch = (1.0 + args.world.random().next_f32() * 0.2) * 0.7;
                args.world.play_sound_fine(
                    Sound::BlockWetSpongeDries,
                    SoundCategory::Blocks,
                    &args.position.to_centered_f64(),
                    1.0,
                    pitch,
                );

                args.world.spawn_particle(
                    Vector3::new(
                        args.position.0.x as f64 + 0.5,
                        args.position.0.y as f64 + 1.0,
                        args.position.0.z as f64 + 0.5,
                    ),
                    Vector3::new(0.25, 0.0, 0.25),
                    0.01,
                    16,
                    Particle::Cloud,
                );
            }
        }
    }
}
