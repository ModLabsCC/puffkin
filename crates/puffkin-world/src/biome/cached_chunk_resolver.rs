use std::sync::PoisonError;

use dashmap::DashMap;
use puffkin_util::math::{square_f64, vector2::Vector2};
use rustc_hash::FxBuildHasher;

use crate::chunk::ChunkData;
use crate::chunk::palette::SectionBiomePalette;
use crate::chunk_system::generation_cache::SurfaceBiomeNeighborhood;
use crate::generation::biome::corner_offset;
use crate::level::SyncChunk;

const QUART_PER_SECTION: usize = 4;
const MARGIN: i32 = 1;
const SIZE: usize = 6;
const CELLS: usize = 5;
/// Blocks along each axis of a cell.
const CELL: usize = 4;

/// The biomes of the blocks in a cell, by y, z and x.
type CellBiomes = [[[u8; CELL]; CELL]; CELL];

pub struct CachedChunkBiomeResolver {
    /// Set when the chunk stores the biome of every block, which leaves nothing to resolve.
    block_biomes: Option<Box<[SectionBiomePalette]>>,
    noise_biomes: Box<[u8]>,
    /// Whether the corners of a cell have several biomes, so that distances decide.
    mixed_cells: Box<[bool]>,
    /// Only set for the corners of mixed cells, and empty if there are none.
    fiddle: Box<[[f64; 3]]>,
    y_size: usize,
    min_quart_x: i32,
    min_quart_y: i32,
    min_quart_z: i32,
}

/// Where all biome cells around a block of a chunk agree, so that no distances decide its biome.
pub(crate) struct UniformBiomes {
    /// The biome and the lowest y it holds down to, for every layer of every column of cells.
    runs: Box<[Option<(u8, i32)>]>,
    layers: usize,
    min_quart_y: i32,
}

impl UniformBiomes {
    pub(crate) fn get(&self, x: i32, y: i32, z: i32) -> Option<(u8, i32)> {
        let layer = usize::try_from(((y - 2) >> 2) - self.min_quart_y).ok()?;
        if layer >= self.layers {
            return None;
        }
        let cell = |block: i32| ((block & 15) + 2) as usize >> 2;
        self.runs[(cell(x) * CELLS + cell(z)) * self.layers + layer]
    }
}

impl CachedChunkBiomeResolver {
    pub(crate) fn uniform_biomes(&self) -> UniformBiomes {
        let layers = self.y_size - 1;
        let mut runs = Vec::with_capacity(CELLS * CELLS * layers);
        for quart_x in 0..CELLS {
            for quart_z in 0..CELLS {
                let mut below = None;
                for layer in 0..layers {
                    below = self.uniform_cell([quart_x, layer, quart_z]).map(|biome| {
                        let bottom_y = ((self.min_quart_y + layer as i32) << 2) + 2;
                        match below {
                            Some((biome_below, y)) if biome_below == biome => (biome, y),
                            _ => (biome, bottom_y),
                        }
                    });
                    runs.push(below);
                }
            }
        }
        UniformBiomes {
            runs: runs.into_boxed_slice(),
            layers,
            min_quart_y: self.min_quart_y,
        }
    }

