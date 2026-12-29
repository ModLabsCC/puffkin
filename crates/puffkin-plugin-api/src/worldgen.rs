//! Worlds, biomes and custom chunk generation
//!
//! # Your own worlds and biomes
//!
//! A plugin adds them with the data pack in its plugin file, see
//! [`data_pack!`](crate::data_pack). The files are those of vanilla, below `data/my_plugin/`:
//!
//! - `dimension_type/tall.json` has the height, light and rules of a world
//! - `dimension/quarry.json` is a world that opens with the server
//! - `worldgen/biome/pit.json` is a biome with its climate, colours, mobs, features, music and
//!   sounds
//! - `worldgen/feature/`, `worldgen/placed_feature/` and `worldgen/carver/` have what the biome
//!   names
//!
//! A plugin can also open worlds itself, as many as it wants with the same type:
//!
//! ```rust,ignore
//! let server = context.get_server();
//! let world = server
//!     .create_world_with_dimension_type("quarry_2".into(), "my_plugin:tall".into(), None)
//!     .await?;
//! ```
//!
//! Music and sounds of a resource pack are written as `{"sound_id": "my_plugin:music.pit"}`. A
//! name alone has to be a sound of vanilla.
//!
//! Changed files take a restart of the server, and a world keeps the height it started with. All
//! packs and plugins together can add 188 biomes.
//!
//! # Chunk generation
//!
//! Register a [`ChunkGenerator`] to get an id, point a world at it, and the host calls
//! `handle-generate-phase` once per phase and chunk
//!
//! The chunk buffer arrives by value, so a generator owns it for the whole phase

use std::sync::Arc;

pub use crate::host::biomes::Biome as PluginBiome;
pub use crate::host::{biomes::Biome, world::GenerationPhase};
use crate::{
    host::world::ChunkBuffer,
    registry::{LocalBoxFuture, Registry},
};

static CHUNK_GENERATORS: Registry<dyn ErasedChunkGenerator> = Registry::new();

/// Custom world generation logic
///
/// Register an implementation with [`register_chunk_generator`]
///
/// The phases run in the order biomes, noise, surface and features, and each one is its own
/// method so you only write the ones you need; every default does nothing
///
/// The phase methods are async because the export is, which leaves room to await other host work,
/// while the buffer methods (`set_block_state_id`, `fill_layer` and friends) are synchronous host
/// calls
///
/// # Examples
///
/// ```rust,ignore
/// struct Flat;
///
/// impl ChunkGenerator for Flat {
///     async fn generate_surface(&self, chunk: ChunkBuffer) {
///         // fill_layer is a plain import; 1 stands in for a real block state id
///         chunk.fill_layer(chunk.get_min_y(), 1);
///     }
/// }
/// ```
#[allow(
    async_fn_in_trait,
    unused_variables,
    reason = "guest futures are intentionally not Send and defaults ignore their arguments"
)]
pub trait ChunkGenerator: Send + Sync + 'static {
    /// Assigns biomes across the chunk column
    async fn generate_biomes(&self, chunk: ChunkBuffer) {}

    /// Generates the basic terrain shape
    async fn generate_noise(&self, chunk: ChunkBuffer) {}

    /// Applies surface rules such as the top layers of grass, sand and stone
    async fn generate_surface(&self, chunk: ChunkBuffer) {}

    /// Places features, structures and decorations
    async fn generate_features(&self, chunk: ChunkBuffer) {}
}

trait ErasedChunkGenerator: Send + Sync {
    fn generate(&self, phase: GenerationPhase, chunk: ChunkBuffer) -> LocalBoxFuture<'_, ()>;
}

impl<G: ChunkGenerator> ErasedChunkGenerator for G {
    fn generate(&self, phase: GenerationPhase, chunk: ChunkBuffer) -> LocalBoxFuture<'_, ()> {
        match phase {
            GenerationPhase::Biomes => Box::pin(self.generate_biomes(chunk)),
            GenerationPhase::Noise => Box::pin(self.generate_noise(chunk)),
            GenerationPhase::Surface => Box::pin(self.generate_surface(chunk)),
            GenerationPhase::Features => Box::pin(self.generate_features(chunk)),
        }
    }
}

/// Registers a generator and returns the id to pass to a world's `set_chunk_generator`
///
/// # Examples
///
/// ```rust,ignore
/// let id = worldgen::register_chunk_generator(Flat);
/// world.set_chunk_generator(id);
/// ```
pub fn register_chunk_generator<G: ChunkGenerator>(generator: G) -> u32 {
    CHUNK_GENERATORS.register(Arc::new(generator))
}

pub(crate) async fn dispatch(generator_id: u32, phase: GenerationPhase, chunk: ChunkBuffer) {
    // The registry lock is released before the generator runs
    if let Some(generator) = CHUNK_GENERATORS.get(generator_id) {
        generator.generate(phase, chunk).await;
    }
}

/// Registration helpers for custom chunk generators.
pub struct GeneratorManager;

impl GeneratorManager {
    /// Registers a generator and returns its host callback ID.
    pub fn register<G: ChunkGenerator>(generator: G) -> u32 {
        register_chunk_generator(generator)
    }
}

impl ChunkBuffer {
    /// Returns the chunk X coordinate.
    #[must_use]
    pub fn x(&self) -> i32 {
        self.get_x()
    }

    /// Returns the chunk Z coordinate.
    #[must_use]
    pub fn z(&self) -> i32 {
        self.get_z()
    }

    /// Returns the world's minimum Y coordinate.
    #[must_use]
    pub fn min_y(&self) -> i32 {
        self.get_min_y()
    }

    /// Returns the height of the chunk column.
    #[must_use]
    pub fn height(&self) -> u32 {
        self.get_height()
    }

    /// Reads a block state at local chunk coordinates.
    #[must_use]
    pub fn get_block(&self, x: u8, y: i32, z: u8) -> u16 {
        self.get_block_state_id(x, y, z)
    }

    /// Writes a block state at local chunk coordinates.
    pub fn set_block(&self, x: u8, y: i32, z: u8, state: u16) {
        self.set_block_state_id(x, y, z, state);
    }
}
