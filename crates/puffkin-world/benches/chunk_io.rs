#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use criterion::{Criterion, criterion_group, criterion_main};
use puffkin_data::dimension::Dimension;
use puffkin_util::{math::vector2::Vector2, world_seed::Seed};
use puffkin_world::{
    chunk::{ChunkData, format::anvil::SingleChunkDataSerializer},
    chunk_system::{Chunk, StagedChunkEnum, generate_single_chunk},
    generation::get_world_gen,
    world::WorldPortalExt,
};
use std::hint::black_box;

struct BlockRegistry;

impl WorldPortalExt for BlockRegistry {
    fn can_place_at(
        &self,
        _block: &puffkin_data::Block,
        _state: &puffkin_data::BlockState,
        _block_accessor: &dyn puffkin_world::world::BlockAccessor,
        _block_pos: &puffkin_util::math::position::BlockPos,
    ) -> bool {
        true
    }

    fn spawn_mobs_for_chunk_generation(
        &self,
        _cache: &dyn puffkin_world::generation::proto_chunk::GenerationCache,
        _biome: &'static puffkin_data::chunk::Biome,
        _chunk_x: i32,
        _chunk_z: i32,
    ) -> Vec<puffkin_nbt::compound::NbtCompound> {
        Vec::new()
    }
}

fn bench_chunk_deserialization(c: &mut Criterion) {
    let dimension = Dimension::OVERWORLD;
    let world_gen = get_world_gen(Seed(42), dimension);
    let chunk = generate_single_chunk(&world_gen, &BlockRegistry, 0, 0, StagedChunkEnum::Full);
    let Chunk::Level(chunk) = chunk else {
        panic!("full generation must return a level chunk");
    };
    let bytes = chunk
        .to_bytes()
        .expect("failed to serialize benchmark chunk");
    let pump_bytes = chunk
        .to_pump_bytes()
        .expect("failed to serialize benchmark pump chunk");
    let position = Vector2::new(chunk.x, chunk.z);

    c.bench_function("chunk_nbt_serialization", |b| {
        b.iter(|| {
            black_box(
                black_box(&chunk)
                    .to_bytes()
                    .expect("failed to serialize benchmark chunk"),
            );
        });
    });

    c.bench_function("chunk_pump_serialization", |b| {
        b.iter(|| {
            black_box(
                black_box(&chunk)
                    .to_pump_bytes()
                    .expect("failed to serialize benchmark pump chunk"),
            );
        });
    });

    c.bench_function("chunk_nbt_deserialization", |b| {
        b.iter(|| {
            black_box(
                ChunkData::from_bytes(black_box(&bytes), position)
                    .expect("failed to deserialize benchmark chunk"),
            );
        });
    });

    c.bench_function("chunk_pump_deserialization", |b| {
        b.iter(|| {
            black_box(
                ChunkData::from_bytes(black_box(&pump_bytes), position)
                    .expect("failed to deserialize benchmark pump chunk"),
            );
        });
    });
}

criterion_group!(benches, bench_chunk_deserialization);
criterion_main!(benches);