    // Vanilla reads the margin from neighbours that are at least at the noise biome status. A
    // neighbour that isn't loaded here is replaced by the chunk's own edge.
    #[must_use]
    pub fn new(
        chunk: &ChunkData,
        loaded_chunks: &DashMap<Vector2<i32>, SyncChunk, FxBuildHasher>,
        biome_zoom_seed: i64,
    ) -> Self {
        let chunk_min_quart_x = chunk.x << 2;
        let chunk_min_quart_z = chunk.z << 2;
        let min_quart_x = chunk_min_quart_x - MARGIN;
        let min_quart_y = (chunk.section.min_y >> 2) - MARGIN;
        let min_quart_z = chunk_min_quart_z - MARGIN;
        let y_size = chunk.section.count * QUART_PER_SECTION + 2 * MARGIN as usize;
        let block_biomes = chunk
            .section
            .block_biome_sections
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .filter(|sections| sections.len() == chunk.section.count);
        if block_biomes.is_some() {
            return Self {
                block_biomes,
                noise_biomes: Box::default(),
                mixed_cells: Box::default(),
                fiddle: Box::default(),
                y_size,
                min_quart_x,
                min_quart_y,
                min_quart_z,
            };
        }
        let mut noise_biomes = vec![0u8; SIZE * y_size * SIZE].into_boxed_slice();

        // The columns that belong to the chunk before, the chunk itself and the one after it.
        let columns = [(-1, 0..1), (0, 1..5), (1, 5..SIZE)];
        for (offset_x, xs) in &columns {
            for (offset_z, zs) in &columns {
                let neighbour = if (*offset_x, *offset_z) == (0, 0) {
                    None
                } else {
                    let pos = Vector2::new(chunk.x + offset_x, chunk.z + offset_z);
                    loaded_chunks.get(&pos).map(|entry| entry.value().clone())
                };
                let is_loaded = neighbour.is_some();
                let source = neighbour.as_deref().unwrap_or(chunk);
                let sections = source
                    .section
                    .biome_sections
                    .read()
                    .unwrap_or_else(PoisonError::into_inner);
                let source_min_quart_y = source.section.min_y >> 2;
                let source_max_rel_y = (sections.len() * QUART_PER_SECTION).max(1) as i32 - 1;
                for x in xs.clone() {
                    for z in zs.clone() {
                        let [source_x, source_z] = [
                            (min_quart_x + x as i32, chunk_min_quart_x),
                            (min_quart_z + z as i32, chunk_min_quart_z),
                        ]
                        .map(|(quart, first)| {
                            let quart = if is_loaded {
                                quart
                            } else {
                                quart.clamp(first, first + 3)
                            };
                            (quart & 3) as usize
                        });
                        let start = Self::index(x, 0, z, y_size);
                        for (y, biome) in noise_biomes[start..start + y_size].iter_mut().enumerate()
                        {
                            let rel_y = (min_quart_y + y as i32 - source_min_quart_y)
                                .clamp(0, source_max_rel_y)
                                as usize;
                            *biome = sections
                                .get(rel_y >> 2)
                                .map_or(0, |section| section.get(source_x, rel_y & 3, source_z));
                        }
                    }
                }
            }
        }

        Self::from_noise_biomes(
            noise_biomes,
            y_size,
            [min_quart_x, min_quart_y, min_quart_z],
            biome_zoom_seed,
        )
    }

    fn from_noise_biomes(
        noise_biomes: Box<[u8]>,
        y_size: usize,
        [min_quart_x, min_quart_y, min_quart_z]: [i32; 3],
        biome_zoom_seed: i64,
    ) -> Self {
        let layers = y_size - 1;
        let mut mixed_cells = vec![false; CELLS * CELLS * layers].into_boxed_slice();
        for (cell, mixed) in mixed_cells.chunks_exact_mut(layers).enumerate() {
            let [a, b, c, d] = [(0, 0), (0, 1), (1, 0), (1, 1)].map(|(x, z)| {
                let start = Self::index(cell / CELLS + x, 0, cell % CELLS + z, y_size);
                &noise_biomes[start..start + y_size]
            });
            for (y, mixed) in mixed.iter_mut().enumerate() {
                let differs = |column: &[u8]| (column[y] ^ a[y]) | (column[y + 1] ^ a[y]);
                *mixed = differs(a) | differs(b) | differs(c) | differs(d) != 0;
            }
        }

        let mut fiddle = Box::default();
        if mixed_cells.contains(&true) {
            fiddle = vec![[0.0; 3]; noise_biomes.len()].into_boxed_slice();
            for (cell, _) in mixed_cells.iter().enumerate().filter(|(_, mixed)| **mixed) {
                let (column, y) = (cell / layers, cell % layers);
                for corner in Self::corners([column / CELLS, y, column % CELLS]) {
                    let [x, y, z] = corner;
                    let fiddle = &mut fiddle[Self::index(x, y, z, y_size)];
                    if *fiddle == [0.0; 3] {
                        *fiddle = corner_offset(
                            biome_zoom_seed,
                            min_quart_x + x as i32,
                            min_quart_y + y as i32,
                            min_quart_z + z as i32,
                        );
                    }
                }
            }
        }

        Self {
            block_biomes: None,
            noise_biomes,
            mixed_cells,
            fiddle,
            y_size,
            min_quart_x,
            min_quart_y,
            min_quart_z,
        }
    }

