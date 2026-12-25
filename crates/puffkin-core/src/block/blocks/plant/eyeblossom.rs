use std::sync::Arc;

use puffkin_data::{
    Block, BlockId, BlockStateId,
    effect::StatusEffect,
    entity::EntityType,
    particle::Particle,
    sound::{Sound, SoundCategory},
    tag::{self, Taggable},
};
use puffkin_util::{
    Difficulty,
    math::{position::BlockPos, vector3::Vector3},
};
use puffkin_world::{tick::TickPriority, world::BlockFlags};

use crate::{
    block::{
        BlockBehaviour, BlockMetadata, CanPlaceAtArgs, GetStateForNeighborUpdateArgs,
        OnEntityCollisionArgs, OnScheduledTickArgs, RandomTickArgs, blocks::plant::PlantBlockBase,
    },
    world::World,
};

const EYEBLOSSOM_XZ_RANGE: i32 = 3;
const EYEBLOSSOM_Y_RANGE: i32 = 2;

pub struct EyeblossomBlock;

impl EyeblossomBlock {
    pub(crate) fn spawn_transform_particle(world: &World, pos: &BlockPos, open: bool) {
        let random = world.random();
        let center = pos.to_centered_f64();
        let scale = 0.5 + random.next_f64();
        let offset = Vector3::new(
            random.next_f64() - 0.5,
            random.next_f64() + 1.0,
            random.next_f64() - 0.5,
        );
        let color = if open {
            Particle::OPEN_EYEBLOSSOM_TRAIL_COLOR
        } else {
            Particle::CLOSED_EYEBLOSSOM_TRAIL_COLOR
        };
        let target = center + offset * scale;
        world.spawn_trail_particle(center, target, color, (20.0 * scale) as i32, false);
    }

    #[must_use]
    pub const fn bee_interaction_effect() -> puffkin_data::potion::Effect {
        puffkin_data::potion::Effect {
            effect_type: &StatusEffect::POISON,
            duration: 25,
            amplifier: 0,
            ambient: false,
            show_particles: true,
            show_icon: true,
            blend: true,
        }
    }
}

impl BlockMetadata for EyeblossomBlock {
    fn ids() -> Box<[BlockId]> {
        Box::new([BlockId::OPEN_EYEBLOSSOM, BlockId::CLOSED_EYEBLOSSOM])
    }
}

impl BlockBehaviour for EyeblossomBlock {
    fn can_place_at(&self, args: CanPlaceAtArgs<'_>) -> bool {
        <Self as PlantBlockBase>::can_place_at(self, args.block_accessor, args.position)
    }

    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        <Self as PlantBlockBase>::get_state_for_neighbor_update(
            self,
            args.world,
            args.position,
            args.state_id,
        )
    }

    fn on_scheduled_tick(&self, args: OnScheduledTickArgs<'_>) {
        let was_open = args.block == &Block::OPEN_EYEBLOSSOM;
        if try_changing_state(args.world, args.block, args.position) {
            let sound = if was_open {
                Sound::BlockEyeblossomClose
            } else {
                Sound::BlockEyeblossomOpen
            };
            args.world.play_sound(
                sound,
                SoundCategory::Blocks,
                &args.position.to_centered_f64(),
            );
        }
    }

    fn random_tick(&self, args: RandomTickArgs<'_>) {
        let was_open = args.block == &Block::OPEN_EYEBLOSSOM;
        if try_changing_state(args.world, args.block, args.position) {
            let sound = if was_open {
                Sound::BlockEyeblossomCloseLong
            } else {
                Sound::BlockEyeblossomOpenLong
            };
            args.world.play_sound(
                sound,
                SoundCategory::Blocks,
                &args.position.to_centered_f64(),
            );
        }
    }

    fn on_entity_collision(&self, args: OnEntityCollisionArgs<'_>) {
        if args.world.level_info.load().difficulty == Difficulty::Peaceful {
            return;
        }

        if args.entity.get_entity().entity_type == &EntityType::BEE
            && args.block.has_tag(&tag::Block::MINECRAFT_BEE_ATTRACTIVE)
            && let Some(living_entity) = args.entity.get_living_entity()
            && !living_entity.has_effect(&StatusEffect::POISON)
        {
            living_entity.add_effect(Self::bee_interaction_effect());
        }
    }
}

impl PlantBlockBase for EyeblossomBlock {}

