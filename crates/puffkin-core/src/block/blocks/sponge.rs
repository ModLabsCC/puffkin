use puffkin_macros::puffkin_block;
use puffkin_util::math::vector3::Vector3;
use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

use crate::block::{BlockBehaviour, OnNeighborUpdateArgs, PlacedArgs};
use puffkin_data::particle::Particle;
use puffkin_data::sound::{Sound, SoundCategory};
use puffkin_data::{Block, BlockDirection, BlockStateId};
use puffkin_util::math::position::BlockPos;
use puffkin_world::world::BlockFlags;

#[puffkin_block("minecraft:sponge")]
pub struct SpongeBlock;

impl SpongeBlock {
    pub fn absorb_water(world: &Arc<crate::world::World>, position: &BlockPos) -> bool {
        const MAX_DEPTH: u8 = 6;
        const MAX_COUNT: usize = 64;

        let mut water_blocks = Vec::new();
        let mut visited = HashSet::new();
        let mut queue = VecDeque::new();

        queue.push_back((*position, 0));
        visited.insert(*position);

        'search: while let Some((current_pos, depth)) = queue.pop_front() {
            for direction in BlockDirection::all() {
                let next_pos = current_pos.offset(direction.to_offset());
                if !visited.insert(next_pos) || world.get_block(&next_pos) != &Block::WATER {
                    continue;
                }

                water_blocks.push(next_pos);
                if water_blocks.len() == MAX_COUNT {
                    break 'search;
                }
                if depth + 1 < MAX_DEPTH {
                    queue.push_back((next_pos, depth + 1));
                }
            }
        }

        if water_blocks.is_empty() {
            false
        } else {
            let mut event =
                crate::plugin::api::events::block::sponge_absorb::SpongeAbsorbEvent::new(
                    world.clone(),
                    *position,
                );
            if let Some(server) = world.server.upgrade() {
                event = server.plugin_manager.fire_blocking(&server, event);
            }
            if event.cancelled || world.get_block(position) != &Block::SPONGE {
                return false;
            }

            let mut absorbed = false;
            for water_pos in &water_blocks {
                absorbed |= world
                    .set_block_state_if(
                        water_pos,
                        BlockStateId::AIR,
                        BlockFlags::NOTIFY_ALL,
                        |state| Block::from_state_id(state) == &Block::WATER,
                    )
                    .is_some();
            }
            if !absorbed {
                return false;
            }
            world.set_block_state(
                position,
                Block::WET_SPONGE.default_state.id,
                BlockFlags::NOTIFY_LISTENERS,
            );

            world.play_block_sound(Sound::BlockSpongeAbsorb, SoundCategory::Blocks, *position);

            true
        }
    }
}

impl BlockBehaviour for SpongeBlock {
    fn placed(&self, args: PlacedArgs<'_>) {
        // Attempt to absorb water on placement
        Self::absorb_water(args.world, args.position);
    }

    fn on_neighbor_update(&self, args: OnNeighborUpdateArgs<'_>) {
        Self::absorb_water(args.world, args.position);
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
                args.world.play_block_sound(
                    Sound::BlockWetSpongeDries,
                    SoundCategory::Blocks,
                    *args.position,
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