    /// For a chunk that is still generating and has the noise biomes of all its neighbours.
    pub(crate) fn from_neighborhood(
        neighborhood: &SurfaceBiomeNeighborhood,
        min_y: i32,
        height: u16,
        biome_zoom_seed: i64,
    ) -> Self {
        let min_quart_x = (neighborhood.center_x << 2) - MARGIN;
        let min_quart_y = (min_y >> 2) - MARGIN;
        let min_quart_z = (neighborhood.center_z << 2) - MARGIN;
        let quarts = i32::from(height >> 2);
        let y_size = (quarts + 2 * MARGIN) as usize;
        let mut noise_biomes = Vec::with_capacity(SIZE * y_size * SIZE);
        for quart_x in min_quart_x..min_quart_x + SIZE as i32 {
            for quart_z in min_quart_z..min_quart_z + SIZE as i32 {
                for quart_y in min_quart_y..min_quart_y + y_size as i32 {
                    let inside_y = quart_y.clamp(min_y >> 2, (min_y >> 2) + quarts - 1);
                    noise_biomes.push(
                        neighborhood
                            .get_biome_id(quart_x, inside_y, quart_z)
                            .unwrap_or_default(),
                    );
                }
            }
        }
        Self::from_noise_biomes(
            noise_biomes.into_boxed_slice(),
            y_size,
            [min_quart_x, min_quart_y, min_quart_z],
            biome_zoom_seed,
        )
    }

    /// Vanilla's `ChunkAccess.collectBiomesInPalette`: the biomes of all blocks. The palette of a
    /// section always starts with the noise biome of its first corner.
    pub(crate) fn collect_biomes_in_palettes(&self) -> Vec<u8> {
        let quarts = self.y_size - 2 * MARGIN as usize;
        let mut found = Vec::new();
        let mut add = |biome| {
            if !found.contains(&biome) {
                found.push(biome);
            }
        };
        for section_quart_y in (MARGIN as usize..=quarts).step_by(QUART_PER_SECTION) {
            add(self.noise_biome(1, section_quart_y, 1));
        }
        let mut mixed_cells = Vec::new();
        for quart_x in 0..CELLS {
            for quart_z in 0..CELLS {
                for quart_y in 0..=quarts {
                    if let Some(biome) = self.uniform_cell([quart_x, quart_y, quart_z]) {
                        add(biome);
                    } else {
                        mixed_cells.push([quart_x, quart_y, quart_z]);
                    }
                }
            }
        }
        // Only a biome that no cell has for itself needs a look at the blocks.
        for cell in mixed_cells {
            if self.cell_corners(cell).all(|biome| found.contains(&biome)) {
                continue;
            }
            let biomes = self.blend_cell(cell);
            let [xs, ys, zs] = [
                (cell[0], CELLS - 1),
                (cell[1], quarts),
                (cell[2], CELLS - 1),
            ]
            .map(|(quart, last)| {
                // The first and the last cell of an axis reach out of the chunk.
                let start = if quart == 0 { 2 } else { 0 };
                let end = if quart == last { 2 } else { CELL };
                start..end
            });
            for x in xs {
                for z in zs.clone() {
                    for y in ys.clone() {
                        let biome = biomes[y][z][x];
                        if !found.contains(&biome) {
                            found.push(biome);
                        }
                    }
                }
            }
        }
        found
    }

    #[must_use]
    pub fn fill_sections(&self) -> Box<[SectionBiomePalette]> {
        let sections = (self.y_size - 2 * MARGIN as usize) / QUART_PER_SECTION;
        (0..sections)
            .map(|index| self.fill_section(index))
            .collect()
    }