pub fn try_changing_state(world: &Arc<World>, current_block: &Block, pos: &BlockPos) -> bool {
    let is_open = current_block == &Block::OPEN_EYEBLOSSOM;
    let should_be_open = world.eyeblossom_open(pos).unwrap_or(is_open);

    if should_be_open == is_open {
        return false;
    }

    let new_block = if is_open {
        &Block::CLOSED_EYEBLOSSOM
    } else {
        &Block::OPEN_EYEBLOSSOM
    };

    world.set_block_state(pos, new_block.default_state.id, BlockFlags::NOTIFY_ALL);

    EyeblossomBlock::spawn_transform_particle(world, pos, should_be_open);

    let mut nearby_offsets = Vec::new();
    for dx in -EYEBLOSSOM_XZ_RANGE..=EYEBLOSSOM_XZ_RANGE {
        for dy in -EYEBLOSSOM_Y_RANGE..=EYEBLOSSOM_Y_RANGE {
            for dz in -EYEBLOSSOM_XZ_RANGE..=EYEBLOSSOM_XZ_RANGE {
                if dx == 0 && dy == 0 && dz == 0 {
                    continue;
                }
                let offset = Vector3::new(dx, dy, dz);
                if world.get_block(&pos.offset(offset)) == current_block {
                    nearby_offsets.push(offset);
                }
            }
        }
    }
    // The order of vanilla's `BlockScanUtils.findBlocks`, which goes section by section.
    nearby_offsets.sort_by_key(|&offset| {
        let BlockPos(Vector3 { x, y, z }) = pos.offset(offset);
        (x >> 4, z >> 4, y >> 4, y, z, x)
    });
    for offset in nearby_offsets {
        let distance =
            f64::from(offset.x * offset.x + offset.y * offset.y + offset.z * offset.z).sqrt();
        let delay = world
            .random()
            .next_inbetween_i32((distance * 5.0) as i32, (distance * 10.0) as i32);
        world.schedule_block_tick(
            current_block,
            pos.offset(offset),
            delay,
            TickPriority::Normal,
        );
    }

    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::EntityBase;
    use crate::test_support;
    use puffkin_data::{
        dimension::Dimension,
        packet::{CURRENT_MC_VERSION, clientbound::play::LEVEL_PARTICLES},
    };
    use puffkin_protocol::{
        java::{client::play::CKeepAlive, packet_decoder::TCPNetworkDecoder},
        ser::NetworkReadExt,
    };
    use puffkin_world::chunk::ChunkData;

    #[tokio::test]
    async fn eyeblossom_particle_includes_trail_options() -> Result<(), Box<dyn std::error::Error>>
    {
        let folder = tempfile::tempdir()?;
        let server = test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let pos = BlockPos::new(8, 64, 8);
        world
            .level
            .loaded_chunks
            .insert(pos.chunk_position(), ChunkData::empty_sync(0, 0));
        let (player, peer) = test_support::java_sound_recipient(&server, &world, "Recipient")?;
        player.get_entity().set_pos(pos.to_centered_f64());
        let (block, color) = if world.eyeblossom_open(&pos).ok_or("missing flower state")? {
            (
                &Block::CLOSED_EYEBLOSSOM,
                Particle::OPEN_EYEBLOSSOM_TRAIL_COLOR,
            )
        } else {
            (
                &Block::OPEN_EYEBLOSSOM,
                Particle::CLOSED_EYEBLOSSOM_TRAIL_COLOR,
            )
        };
        assert!(try_changing_state(&world, block, &pos));
        assert!(
            player
                .client
                .java()
                .ok_or("missing client")?
                .try_send_packet(&CKeepAlive::new(1))
        );
        let mut decoder = TCPNetworkDecoder::new(tokio::io::BufReader::new(peer));
        let packets =
            test_support::read_java_packets_through_marker(&mut decoder, CURRENT_MC_VERSION, 1)
                .await?;
        let packet = packets
            .iter()
            .find(|p| p.id == LEVEL_PARTICLES.0)
            .ok_or("missing particle")?;
        let mut data = packet.payload.as_ref();
        assert_eq!(data.get_var_int()?.0, i32::from(Particle::Trail.to_id()));
        let target = Vector3::new(data.get_f64_be()?, data.get_f64_be()?, data.get_f64_be()?);
        assert!(target.y > pos.to_centered_f64().y);
        assert_eq!(data.get_i32_be()?, color);
        assert!((10..30).contains(&data.get_var_int()?.0));
        assert!(!data.get_bool()?);
        assert!(!data.get_bool()?);
        world.level.shutdown().await;
        Ok(())
    }
}