    #[must_use]
    pub fn fill_section(&self, section_index: usize) -> SectionBiomePalette {
        if let Some(block_biomes) = &self.block_biomes {
            return block_biomes[section_index].clone();
        }
        // Block b of an axis lies in interpolation cell (b + 2) / 4, see
        // getInterpolationCellStart/End. So the first cells begin two blocks before the section.
        let first_layer = section_index * QUART_PER_SECTION;
        let is_mixed = (0..CELLS * CELLS).any(|column| {
            let start = column * (self.y_size - 1) + first_layer;
            self.mixed_cells[start..start + CELLS].contains(&true)
        });
        if !is_mixed {
            return SectionBiomePalette::Homogeneous(self.noise_biome(1, first_layer + 1, 1));
        }

        let mut biomes = [[[[0u8; CELL]; CELLS]; CELLS * CELL]; CELLS * CELL];
        for quart_x in 0..CELLS {
            for quart_z in 0..CELLS {
                for quart_y in 0..CELLS {
                    let cell = [quart_x, first_layer + quart_y, quart_z];
                    let cell_biomes = self.uniform_cell(cell).map_or_else(
                        || self.blend_cell(cell),
                        |biome| [[[biome; CELL]; CELL]; CELL],
                    );
                    for (y, layer) in cell_biomes.iter().enumerate() {
                        for (z, row) in layer.iter().enumerate() {
                            biomes[quart_y * CELL + y][quart_z * CELL + z][quart_x] = *row;
                        }
                    }
                }
            }
        }
        SectionBiomePalette::from_rows(|y, z| {
            let mut row = [0; SectionBiomePalette::SIZE];
            row.copy_from_slice(&biomes[y + 2][z + 2].as_flattened()[2..18]);
            row
        })
    }

    fn uniform_cell(&self, [quart_x, quart_y, quart_z]: [usize; 3]) -> Option<u8> {
        let mixed = self.mixed_cells[(quart_x * CELLS + quart_z) * (self.y_size - 1) + quart_y];
        (!mixed).then(|| self.noise_biome(quart_x, quart_y, quart_z))
    }

    /// The corners of a cell in the order in which vanilla compares their distances.
    fn corners([quart_x, quart_y, quart_z]: [usize; 3]) -> impl Iterator<Item = [usize; 3]> {
        (0..8).map(move |corner| {
            [
                quart_x + ((corner >> 2) & 1),
                quart_y + ((corner >> 1) & 1),
                quart_z + (corner & 1),
            ]
        })
    }

    fn cell_corners(&self, cell: [usize; 3]) -> impl Iterator<Item = u8> {
        Self::corners(cell).map(|[x, y, z]| self.noise_biome(x, y, z))
    }

    /// Gives each block of a mixed cell the biome of its nearest corner.
    fn blend_cell(&self, cell: [usize; 3]) -> CellBiomes {
        let mut distances = [[[f64::INFINITY; CELL]; CELL]; CELL];
        let mut biomes = [[[0u64; CELL]; CELL]; CELL];
        for [x, y, z] in Self::corners(cell) {
            let biome = u64::from(self.noise_biome(x, y, z));
            let fiddle = self.fiddle[Self::index(x, y, z, self.y_size)];
            let squares = |axis: usize, is_far: bool| -> [f64; CELL] {
                std::array::from_fn(|block| {
                    let fract = block as f64 / 4.0;
                    square_f64(if is_far { fract - 1.0 } else { fract } + fiddle[axis])
                })
            };
            let square_x = squares(0, x != cell[0]);
            let square_y = squares(1, y != cell[1]);
            let square_z = squares(2, z != cell[2]);
            for y in 0..CELL {
                // Summed x, y, z here, unlike BiomeManager's z, y, x.
                let square_xy = square_x.map(|square_x| square_x + square_y[y]);
                for z in 0..CELL {
                    for x in 0..CELL {
                        let distance = square_xy[x] + square_z[z];
                        let nearest = &mut distances[y][z][x];
                        let biome_of_nearest = &mut biomes[y][z][x];
                        *biome_of_nearest = if *nearest > distance {
                            biome
                        } else {
                            *biome_of_nearest
                        };
                        *nearest = if *nearest > distance {
                            distance
                        } else {
                            *nearest
                        };
                    }
                }
            }
        }
        biomes.map(|layer| layer.map(|row| row.map(|biome| biome as u8)))
    }

    fn noise_biome(&self, quart_x: usize, quart_y: usize, quart_z: usize) -> u8 {
        self.noise_biomes[Self::index(quart_x, quart_y, quart_z, self.y_size)]
    }

    const fn index(quart_x: usize, quart_y: usize, quart_z: usize, y_size: usize) -> usize {
        (quart_x * SIZE + quart_z) * y_size + quart_y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECTIONS: usize = 3;
    const SEED: i64 = 0x1234_5678_9abc_def0;

    /// Vanilla's `BiomeManager.getBiome`.
    fn biome_at(resolver: &CachedChunkBiomeResolver, x: i32, y: i32, z: i32) -> u8 {
        let [abs_x, abs_y, abs_z] = [x - 2, y - 2, z - 2];
        let fract = |abs: i32| f64::from(abs & 3) / 4.0;
        let mut nearest = (f64::INFINITY, [0; 3]);
        for corner in 0..8 {
            let [far_x, far_y, far_z] = [corner >> 2 & 1, corner >> 1 & 1, corner & 1];
            let quart = [
                (abs_x >> 2) + far_x,
                (abs_y >> 2) + far_y,
                (abs_z >> 2) + far_z,
            ];
            let fiddle = corner_offset(SEED, quart[0], quart[1], quart[2]);
            let distance = square_f64(fract(abs_x) - f64::from(far_x) + fiddle[0])
                + square_f64(fract(abs_y) - f64::from(far_y) + fiddle[1])
                + square_f64(fract(abs_z) - f64::from(far_z) + fiddle[2]);
            if nearest.0 > distance {
                nearest = (distance, quart);
            }
        }
        let [x, y, z] = nearest.1;
        resolver.noise_biome(
            (x - resolver.min_quart_x) as usize,
            (y - resolver.min_quart_y) as usize,
            (z - resolver.min_quart_z) as usize,
        )
    }

    fn resolver(noise_biome: impl Fn(usize, usize, usize) -> u8) -> CachedChunkBiomeResolver {
        let y_size = SECTIONS * QUART_PER_SECTION + 2;
        let mut noise_biomes = vec![0; SIZE * y_size * SIZE].into_boxed_slice();
        for (index, biome) in noise_biomes.iter_mut().enumerate() {
            let (column, y) = (index / y_size, index % y_size);
            *biome = noise_biome(column / SIZE, y, column % SIZE);
        }
        let min_quart = [-5, -17, 7];
        CachedChunkBiomeResolver::from_noise_biomes(noise_biomes, y_size, min_quart, SEED)
    }

    #[test]
    fn sections_match_the_biome_of_each_block() {
        let random = |x: usize, y: usize, z: usize| {
            corner_offset(SEED, x as i32, y as i32, z as i32)[0].to_bits() >> 40
        };
        let resolvers = [
            resolver(|_, _, _| 7),
            resolver(|x, _, z| if x + z > 5 { 3 } else { 9 }),
            resolver(|x, y, z| if [x, y, z] == [3, 6, 2] { 1 } else { 2 }),
            resolver(|x, y, z| (random(x, y, z) % 3) as u8),
            // More than 16 biomes in a section.
            resolver(|x, y, z| (random(x, y, z) % 200) as u8),
        ];
        for resolver in resolvers {
            let min = [
                resolver.min_quart_x,
                resolver.min_quart_y,
                resolver.min_quart_z,
            ]
            .map(|quart| (quart + MARGIN) << 2);
            for (index, section) in resolver.fill_sections().iter().enumerate() {
                let expected = SectionBiomePalette::from_fn(|x, y, z| {
                    biome_at(
                        &resolver,
                        min[0] + x as i32,
                        min[1] + (index * 16 + y) as i32,
                        min[2] + z as i32,
                    )
                });
                let [found, expected] = [section, &expected].map(|section| {
                    let nbt = section.to_disk_nbt();
                    (nbt.palette, nbt.data)
                });
                assert_eq!(found, expected, "section {index}");
            }
        }
    }
}
