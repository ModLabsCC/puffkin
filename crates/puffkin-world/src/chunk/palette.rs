use std::{borrow::Cow, collections::HashMap, hash::Hash};

use puffkin_data::{
    BlockState, BlockStateId,
    biome::Biome,
    block_properties::{has_random_ticks, is_air, is_liquid},
    fluid::Fluid,
};
use puffkin_util::encompassing_bits;
use rustc_hash::FxHashMap;
use tracing::warn;

use super::format::{ChunkSectionBiomes, ChunkSectionBlockStates};

fn bedrock_palette_bits(palette_len: usize) -> u8 {
    match encompassing_bits(palette_len) {
        bits @ 0..=6 => bits,
        7..=8 => 8,
        _ => 16,
    }
}

/// 3d array indexed by y,z,x
type AbstractCube<T, const DIM: usize> = [[[T; DIM]; DIM]; DIM];

#[inline]
#[must_use]
pub fn has_random_ticking_fluid(id: BlockStateId) -> bool {
    Fluid::from_state_id(id).is_some_and(|fluid| Fluid::same_fluid_type(fluid.id, Fluid::LAVA.id))
}

/// Returns the block state for Bedrock's secondary water storage.
///
/// Java stores water inside waterlogged and aquatic block states, while Bedrock stores it in a
/// separate subchunk layer. Pure fluid blocks stay in the primary layer.
#[must_use]
pub fn bedrock_water_state(id: BlockStateId) -> BlockStateId {
    let state = BlockState::from_id(id);
    if state.is_waterlogged() || (state.is_liquid() && Fluid::from_state_id(id).is_none()) {
        puffkin_data::Block::WATER.default_state.id
    } else {
        puffkin_data::Block::AIR.default_state.id
    }
}

/// Most values that fit into a `SmallPaletteData`.
const SMALL_PALETTE_SIZE: usize = 16;

/// Up to 16 values, with four bits per position. Everything is stored inline, so a block read
/// only follows one pointer.
#[derive(Clone)]
pub struct SmallPaletteData<V, const DIM: usize> {
    /// One word per row, with the index of the lowest x in the lowest bits.
    rows: [[u64; DIM]; DIM],
    palette: [V; SMALL_PALETTE_SIZE],
    counts: [u16; SMALL_PALETTE_SIZE],
    len: usize,
}

impl<V: Eq + Copy + Default, const DIM: usize> SmallPaletteData<V, DIM> {
    /// The palette must not have more than 16 values.
    fn new(indices: &AbstractCube<u8, DIM>, palette: &[V], counts: &[u16]) -> Self {
        const { assert!(DIM <= u64::BITS as usize / 4) };
        let mut data = Self {
            rows: [[0; DIM]; DIM],
            palette: [V::default(); SMALL_PALETTE_SIZE],
            counts: [0; SMALL_PALETTE_SIZE],
            len: palette.len(),
        };
        data.palette[..palette.len()].copy_from_slice(palette);
        data.counts[..counts.len()].copy_from_slice(counts);
        for (row, indices) in data
            .rows
            .as_flattened_mut()
            .iter_mut()
            .zip(indices.as_flattened())
        {
            for (x, &index) in indices.iter().enumerate() {
                *row |= u64::from(index) << (x * 4);
            }
        }
        data
    }

    fn values(&self) -> &[V] {
        &self.palette[..self.len]
    }

    #[inline]
    const fn index(row: u64, x: usize) -> usize {
        (row >> (x * 4)) as usize % SMALL_PALETTE_SIZE
    }

    #[inline]
    fn get(&self, x: usize, y: usize, z: usize) -> V {
        debug_assert!(x < DIM);
        self.palette[Self::index(self.rows[y][z], x)]
    }

    fn indices(&self) -> impl Iterator<Item = u8> {
        self.rows
            .as_flattened()
            .iter()
            .flat_map(|&row| (0..DIM).map(move |x| Self::index(row, x) as u8))
    }

    /// Packs the index of each position into words, which never share an entry.
    fn pack(&self, bits_per_entry: u8) -> Box<[i64]> {
        let bits = usize::from(bits_per_entry);
        debug_assert!((1..=4).contains(&bits) && 1 << bits >= self.len);
        // Moves neighbouring groups of 1, 2, 4 and 8 entries together until a row has no gaps.
        let steps = [0, 1, 2, 3].map(|step| {
            let group = (1u64 << (bits << step)) - 1;
            let lower = (0..8 >> step).fold(0, |mask, pair| mask | group << (pair * (8 << step)));
            (lower, lower << (bits << step), (4 - bits) << step)
        });
        let entries_per_word = u64::BITS as usize / bits;
        let mut words = Vec::with_capacity((DIM * DIM * DIM).div_ceil(entries_per_word));
        let (mut word, mut filled) = (0, 0);
        for &row in self.rows.as_flattened() {
            let mut entries = steps.iter().fold(row, |row, (lower, upper, gap)| {
                (row & lower) | ((row >> gap) & upper)
            });
            let mut left = DIM;
            while left > 0 {
                word |= entries << (filled * bits);
                let taken = left.min(entries_per_word - filled);
                filled += taken;
                left -= taken;
                if filled == entries_per_word {
                    words.push((word & (u64::MAX >> (64 - filled * bits))).cast_signed());
                    (word, filled) = (0, 0);
                    entries >>= (taken * bits) % 64;
                }
            }
        }
        if filled > 0 {
            words.push(word.cast_signed());
        }
        words.into()
    }

    /// Returns the previous value, or `None` without a change if there is no room for the value.
    fn set(&mut self, x: usize, y: usize, z: usize, value: V) -> Option<V> {
        debug_assert!(x < DIM);
        let old_index = Self::index(self.rows[y][z], x);
        let original = self.palette[old_index];
        if original == value {
            return Some(original);
        }

        let new_index = match self.values().iter().position(|&v| v == value) {
            Some(index) => index,
            None if self.counts[old_index] == 1 => {
                self.palette[old_index] = value;
                return Some(original);
            }
            None if self.len < SMALL_PALETTE_SIZE => {
                self.palette[self.len] = value;
                self.counts[self.len] = 0;
                self.len += 1;
                self.len - 1
            }
            None => return None,
        };

        self.rows[y][z] ^= ((old_index ^ new_index) as u64) << (x * 4);
        self.counts[new_index] += 1;
        self.counts[old_index] -= 1;
        if self.counts[old_index] == 0 {
            self.swap_remove(old_index);
        }
        Some(original)
    }

    /// Removes a value that no position holds. The last value takes its index.
    fn swap_remove(&mut self, index: usize) {
        const LOWEST_BITS: u64 = 0x1111_1111_1111_1111;

        self.len -= 1;
        let last = self.len;
        self.palette[index] = self.palette[last];
        self.counts[index] = self.counts[last];
        if index == last {
            return;
        }
        for row in self.rows.as_flattened_mut() {
            // Only the four bits of positions with the last index are all set here.
            let same = !(*row ^ (last as u64 * LOWEST_BITS));
            let is_last = same & (same >> 1) & (same >> 2) & (same >> 3) & LOWEST_BITS;
            *row ^= is_last * (last ^ index) as u64;
        }
    }
}

/// More than 16 values.
#[derive(Clone)]
pub struct HeterogeneousPaletteData<V: Hash + Eq + Copy, const DIM: usize> {
    storage: PaletteStorage<V, DIM>,
    palette: Vec<V>,
    counts: Vec<u16>,
}

#[derive(Clone)]
enum PaletteStorage<V, const DIM: usize> {
    Dense(Box<AbstractCube<V, DIM>>),
    /// Stored inline, so a block read does not have to follow another pointer.
    Indexed(AbstractCube<u8, DIM>),
}

impl<V: Hash + Eq + Copy + Default, const DIM: usize> HeterogeneousPaletteData<V, DIM> {
    #[inline]
    fn get(&self, x: usize, y: usize, z: usize) -> V {
        debug_assert!(x < DIM);
        debug_assert!(y < DIM);
        debug_assert!(z < DIM);

        match &self.storage {
            PaletteStorage::Dense(cube) => cube[y][z][x],
            PaletteStorage::Indexed(indices) => self.palette[indices[y][z][x] as usize],
        }
    }

    /// Returns the Original
    fn set(&mut self, x: usize, y: usize, z: usize, value: V) -> V {
        debug_assert!(x < DIM);
        debug_assert!(y < DIM);
        debug_assert!(z < DIM);

        let original = self.get(x, y, z);
        if original == value {
            return original;
        }

        let original_index = self
            .palette
            .iter()
            .position(|v| v == &original)
            .unwrap_or(0);

        // Find or add the new value to the palette.
        let new_index = if let Some(new_index) = self.palette.iter().position(|v| v == &value) {
            self.counts[new_index] += 1;
            new_index
        } else {
            self.palette.push(value);
            self.counts.push(1);
            self.palette.len() - 1
        };

        // Handle storage upgrades or updates
        let mut upgraded = false;
        match &mut self.storage {
            PaletteStorage::Dense(cube) => {
                cube[y][z][x] = value;
            }
            PaletteStorage::Indexed(indices) => {
                if new_index <= 255 {
                    indices[y][z][x] = new_index as u8;
                } else {
                    // Upgrade to Dense
                    let mut cube = Box::new([[[V::default(); DIM]; DIM]; DIM]);
                    for (i, v) in cube
                        .as_flattened_mut()
                        .as_flattened_mut()
                        .iter_mut()
                        .enumerate()
                    {
                        let y = i / (DIM * DIM);
                        let z = (i / DIM) % DIM;
                        let x = i % DIM;
                        *v = self.palette[indices[y][z][x] as usize];
                    }
                    cube[y][z][x] = value;
                    self.storage = PaletteStorage::Dense(cube);
                    upgraded = true;
                }
            }
        }

        self.counts[original_index] -= 1;

        if self.counts[original_index] == 0 {
            let last_index = self.palette.len() - 1;
            // Remove from palette and counts Vecs if the count hits zero.
            self.palette.swap_remove(original_index);
            self.counts.swap_remove(original_index);

            if self.palette.capacity() > 16 && self.palette.len() < self.palette.capacity() / 2 {
                self.palette.shrink_to_fit();
                self.counts.shrink_to_fit();
            }

            // If we are indexed, we need to update all indices because swap_remove changed indices
            if !upgraded && let PaletteStorage::Indexed(indices) = &mut self.storage {
                for row in indices.iter_mut() {
                    for col in row.iter_mut() {
                        for idx in col.iter_mut() {
                            if *idx as usize == last_index {
                                *idx = original_index as u8;
                            }
                        }
                    }
                }
            }
        }

        original
    }
}

/// A paletted container is a cube of registry ids. It uses a custom compression scheme based on how
/// may distinct registry ids are in the cube.
#[derive(Clone)]
pub enum PalettedContainer<V: Hash + Eq + Copy + Default, const DIM: usize> {
    Homogeneous(V),
    Small(Box<SmallPaletteData<V, DIM>>),
    Heterogeneous(Box<HeterogeneousPaletteData<V, DIM>>),
}

impl<V: Hash + Eq + Copy + Default, const DIM: usize> PalettedContainer<V, DIM> {
    pub const SIZE: usize = DIM;
    pub const VOLUME: usize = DIM * DIM * DIM;

    /// Stores a mixed cube of at most 256 values.
    fn from_indices(indices: AbstractCube<u8, DIM>, palette: Vec<V>, counts: Vec<u16>) -> Self {
        if palette.len() <= SMALL_PALETTE_SIZE {
            return Self::Small(Box::new(SmallPaletteData::new(&indices, &palette, &counts)));
        }
        Self::Heterogeneous(Box::new(HeterogeneousPaletteData {
            storage: PaletteStorage::Indexed(indices),
            palette,
            counts,
        }))
    }

    /// The distinct values and how many positions hold each of them.
    fn values_and_counts(&self) -> (&[V], &[u16]) {
        match self {
            Self::Homogeneous(value) => (
                std::slice::from_ref(value),
                const { &[Self::VOLUME as u16] },
            ),
            Self::Small(data) => (data.values(), &data.counts[..data.len]),
            Self::Heterogeneous(data) => (&data.palette, &data.counts),
        }
    }

    /// Builds a complete palette without paying the bookkeeping cost of individual mutations.
    pub(crate) fn from_fn(mut value_at: impl FnMut(usize, usize, usize) -> V) -> Self {
        let first = value_at(0, 0, 0);
        let mut first_count: u16 = 1;
        let mut first_diff = None;

        'homogeneous: for y in 0..DIM {
            for z in 0..DIM {
                let x_start = usize::from(y == 0 && z == 0);
                for x in x_start..DIM {
                    let value = value_at(x, y, z);
                    if value == first {
                        first_count += 1;
                    } else {
                        first_diff = Some((x, y, z, value));
                        break 'homogeneous;
                    }
                }
            }
        }

        let Some((diff_x, diff_y, diff_z, second)) = first_diff else {
            return Self::Homogeneous(first);
        };

        let mut palette = Vec::with_capacity(16);
        palette.push(first);
        palette.push(second);
        let mut counts = Vec::<u16>::with_capacity(16);
        counts.push(first_count);
        counts.push(1);

        let mut indices = [[[0u8; DIM]; DIM]; DIM];
        indices[diff_y][diff_z][diff_x] = 1;
        let mut dense_cube: Option<Box<[[[V; DIM]; DIM]; DIM]>> = None;
        let mut last_val = second;
        let mut last_idx = 1usize;

        for y in diff_y..DIM {
            let z_start = if y == diff_y { diff_z } else { 0 };
            for z in z_start..DIM {
                let row: [V; DIM] = std::array::from_fn(|x| value_at(x, y, z));
                let is_first_row = y == diff_y && z == diff_z;
                let has_one_value = row.iter().filter(|&&v| v == last_val).count() == DIM;
                if has_one_value && !is_first_row && dense_cube.is_none() {
                    counts[last_idx] += DIM as u16;
                    indices[y][z] = [last_idx as u8; DIM];
                    continue;
                }
                let x_start = if is_first_row { diff_x + 1 } else { 0 };
                for x in x_start..DIM {
                    let value = row[x];
                    let index = if value == last_val {
                        counts[last_idx] += 1;
                        last_idx
                    } else if value == first {
                        counts[0] += 1;
                        last_val = first;
                        last_idx = 0;
                        0
                    } else if let Some(idx) = palette.iter().position(|&e| e == value) {
                        counts[idx] += 1;
                        last_val = value;
                        last_idx = idx;
                        idx
                    } else {
                        palette.push(value);
                        counts.push(1);
                        let idx = palette.len() - 1;
                        last_val = value;
                        last_idx = idx;
                        if idx == 256 {
                            let mut cube = Box::new([[[first; DIM]; DIM]; DIM]);
                            for cy in 0..=y {
                                let cz_end = if cy == y { z + 1 } else { DIM };
                                for cz in 0..cz_end {
                                    let cx_end = if cy == y && cz == z { x } else { DIM };
                                    for cx in 0..cx_end {
                                        cube[cy][cz][cx] = palette[indices[cy][cz][cx] as usize];
                                    }
                                }
                            }
                            dense_cube = Some(cube);
                        }
                        idx
                    };

                    if let Some(cube) = &mut dense_cube {
                        cube[y][z][x] = value;
                    } else {
                        indices[y][z][x] = index as u8;
                    }
                }
            }
        }

        let Some(cube) = dense_cube else {
            return Self::from_indices(indices, palette, counts);
        };
        Self::Heterogeneous(Box::new(HeterogeneousPaletteData {
            storage: PaletteStorage::Dense(cube),
            palette,
            counts,
        }))
    }

    fn bits_per_entry(&self) -> u8 {
        match self {
            Self::Homogeneous(_) => 0,
            _ => encompassing_bits(self.values_and_counts().0.len()),
        }
    }

    pub fn to_palette_and_packed_data(&self, bits_per_entry: u8) -> (Box<[V]>, Box<[i64]>) {
        match self {
            Self::Homogeneous(registry_id) => (Box::new([*registry_id]), Box::new([])),
            Self::Small(data) => {
                debug_assert!(1 << bits_per_entry >= data.len);
                let packed_indices = if bits_per_entry == 4 && DIM == 16 {
                    data.rows
                        .as_flattened()
                        .iter()
                        .map(|row| row.cast_signed())
                        .collect()
                } else {
                    data.pack(bits_per_entry)
                };
                (data.values().into(), packed_indices)
            }
            Self::Heterogeneous(data) => {
                debug_assert!(bits_per_entry >= encompassing_bits(data.counts.len()));
                debug_assert!(bits_per_entry <= 15);

                let packed_indices = match &data.storage {
                    // Don't use HashMap's here, because its slow
                    PaletteStorage::Dense(cube) => {
                        pack(cube.as_flattened().as_flattened(), bits_per_entry, |key| {
                            data.palette.iter().position(|&x| x == key).unwrap_or(0)
                        })
                    }
                    PaletteStorage::Indexed(indices) => pack(
                        indices.as_flattened().as_flattened(),
                        bits_per_entry,
                        usize::from,
                    ),
                };

                (data.palette.clone().into_boxed_slice(), packed_indices)
            }
        }
    }

    #[must_use]
    pub fn from_palette_and_packed_data(
        palette: &[V],
        packed_data: &[i64],
        minimum_bits_per_entry: u8,
    ) -> Self {
        if palette.is_empty() {
            warn!("No palette data! Defaulting...");
            return Self::Homogeneous(V::default());
        }

        if palette.len() == 1 {
            return Self::Homogeneous(palette[0]);
        }

        let bits_per_key = encompassing_bits(palette.len()).max(minimum_bits_per_entry);
        let index_mask = (1 << bits_per_key) - 1;
        let keys_per_i64 = 64 / bits_per_key;

        // Optimized path for indexed storage if palette is small enough
        if palette.len() <= 256 {
            let mut indices = [[[0u8; DIM]; DIM]; DIM];
            let mut counts = vec![0u16; palette.len()];
            let indices_flat = indices.as_flattened_mut().as_flattened_mut();

            let mut packed_data_iter = packed_data.iter();
            let mut current_packed_word = *packed_data_iter.next().unwrap_or(&0);

            for (i, index_out) in indices_flat.iter_mut().enumerate().take(Self::VOLUME) {
                let bit_index_in_word = i % keys_per_i64 as usize;
                if bit_index_in_word == 0 && i > 0 {
                    current_packed_word = *packed_data_iter.next().unwrap_or(&0);
                }

                let lookup_index = ((current_packed_word as u64)
                    >> (bit_index_in_word as u64 * bits_per_key as u64))
                    & index_mask;

                let idx = lookup_index as usize;
                if idx < palette.len() {
                    *index_out = idx as u8;
                    counts[idx] += 1;
                } else {
                    warn!("Lookup index out of bounds! Defaulting...");
                    counts[0] += 1;
                }
            }

            return Self::from_indices(indices, palette.to_vec(), counts);
        }

        let mut decompressed_values = Vec::with_capacity(Self::VOLUME);

        let mut packed_data_iter = packed_data.iter();
        let mut current_packed_word = *packed_data_iter.next().unwrap_or(&0);

        for i in 0..Self::VOLUME {
            let bit_index_in_word = i % keys_per_i64 as usize;

            if bit_index_in_word == 0 && i > 0 {
                current_packed_word = *packed_data_iter.next().unwrap_or(&0);
            }

            let lookup_index = (current_packed_word as u64
                >> (bit_index_in_word as u64 * bits_per_key as u64))
                & index_mask;

            let value = palette
                .get(lookup_index as usize)
                .copied()
                .unwrap_or_else(|| {
                    warn!("Lookup index out of bounds! Defaulting...");
                    V::default()
                });

            decompressed_values.push(value);
        }

        // Now, with all decompressed values, build the counts.
        let mut counts = vec![0; palette.len()];

        for &value in &decompressed_values {
            // This is the key optimization: find the index in the palette Vec
            // and increment the corresponding count.
            if let Some(index) = palette.iter().position(|v| v == &value) {
                counts[index] += 1;
            } else {
                // This case should ideally not happen if the palette is complete.
                warn!("Decompressed value not found in palette!");
            }
        }

        let mut cube = Box::new([[[V::default(); DIM]; DIM]; DIM]);
        cube.as_flattened_mut()
            .as_flattened_mut()
            .copy_from_slice(&decompressed_values);

        Self::Heterogeneous(Box::new(HeterogeneousPaletteData {
            storage: PaletteStorage::Dense(cube),
            palette: palette.to_vec(),
            counts,
        }))
    }

    #[inline]
    pub fn get(&self, x: usize, y: usize, z: usize) -> V {
        match self {
            Self::Homogeneous(value) => *value,
            Self::Small(data) => data.get(x, y, z),
            Self::Heterogeneous(data) => data.get(x, y, z),
        }
    }

    /// Copies the values from `x` on along a row until `row` is full.
    pub fn copy_row(&self, x: usize, y: usize, z: usize, row: &mut [V]) {
        match self {
            Self::Homogeneous(value) => row.fill(*value),
            Self::Small(data) => {
                let indices = data.rows[y][z];
                for (offset, value) in row.iter_mut().enumerate() {
                    *value = data.palette[SmallPaletteData::<V, DIM>::index(indices, x + offset)];
                }
            }
            Self::Heterogeneous(data) => match &data.storage {
                PaletteStorage::Dense(cube) => {
                    row.copy_from_slice(&cube[y][z][x..x + row.len()]);
                }
                PaletteStorage::Indexed(indices) => {
                    for (value, &index) in row.iter_mut().zip(&indices[y][z][x..]) {
                        *value = data.palette[usize::from(index)];
                    }
                }
            },
        }
    }

    pub fn set(&mut self, x: usize, y: usize, z: usize, value: V) -> V {
        debug_assert!(x < Self::SIZE);
        debug_assert!(y < Self::SIZE);
        debug_assert!(z < Self::SIZE);

        match self {
            Self::Homogeneous(original) => {
                let original = *original;
                if value != original {
                    let mut indices = [[[0; DIM]; DIM]; DIM];
                    indices[y][z][x] = 1;
                    let counts = [Self::VOLUME as u16 - 1, 1];
                    let data = SmallPaletteData::new(&indices, &[original, value], &counts);
                    *self = Self::Small(Box::new(data));
                }
                original
            }
            Self::Small(data) => {
                let Some(original) = data.set(x, y, z, value) else {
                    let mut indices = [[[0; DIM]; DIM]; DIM];
                    for (slot, index) in indices
                        .as_flattened_mut()
                        .as_flattened_mut()
                        .iter_mut()
                        .zip(data.indices())
                    {
                        *slot = index;
                    }
                    let mut data = Box::new(HeterogeneousPaletteData {
                        storage: PaletteStorage::Indexed(indices),
                        palette: data.values().to_vec(),
                        counts: data.counts.to_vec(),
                    });
                    let original = data.set(x, y, z, value);
                    *self = Self::Heterogeneous(data);
                    return original;
                };
                if data.len == 1 {
                    *self = Self::Homogeneous(data.palette[0]);
                }
                original
            }
            Self::Heterogeneous(data) => {
                let original = data.set(x, y, z, value);
                if data.counts.len() == 1 {
                    *self = Self::Homogeneous(data.palette[0]);
                }
                original
            }
        }
    }

    /// Returns whether any stored value matches the predicate.
    #[must_use]
    pub fn contains_matching(&self, mut predicate: impl FnMut(V) -> bool) -> bool {
        let (values, counts) = self.values_and_counts();
        values
            .iter()
            .zip(counts)
            .any(|(&value, &count)| count > 0 && predicate(value))
    }

    /// The stored index of every position, if there is more than one value and one byte is enough.
    fn byte_indices(&self) -> Option<Cow<'_, [u8]>> {
        match self {
            Self::Homogeneous(_) => None,
            Self::Small(data) => Some(data.indices().collect()),
            Self::Heterogeneous(data) => match &data.storage {
                PaletteStorage::Dense(_) => None,
                PaletteStorage::Indexed(indices) => {
                    Some(indices.as_flattened().as_flattened().into())
                }
            },
        }
    }

    pub fn iter(&self) -> Box<dyn Iterator<Item = V> + '_> {
        match self {
            Self::Homogeneous(registry_id) => {
                Box::new(std::iter::repeat_n(*registry_id, Self::VOLUME))
            }
            Self::Small(data) => {
                Box::new(data.indices().map(|index| data.palette[usize::from(index)]))
            }
            Self::Heterogeneous(data) => match &data.storage {
                PaletteStorage::Dense(cube) => {
                    Box::new(cube.as_flattened().as_flattened().iter().copied())
                }
                PaletteStorage::Indexed(indices) => Box::new(
                    indices
                        .as_flattened()
                        .as_flattened()
                        .iter()
                        .map(|&idx| data.palette[idx as usize]),
                ),
            },
        }
    }

    pub fn is_empty(&self) -> bool {
        match self {
            Self::Homogeneous(value) => *value == V::default(),
            _ => false,
        }
    }
}

impl<'a, V: Hash + Eq + Copy + Default, const DIM: usize> IntoIterator
    for &'a PalettedContainer<V, DIM>
{
    type Item = V;
    type IntoIter = Box<dyn Iterator<Item = Self::Item> + 'a>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// Packs the index of each value into words, which never share an entry.
fn pack<T: Copy>(values: &[T], bits_per_entry: u8, index: impl Fn(T) -> usize) -> Box<[i64]> {
    values
        .chunks(64 / usize::from(bits_per_entry))
        .map(|chunk| {
            chunk.iter().enumerate().fold(0, |acc, (position, &value)| {
                let index = index(value);
                debug_assert!((1 << bits_per_entry) > index);

                acc | ((index as u64) << (u64::from(bits_per_entry) * position as u64)) as i64
            })
        })
        .collect()
}

impl<V: Default + Hash + Eq + Copy, const DIM: usize> Default for PalettedContainer<V, DIM> {
    fn default() -> Self {
        Self::Homogeneous(V::default())
    }
}

impl BiomePalette {
    #[must_use]
    pub fn convert_network(&self) -> NetworkSerialization<u8> {
        match self {
            Self::Homogeneous(registry_id) => NetworkSerialization {
                bits_per_entry: 0,
                palette: NetworkPalette::Single(*registry_id),
                packed_data: Box::new([]),
            },
            Self::Small(_) | Self::Heterogeneous(_) => {
                let raw_bits_per_entry = self.bits_per_entry();
                if raw_bits_per_entry > BIOME_NETWORK_MAX_MAP_BITS {
                    let bits_per_entry = direct_biome_bits();
                    let values_per_i64 = 64 / bits_per_entry;
                    let mut packed_data =
                        Vec::with_capacity(Self::VOLUME.div_ceil(values_per_i64 as usize));
                    let mut current_idx = 0;
                    while current_idx < Self::VOLUME {
                        let mut acc = 0u64;
                        for i in 0..values_per_i64 as usize {
                            if current_idx + i < Self::VOLUME {
                                let y = (current_idx + i) / (Self::SIZE * Self::SIZE);
                                let z = ((current_idx + i) / Self::SIZE) % Self::SIZE;
                                let x = (current_idx + i) % Self::SIZE;
                                let value = self.get(x, y, z);
                                debug_assert!((1u16 << bits_per_entry) > u16::from(value));
                                acc |= (value as u64) << (bits_per_entry as u64 * i as u64);
                            }
                        }
                        packed_data.push(acc as i64);
                        current_idx += values_per_i64 as usize;
                    }

                    NetworkSerialization {
                        bits_per_entry,
                        palette: NetworkPalette::Direct,
                        packed_data: packed_data.into_boxed_slice(),
                    }
                } else {
                    let bits_per_entry = raw_bits_per_entry.max(BIOME_NETWORK_MIN_MAP_BITS);
                    let (palette, packed) = self.to_palette_and_packed_data(bits_per_entry);

                    NetworkSerialization {
                        bits_per_entry,
                        palette: NetworkPalette::Indirect(palette),
                        packed_data: packed,
                    }
                }
            }
        }
    }

    #[must_use]
    pub fn convert_be_network(&self) -> BeNetworkSerialization<u8> {
        match self {
            Self::Homogeneous(registry_id) => BeNetworkSerialization {
                bits_per_entry: 0,
                palette: NetworkPalette::Single(
                    Biome::from_id(*registry_id).map_or(1, |b| b.be_network_id),
                ),
                packed_data: Box::new([]),
            },
            Self::Small(_) | Self::Heterogeneous(_) => {
                let (palette, _) = self.values_and_counts();
                let bits_per_entry = bedrock_palette_bits(palette.len());

                let key_to_index_map: HashMap<_, usize> = palette
                    .iter()
                    .enumerate()
                    .map(|(index, key)| (*key, index))
                    .collect();

                let biomes_per_word = 32 / bits_per_entry;
                let volume: usize = 4096;
                let expected_word_count = volume.div_ceil(biomes_per_word as usize);
                let mut packed_data = Vec::with_capacity(expected_word_count);

                let mut current_word: u32 = 0;
                let mut current_index_in_word = 0;

                for x in 0..16 {
                    for y in 0..16 {
                        for z in 0..16 {
                            let key = self.get(x / 4, z / 4, y / 4);
                            let key_index = key_to_index_map.get(&key).unwrap_or(&0);
                            debug_assert!((1 << bits_per_entry) > *key_index);

                            current_word |= (*key_index as u32)
                                << (bits_per_entry as u32 * current_index_in_word);
                            current_index_in_word += 1;

                            if current_index_in_word == biomes_per_word as u32 {
                                packed_data.push(current_word);
                                current_word = 0;
                                current_index_in_word = 0;
                            }
                        }
                    }
                }

                // Push any remaining bits if the volume isn't a multiple of biomes_per_word
                if current_index_in_word > 0 {
                    packed_data.push(current_word);
                }

                BeNetworkSerialization {
                    bits_per_entry,
                    palette: NetworkPalette::Indirect(
                        palette
                            .iter()
                            .map(|&id| Biome::from_id(id).map_or(1, |b| b.be_network_id))
                            .collect::<Vec<_>>()
                            .into_boxed_slice(),
                    ),
                    packed_data: packed_data.into_boxed_slice(),
                }
            }
        }
    }

    /// Takes the first block of each 4x4x4 cell, like vanilla does for a neighbour that has no
    /// noise biomes of its own.
    #[must_use]
    pub fn from_block_biomes(block_biomes: &SectionBiomePalette) -> Self {
        match block_biomes {
            SectionBiomePalette::Homogeneous(id) => Self::Homogeneous(*id),
            _ => Self::from_fn(|x, y, z| block_biomes.get(x << 2, y << 2, z << 2)),
        }
    }
}

impl<const DIM: usize> PalettedContainer<u8, DIM> {
    #[must_use]
    pub fn from_disk_nbt(nbt: ChunkSectionBiomes) -> Self {
        let palette = nbt.palette;

        Self::from_palette_and_packed_data(
            &palette,
            nbt.data.as_ref().unwrap_or(&Box::default()),
            BIOME_DISK_MIN_BITS,
        )
    }

    #[must_use]
    pub fn to_disk_nbt(&self) -> ChunkSectionBiomes {
        #[expect(clippy::unnecessary_min_or_max)]
        let bits_per_entry = self.bits_per_entry().max(BIOME_DISK_MIN_BITS);
        let (palette, packed_data) = self.to_palette_and_packed_data(bits_per_entry);
        ChunkSectionBiomes {
            data: if packed_data.is_empty() {
                None
            } else {
                Some(packed_data)
            },
            palette,
        }
    }
}

impl BlockPalette {
    /// Builds a section from blocks in `ProtoChunk` order (x, then y, then z).
    pub(crate) fn from_proto_section(blocks: &[BlockStateId; Self::VOLUME]) -> Self {
        if blocks.iter().all(|&block| block == blocks[0]) {
            return Self::Homogeneous(blocks[0]);
        }
        Self::from_fn(|x, y, z| blocks[(x & 15) << 8 | (y & 15) << 4 | (z & 15)])
    }

    /// Writes the section into `blocks` in `ProtoChunk` order (x, then y, then z).
    pub(crate) fn write_proto_section(&self, blocks: &mut [BlockStateId; Self::VOLUME]) {
        fn write(
            blocks: &mut [BlockStateId; BlockPalette::VOLUME],
            block_at: impl Fn(usize, usize, usize) -> BlockStateId,
        ) {
            for (x, plane) in blocks.as_chunks_mut::<256>().0.iter_mut().enumerate() {
                for (y, row) in plane.as_chunks_mut::<16>().0.iter_mut().enumerate() {
                    for (z, block) in row.iter_mut().enumerate() {
                        *block = block_at(x, y, z);
                    }
                }
            }
        }

        match self {
            Self::Homogeneous(id) => blocks.fill(*id),
            Self::Small(data) => write(blocks, |x, y, z| data.get(x, y, z)),
            Self::Heterogeneous(data) => write(blocks, |x, y, z| data.get(x, y, z)),
        }
    }

    /// Builds Bedrock's secondary water storage for blocks whose Java state also contains water.
    ///
    /// Bedrock expects mixed secondary storages to use a one-bit, air-first palette. The first
    /// entry is the default for every position not occupied by water.
    #[must_use]
    pub fn convert_be_water_network(&self) -> Option<BeNetworkSerialization<u32>> {
        let air = puffkin_data::Block::AIR.default_state.id;
        let water = puffkin_data::Block::WATER.default_state.id;
        match self {
            Self::Homogeneous(id) => {
                (bedrock_water_state(*id) != air).then_some(BeNetworkSerialization {
                    bits_per_entry: 0,
                    palette: NetworkPalette::Single(BlockState::to_be_network_id(water)),
                    packed_data: Box::new([]),
                })
            }
            Self::Small(_) | Self::Heterogeneous(_) => {
                let (palette, _) = self.values_and_counts();
                let water_states = palette
                    .iter()
                    .map(|&id| bedrock_water_state(id) != air)
                    .collect::<Vec<_>>();
                if !water_states.iter().any(|&waterlogged| waterlogged) {
                    return None;
                }

                let key_to_index = palette
                    .iter()
                    .enumerate()
                    .map(|(index, &id)| (id, index))
                    .collect::<HashMap<_, _>>();
                let mut packed_data = vec![0u32; Self::VOLUME / u32::BITS as usize];
                let mut output_index = 0;
                for x in 0..Self::SIZE {
                    for y in 0..Self::SIZE {
                        for z in 0..Self::SIZE {
                            let palette_index = key_to_index[&self.get(x, z, y)];
                            if water_states[palette_index] {
                                packed_data[output_index / u32::BITS as usize] |=
                                    1 << (output_index % u32::BITS as usize);
                            }
                            output_index += 1;
                        }
                    }
                }

                Some(BeNetworkSerialization {
                    bits_per_entry: 1,
                    palette: NetworkPalette::Indirect(Box::new([
                        BlockState::to_be_network_id(air),
                        BlockState::to_be_network_id(water),
                    ])),
                    packed_data: packed_data.into_boxed_slice(),
                })
            }
        }
    }

    #[must_use]
    pub fn convert_network(&self) -> NetworkSerialization<u16> {
        match self {
            Self::Homogeneous(registry_id) => NetworkSerialization {
                bits_per_entry: 0,
                palette: NetworkPalette::Single(registry_id.for_java().as_u16()),
                packed_data: Box::new([]),
            },
            Self::Small(_) | Self::Heterogeneous(_) => {
                let raw_bits_per_entry = self.bits_per_entry();
                if raw_bits_per_entry > BLOCK_NETWORK_MAX_MAP_BITS {
                    let bits_per_entry = BLOCK_NETWORK_MAX_BITS;
                    let values_per_i64 = 64 / bits_per_entry;
                    let mut packed_data =
                        Vec::with_capacity(Self::VOLUME.div_ceil(values_per_i64 as usize));
                    let mut current_idx = 0;
                    while current_idx < Self::VOLUME {
                        let mut acc = 0u64;
                        for i in 0..values_per_i64 as usize {
                            if current_idx + i < Self::VOLUME {
                                let y = (current_idx + i) / (Self::SIZE * Self::SIZE);
                                let z = ((current_idx + i) / Self::SIZE) % Self::SIZE;
                                let x = (current_idx + i) % Self::SIZE;
                                let value = self.get(x, y, z).for_java().as_u16();
                                debug_assert!((1u32 << bits_per_entry) > u32::from(value));
                                acc |= (value as u64) << (bits_per_entry as u64 * i as u64);
                            }
                        }
                        packed_data.push(acc as i64);
                        current_idx += values_per_i64 as usize;
                    }

                    NetworkSerialization {
                        bits_per_entry,
                        palette: NetworkPalette::Direct,
                        packed_data: packed_data.into_boxed_slice(),
                    }
                } else {
                    let bits_per_entry = raw_bits_per_entry.max(BLOCK_NETWORK_MIN_MAP_BITS);
                    let (palette, packed) = self.to_palette_and_packed_data(bits_per_entry);

                    NetworkSerialization {
                        bits_per_entry,
                        palette: NetworkPalette::Indirect(
                            palette.iter().map(|v| v.for_java().as_u16()).collect(),
                        ),
                        packed_data: packed,
                    }
                }
            }
        }
    }

    /// `network_id` is the id of a state for the client.
    #[must_use]
    pub fn convert_be_network(
        &self,
        network_id: impl Fn(BlockStateId) -> u32,
    ) -> BeNetworkSerialization<u32> {
        match self {
            Self::Homogeneous(registry_id) => BeNetworkSerialization {
                bits_per_entry: 0,
                palette: NetworkPalette::Single(network_id(*registry_id)),
                packed_data: Box::new([]),
            },
            Self::Small(_) | Self::Heterogeneous(_) => {
                let (palette, _) = self.values_and_counts();
                let bits_per_entry = bedrock_palette_bits(palette.len());

                let key_to_index_map: HashMap<_, usize> = palette
                    .iter()
                    .enumerate()
                    .map(|(index, key)| (*key, index))
                    .collect();

                let blocks_per_word = 32 / bits_per_entry;
                let expected_word_count = Self::VOLUME.div_ceil(blocks_per_word as usize);
                let mut packed_data = Vec::with_capacity(expected_word_count);

                let mut current_word: u32 = 0;
                let mut current_index_in_word = 0;

                for x in 0..16 {
                    for y in 0..16 {
                        for z in 0..16 {
                            // Java has it in y, z, x order, so we need to convert it back to x, y, z
                            // Please test your code on bedrock before merging
                            let key = self.get(x, z, y);
                            let key_index = key_to_index_map.get(&key).unwrap_or(&0);
                            debug_assert!((1 << bits_per_entry) > *key_index);

                            current_word |= (*key_index as u32)
                                << (bits_per_entry as u32 * current_index_in_word);
                            current_index_in_word += 1;

                            if current_index_in_word == blocks_per_word as u32 {
                                packed_data.push(current_word);
                                current_word = 0;
                                current_index_in_word = 0;
                            }
                        }
                    }
                }

                // Push any remaining bits if the volume isn't a multiple of blocks_per_word
                if current_index_in_word > 0 {
                    packed_data.push(current_word);
                }

                BeNetworkSerialization {
                    bits_per_entry,
                    palette: NetworkPalette::Indirect(
                        palette.iter().map(|&id| network_id(id)).collect(),
                    ),
                    packed_data: packed_data.into_boxed_slice(),
                }
            }
        }
    }

    /// Highest block light any state in the section emits; zero means none at all. Reads the
    /// palette, not the 4096 blocks.
    #[must_use]
    pub fn max_luminance(&self) -> u8 {
        let (palette, _) = self.values_and_counts();
        palette
            .iter()
            .map(|&id| BlockState::from_id(id).luminance)
            .max()
            .unwrap_or(0)
    }

    /// Check if the entire chunk is filled with only air
    #[must_use]
    pub fn has_only_air(&self) -> bool {
        self.values_and_counts().0.iter().all(|&id| is_air(id))
    }

    /// How many blocks match the predicate.
    fn count_matching(&self, predicate: impl Fn(BlockStateId) -> bool) -> u16 {
        let (palette, counts) = self.values_and_counts();
        palette
            .iter()
            .zip(counts)
            .filter_map(|(&id, &count)| predicate(id).then_some(count))
            .sum()
    }

    #[must_use]
    pub fn random_ticking_counts(&self) -> (u16, u16) {
        (
            self.count_matching(has_random_ticks),
            self.count_matching(has_random_ticking_fluid),
        )
    }

    #[must_use]
    pub fn non_air_block_count(&self) -> u16 {
        self.count_matching(|id| !is_air(id))
    }

    #[must_use]
    pub fn liquid_block_count(&self) -> u16 {
        self.count_matching(is_liquid)
    }

    #[must_use]
    pub fn from_disk_nbt(nbt: ChunkSectionBlockStates) -> Self {
        let palette = nbt.palette;

        Self::from_palette_and_packed_data(
            &palette,
            nbt.data.as_ref().unwrap_or(&Box::default()),
            BLOCK_DISK_MIN_BITS,
        )
    }

    #[must_use]
    pub fn to_disk_nbt(&self) -> ChunkSectionBlockStates {
        let bits_per_entry = self.bits_per_entry().max(BLOCK_DISK_MIN_BITS);
        let (palette, packed_data) = self.to_palette_and_packed_data(bits_per_entry);
        ChunkSectionBlockStates {
            data: if packed_data.is_empty() {
                None
            } else {
                Some(packed_data)
            },
            palette,
        }
    }

    #[cfg(test)]
    pub(crate) fn write_pump_binary(&self, out: &mut Vec<u8>) {
        use bytes::BufMut;

        match (self, self.byte_indices()) {
            (Self::Homogeneous(id), _) => {
                out.put_u8(0);
                out.put_u16(id.as_u16());
            }
            (_, Some(indices)) => {
                let (palette, counts) = self.values_and_counts();
                out.put_u8(1);
                out.put_u16(palette.len() as u16);
                for (&id, &count) in palette.iter().zip(counts) {
                    out.put_u16(id.as_u16());
                    out.put_u16(count);
                }
                out.extend_from_slice(&indices);
            }
            (_, None) => {
                out.put_u8(2);
                for id in self {
                    out.put_u16(id.as_u16());
                }
            }
        }
    }

    pub(crate) fn collect_pump_v4_states(
        &self,
        table: &mut Vec<BlockStateId>,
        index_map: &mut FxHashMap<BlockStateId, u16>,
    ) {
        let mut insert = |id: BlockStateId| {
            if !index_map.contains_key(&id)
                && let Ok(idx) = u16::try_from(table.len())
            {
                index_map.insert(id, idx);
                table.push(id);
            }
        };
        for &id in self.values_and_counts().0 {
            insert(id);
        }
    }

    pub(crate) fn write_pump_binary_v4(
        &self,
        out: &mut Vec<u8>,
        index_map: &FxHashMap<BlockStateId, u16>,
    ) {
        use bytes::BufMut;

        let idx_of = |id: BlockStateId| index_map.get(&id).copied().unwrap_or(0);
        match (self, self.byte_indices()) {
            (Self::Homogeneous(id), _) => {
                out.put_u8(0);
                out.put_u16(idx_of(*id));
            }
            (_, Some(indices)) => {
                let (palette, _) = self.values_and_counts();
                out.put_u8(1);
                out.put_u16(palette.len() as u16);
                for &id in palette {
                    out.put_u16(idx_of(id));
                }
                out.extend_from_slice(&indices);
            }
            (_, None) => {
                out.put_u8(2);
                for id in self {
                    out.put_u16(idx_of(id));
                }
            }
        }
    }

    pub(crate) fn read_pump_binary_v4(
        buf: &mut &[u8],
        table: &[BlockStateId],
    ) -> Result<Self, super::ChunkParsingError> {
        use bytes::Buf;

        let resolve = |idx: u16| -> Result<BlockStateId, super::ChunkParsingError> {
            table.get(idx as usize).copied().ok_or_else(|| {
                super::ChunkParsingError::ErrorDeserializingChunk(format!(
                    "Block state table index {idx} out of bounds (len {})",
                    table.len()
                ))
            })
        };

        if !buf.has_remaining() {
            return Err(super::ChunkParsingError::ErrorDeserializingChunk(
                "Unexpected EOF reading block palette mode".into(),
            ));
        }
        match buf.get_u8() {
            0 => {
                if buf.remaining() < 2 {
                    return Err(super::ChunkParsingError::ErrorDeserializingChunk(
                        "Unexpected EOF reading homogeneous block palette".into(),
                    ));
                }
                Ok(Self::Homogeneous(resolve(buf.get_u16())?))
            }
            1 => {
                if buf.remaining() < 2 {
                    return Err(super::ChunkParsingError::ErrorDeserializingChunk(
                        "Unexpected EOF reading indexed block palette length".into(),
                    ));
                }
                let palette_len = buf.get_u16() as usize;
                if !(1..=256).contains(&palette_len)
                    || buf.remaining() < palette_len * 2 + Self::VOLUME
                {
                    return Err(super::ChunkParsingError::ErrorDeserializingChunk(
                        "Invalid indexed block palette length".into(),
                    ));
                }
                let mut palette = Vec::with_capacity(palette_len);
                for _ in 0..palette_len {
                    palette.push(resolve(buf.get_u16())?);
                }
                if palette_len == 1 {
                    buf.advance(Self::VOLUME);
                    return Ok(Self::Homogeneous(palette[0]));
                }
                let mut indices = [[[0u8; Self::SIZE]; Self::SIZE]; Self::SIZE];
                let flat = indices.as_flattened_mut().as_flattened_mut();
                flat.copy_from_slice(&buf[..Self::VOLUME]);
                buf.advance(Self::VOLUME);

                let mut counts = vec![0; palette_len];
                for idx in flat.iter_mut() {
                    if *idx as usize >= palette_len {
                        return Err(super::ChunkParsingError::ErrorDeserializingChunk(format!(
                            "Block palette index {} out of bounds (len {palette_len})",
                            *idx
                        )));
                    }
                    counts[*idx as usize] += 1;
                }
                Ok(Self::from_indices(indices, palette, counts))
            }
            2 => {
                if buf.remaining() < Self::VOLUME * 2 {
                    return Err(super::ChunkParsingError::ErrorDeserializingChunk(
                        "Unexpected EOF reading dense block palette".into(),
                    ));
                }
                let mut cube =
                    Box::new([[[BlockStateId::AIR; Self::SIZE]; Self::SIZE]; Self::SIZE]);
                for slot in cube.as_flattened_mut().as_flattened_mut() {
                    *slot = resolve(buf.get_u16())?;
                }
                Ok(Self::from_fn(|x, y, z| cube[y][z][x]))
            }
            mode => Err(super::ChunkParsingError::ErrorDeserializingChunk(format!(
                "Unknown block palette mode {mode}"
            ))),
        }
    }

    pub(crate) fn read_pump_binary(buf: &mut &[u8]) -> Result<Self, super::ChunkParsingError> {
        use bytes::Buf;

        if !buf.has_remaining() {
            return Err(super::ChunkParsingError::ErrorDeserializingChunk(
                "Unexpected EOF reading block palette mode".into(),
            ));
        }
        match buf.get_u8() {
            0 => {
                if buf.remaining() < 2 {
                    return Err(super::ChunkParsingError::ErrorDeserializingChunk(
                        "Unexpected EOF reading homogeneous block palette".into(),
                    ));
                }
                Ok(Self::Homogeneous(BlockStateId::new_or_air(buf.get_u16())))
            }
            1 => {
                if buf.remaining() < 2 {
                    return Err(super::ChunkParsingError::ErrorDeserializingChunk(
                        "Unexpected EOF reading indexed block palette length".into(),
                    ));
                }
                let palette_len = buf.get_u16() as usize;
                if !(1..=256).contains(&palette_len)
                    || buf.remaining() < palette_len * 4 + Self::VOLUME
                {
                    return Err(super::ChunkParsingError::ErrorDeserializingChunk(
                        "Invalid indexed block palette length".into(),
                    ));
                }
                let mut palette = Vec::with_capacity(palette_len);
                for _ in 0..palette_len {
                    palette.push(BlockStateId::new_or_air(buf.get_u16()));
                    buf.advance(2);
                }
                if palette_len == 1 {
                    buf.advance(Self::VOLUME);
                    return Ok(Self::Homogeneous(palette[0]));
                }
                let mut indices = [[[0u8; Self::SIZE]; Self::SIZE]; Self::SIZE];
                let flat = indices.as_flattened_mut().as_flattened_mut();
                flat.copy_from_slice(&buf[..Self::VOLUME]);
                buf.advance(Self::VOLUME);

                let mut counts = vec![0; palette_len];
                for idx in flat.iter_mut() {
                    if *idx as usize >= palette_len {
                        *idx = 0;
                    }
                    counts[*idx as usize] += 1;
                }
                Ok(Self::from_indices(indices, palette, counts))
            }
            2 => {
                if buf.remaining() < Self::VOLUME * 2 {
                    return Err(super::ChunkParsingError::ErrorDeserializingChunk(
                        "Unexpected EOF reading dense block palette".into(),
                    ));
                }
                let mut cube =
                    Box::new([[[BlockStateId::AIR; Self::SIZE]; Self::SIZE]; Self::SIZE]);
                for slot in cube.as_flattened_mut().as_flattened_mut() {
                    *slot = BlockStateId::new_or_air(buf.get_u16());
                }
                Ok(Self::from_fn(|x, y, z| cube[y][z][x]))
            }
            mode => Err(super::ChunkParsingError::ErrorDeserializingChunk(format!(
                "Unknown block palette mode {mode}"
            ))),
        }
    }
}

impl BiomePalette {
    #[cfg(test)]
    pub(crate) fn write_pump_binary(&self, out: &mut Vec<u8>) {
        use bytes::BufMut;

        if let Self::Homogeneous(id) = self {
            out.put_u8(0);
            out.put_u8(*id);
            return;
        }
        let (palette, counts) = self.values_and_counts();
        out.put_u8(1);
        out.put_u8(palette.len() as u8);
        for (&id, &count) in palette.iter().zip(counts) {
            out.put_u8(id);
            out.put_u16(count);
        }
        out.extend(self);
    }

    pub(crate) fn collect_pump_v4_biomes(
        &self,
        table: &mut Vec<u8>,
        index_map: &mut FxHashMap<u8, u16>,
    ) {
        let mut insert = |id: u8| {
            if !index_map.contains_key(&id)
                && let Ok(idx) = u16::try_from(table.len())
            {
                index_map.insert(id, idx);
                table.push(id);
            }
        };
        for &id in self.values_and_counts().0 {
            insert(id);
        }
    }

    pub(crate) fn write_pump_binary_v4(&self, out: &mut Vec<u8>, index_map: &FxHashMap<u8, u16>) {
        use bytes::BufMut;

        let idx_of = |id: u8| index_map.get(&id).copied().unwrap_or(0);
        let (palette, _) = self.values_and_counts();
        let Some(indices) = self.byte_indices() else {
            out.put_u8(0);
            out.put_u16(idx_of(palette[0]));
            return;
        };
        out.put_u8(1);
        out.put_u8(palette.len() as u8);
        for &id in palette {
            out.put_u16(idx_of(id));
        }
        out.extend_from_slice(&indices);
    }

    pub(crate) fn read_pump_binary_v4(
        buf: &mut &[u8],
        table: &[u8],
    ) -> Result<Self, super::ChunkParsingError> {
        use bytes::Buf;

        let resolve = |idx: u16| -> Result<u8, super::ChunkParsingError> {
            table.get(idx as usize).copied().ok_or_else(|| {
                super::ChunkParsingError::ErrorDeserializingChunk(format!(
                    "Biome table index {idx} out of bounds (len {})",
                    table.len()
                ))
            })
        };

        if !buf.has_remaining() {
            return Err(super::ChunkParsingError::ErrorDeserializingChunk(
                "Unexpected EOF reading biome palette mode".into(),
            ));
        }
        match buf.get_u8() {
            0 => {
                if buf.remaining() < 2 {
                    return Err(super::ChunkParsingError::ErrorDeserializingChunk(
                        "Unexpected EOF reading homogeneous biome palette".into(),
                    ));
                }
                Ok(Self::Homogeneous(resolve(buf.get_u16())?))
            }
            1 => {
                if !buf.has_remaining() {
                    return Err(super::ChunkParsingError::ErrorDeserializingChunk(
                        "Unexpected EOF reading indexed biome palette length".into(),
                    ));
                }
                let palette_len = buf.get_u8() as usize;
                if !(1..=Self::VOLUME).contains(&palette_len)
                    || buf.remaining() < palette_len * 2 + Self::VOLUME
                {
                    return Err(super::ChunkParsingError::ErrorDeserializingChunk(
                        "Invalid indexed biome palette length".into(),
                    ));
                }
                let mut palette = Vec::with_capacity(palette_len);
                for _ in 0..palette_len {
                    palette.push(resolve(buf.get_u16())?);
                }
                let raw_indices = &buf[..Self::VOLUME];
                buf.advance(Self::VOLUME);
                if palette_len == 1 {
                    return Ok(Self::Homogeneous(palette[0]));
                }
                let mut indices = [[[0u8; Self::SIZE]; Self::SIZE]; Self::SIZE];
                let mut counts = vec![0u16; palette_len];
                for &idx in raw_indices {
                    let Some(count) = counts.get_mut(usize::from(idx)) else {
                        return Err(super::ChunkParsingError::ErrorDeserializingChunk(format!(
                            "Biome palette index {idx} out of bounds (len {palette_len})"
                        )));
                    };
                    *count += 1;
                }
                indices
                    .as_flattened_mut()
                    .as_flattened_mut()
                    .copy_from_slice(raw_indices);
                Ok(Self::from_indices(indices, palette, counts))
            }
            mode => Err(super::ChunkParsingError::ErrorDeserializingChunk(format!(
                "Unknown biome palette mode {mode}"
            ))),
        }
    }

    pub(super) fn read_pump_binary(
        buf: &mut &[u8],
        biome_ids: Option<&super::format::PumpBiomeIds>,
    ) -> Result<Self, super::ChunkParsingError> {
        use bytes::Buf;

        if !buf.has_remaining() {
            return Err(super::ChunkParsingError::ErrorDeserializingChunk(
                "Unexpected EOF reading biome palette mode".into(),
            ));
        }
        let resolve = |id| biome_ids.map_or(id, |ids| ids[usize::from(id)]);
        match buf.get_u8() {
            0 => {
                if !buf.has_remaining() {
                    return Err(super::ChunkParsingError::ErrorDeserializingChunk(
                        "Unexpected EOF reading homogeneous biome palette".into(),
                    ));
                }
                Ok(Self::Homogeneous(resolve(buf.get_u8())))
            }
            1 => {
                if !buf.has_remaining() {
                    return Err(super::ChunkParsingError::ErrorDeserializingChunk(
                        "Unexpected EOF reading heterogeneous biome palette length".into(),
                    ));
                }
                let palette_len = buf.get_u8() as usize;
                if !(1..=Self::VOLUME).contains(&palette_len)
                    || buf.remaining() < palette_len * 3 + Self::VOLUME
                {
                    return Err(super::ChunkParsingError::ErrorDeserializingChunk(
                        "Invalid heterogeneous biome palette length".into(),
                    ));
                }
                buf.advance(palette_len * 3);
                let biomes = &buf[..Self::VOLUME];
                buf.advance(Self::VOLUME);
                Ok(Self::from_fn(|x, y, z| {
                    resolve(biomes[(y * Self::SIZE + z) * Self::SIZE + x])
                }))
            }
            mode => Err(super::ChunkParsingError::ErrorDeserializingChunk(format!(
                "Unknown biome palette mode {mode}"
            ))),
        }
    }
}

/// Represents the different types of data encoding used in Minecraft's bit-packed chunk sections.
///
/// Minecraft uses a "Palette" system to compress chunk data. Instead of sending a full
/// 15-bit `BlockState` ID for every block, it sends a smaller index (e.g., 4 bits) that
/// points to a value in these palettes.
pub enum NetworkPalette<V> {
    /// **Single Value Palette (Bits per entry: 0)**
    ///
    /// Used when an entire chunk section (16x16x16) consists of only one type of block or biome.
    /// No data array follows this palette in the network buffer.
    Single(V),
    /// **Indirect Palette (Bits per entry: 1-8 for blocks, 1-3 for biomes)**
    ///
    /// A list of unique values present in the section. The data array contains indices
    /// pointing into this list.
    Indirect(Box<[V]>),
    /// **Direct Palette (Bits per entry: 15+ for blocks, 6+ for biomes)**
    ///
    /// Used when the section is too complex for a small palette. The data array
    /// contains global Registry IDs directly. No palette list is sent.
    Direct,
}

pub struct NetworkSerialization<V> {
    pub bits_per_entry: u8,
    pub palette: NetworkPalette<V>,
    pub packed_data: Box<[i64]>,
}

pub struct BeNetworkSerialization<V> {
    pub bits_per_entry: u8,
    pub palette: NetworkPalette<V>,
    pub packed_data: Box<[u32]>,
}

// According to the wiki, palette serialization for disk and network is different. Disk
// serialization always uses a palette if greater than one entry. Network serialization packs ids
// directly instead of using a palette above a certain bits-per-entry

// TODO: Do our own testing; do we really need to handle network and disk serialization differently?
pub type BlockPalette = PalettedContainer<BlockStateId, 16>;
const BLOCK_DISK_MIN_BITS: u8 = 4;
const BLOCK_NETWORK_MIN_MAP_BITS: u8 = 4;
const BLOCK_NETWORK_MAX_MAP_BITS: u8 = 8;
pub(crate) const BLOCK_NETWORK_MAX_BITS: u8 = 16;

pub type BiomePalette = PalettedContainer<u8, 4>;
const BIOME_DISK_MIN_BITS: u8 = 0;
const BIOME_NETWORK_MIN_MAP_BITS: u8 = 1;
const BIOME_NETWORK_MAX_MAP_BITS: u8 = 3;
pub(crate) const VANILLA_BIOME_BITS: u8 = 7;

/// The bits of a biome id in packets, which clients get from the size of the registry.
fn direct_biome_bits() -> u8 {
    let needs_all_bits = Biome::added().any(|biome| biome.id >= 1 << VANILLA_BIOME_BITS);
    if needs_all_bits {
        u8::BITS as u8
    } else {
        VANILLA_BIOME_BITS
    }
}

pub type SectionBiomePalette = PalettedContainer<u8, 16>;

impl SectionBiomePalette {
    /// Like `from_fn`, for biomes that are known row by row: the ones of all x at a y and z.
    pub(crate) fn from_rows(row_at: impl Fn(usize, usize) -> [u8; Self::SIZE]) -> Self {
        let mut data = SmallPaletteData {
            rows: [[0; Self::SIZE]; Self::SIZE],
            palette: [0; SMALL_PALETTE_SIZE],
            counts: [0; SMALL_PALETTE_SIZE],
            len: 0,
        };
        for y in 0..Self::SIZE {
            for z in 0..Self::SIZE {
                let biomes = row_at(y, z);
                let mut indices = [0u8; Self::SIZE];
                let mut known = 0;
                for index in 0..SMALL_PALETTE_SIZE {
                    if known == Self::SIZE as u16 {
                        break;
                    }
                    if index == data.len {
                        let is_new = |biome: &&u8| !data.palette[..data.len].contains(*biome);
                        if let Some(&biome) = biomes.iter().find(is_new) {
                            data.palette[index] = biome;
                            data.len += 1;
                        }
                    }
                    let mut count = 0;
                    for (slot, &biome) in indices.iter_mut().zip(&biomes) {
                        let same = u8::from(biome == data.palette[index]);
                        *slot |= same * index as u8;
                        count += same;
                    }
                    data.counts[index] += u16::from(count);
                    known += u16::from(count);
                }
                if known < Self::SIZE as u16 {
                    return Self::from_fn(|x, y, z| row_at(y, z)[x]);
                }
                for (x, &index) in indices.iter().enumerate() {
                    data.rows[y][z] |= u64::from(index) << (x * 4);
                }
            }
        }
        if data.len == 1 {
            return Self::Homogeneous(data.palette[0]);
        }
        Self::Small(Box::new(data))
    }

    /// Whether the saved biomes hold one entry per block, like vanilla 26.4, and not one per
    /// 4x4x4 cell. A section with a single biome has no data, so it's never counted as per block.
    #[must_use]
    pub fn is_stored_per_block(nbt: &ChunkSectionBiomes) -> bool {
        if nbt.palette.len() >= 2
            && let Some(data) = &nbt.data
        {
            let bits = encompassing_bits(nbt.palette.len());
            let entries_per_long = 64 / bits;
            let longs = Self::VOLUME.div_ceil(usize::from(entries_per_long));

            data.len() == longs
        } else {
            false
        }
    }

    /// Gives all 64 blocks of one 4x4x4 cell the same biome. The coordinates count cells, like
    /// those of a `BiomePalette`.
    pub fn fill_cell(&mut self, cell_x: usize, cell_y: usize, cell_z: usize, biome: u8) {
        let cell = Self::SIZE / BiomePalette::SIZE;
        for y in 0..cell {
            for z in 0..cell {
                for x in 0..cell {
                    self.set(
                        cell_x * cell + x,
                        cell_y * cell + y,
                        cell_z * cell + z,
                        biome,
                    );
                }
            }
        }
    }

    /// Catches up with noise biomes that changed while these blocks were not looked at. `saved`
    /// is the noise palette these blocks were stored with and `current` is the one the chunk
    /// holds now. A build that doesn't know per-block biomes only changes the noise palette, so
    /// a cell that differs between the two gives its new biome to all of its blocks.
    pub fn follow_noise_biomes(&mut self, saved: &BiomePalette, current: &BiomePalette) {
        for y in 0..BiomePalette::SIZE {
            for z in 0..BiomePalette::SIZE {
                for x in 0..BiomePalette::SIZE {
                    let biome = current.get(x, y, z);
                    if saved.get(x, y, z) != biome {
                        self.fill_cell(x, y, z, biome);
                    }
                }
            }
        }
    }

    #[must_use]
    pub fn convert_network(&self) -> NetworkSerialization<u8> {
        match self {
            Self::Homogeneous(registry_id) => NetworkSerialization {
                bits_per_entry: 0,
                palette: NetworkPalette::Single(*registry_id),
                packed_data: Box::new([]),
            },
            Self::Small(_) | Self::Heterogeneous(_) => {
                let bits_per_entry = self.bits_per_entry();
                let (palette, packed_data) = self.to_palette_and_packed_data(bits_per_entry);
                NetworkSerialization {
                    bits_per_entry,
                    palette: NetworkPalette::Indirect(palette),
                    packed_data,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BiomePalette, BlockPalette, NetworkPalette, PalettedContainer, SectionBiomePalette, pack,
    };
    use puffkin_data::{Block, BlockStateId};

    #[test]
    fn matching_visits_distinct_values_after_mutations() {
        let mut palette = BlockPalette::default();
        let plate = Block::STONE_PRESSURE_PLATE.default_state.id;
        assert!(!palette.contains_matching(|state| state == plate));
        palette.set(1, 2, 3, plate);
        assert!(palette.contains_matching(|state| state == plate));
        let mut visited = Vec::new();
        assert!(!palette.contains_matching(|state| {
            visited.push(state);
            false
        }));
        assert_eq!(visited.len(), 2);
        palette.set(1, 2, 3, Block::AIR.default_state.id);
        assert!(!palette.contains_matching(|state| state == plate));
    }

    #[test]
    fn small_palettes_pack_like_single_indices() {
        for values in 2..=16u16 {
            let palette = PalettedContainer::<u16, 16>::from_fn(|x, y, z| {
                let place = (z * 256 + y * 16 + x) as u32;
                (place.wrapping_mul(2_654_435_761) >> 20) as u16 % values
            });
            let PalettedContainer::Small(data) = &palette else {
                panic!("{values} values fit into a small palette");
            };
            let indices: Vec<u8> = data.indices().collect();
            for bits in values.next_power_of_two().ilog2() as u8..=4 {
                assert_eq!(data.pack(bits), pack(&indices, bits, usize::from));
            }
        }
    }

    #[test]
    fn matching_ignores_unused_entries_in_packed_palettes() {
        let palette =
            PalettedContainer::<u16, 2>::from_palette_and_packed_data(&[10, 20, 30], &[2], 2);
        assert!(palette.contains_matching(|value| value == 10));
        assert!(palette.contains_matching(|value| value == 30));
        assert!(!palette.contains_matching(|value| value == 20));
    }

    #[test]
    fn matching_includes_fallback_for_invalid_packed_indices() {
        let palette =
            PalettedContainer::<u16, 2>::from_palette_and_packed_data(&[10, 20, 30], &[0xffff], 2);
        assert!(palette.iter().all(|value| value == 10));
        assert!(palette.contains_matching(|value| value == 10));
        assert!(!palette.contains_matching(|value| value == 20 || value == 30));
    }

    #[test]
    fn matching_uses_stored_indices_when_binary_counts_are_incorrect()
    -> Result<(), Box<dyn std::error::Error>> {
        use bytes::BufMut;

        let plate = Block::STONE_PRESSURE_PLATE.default_state.id;
        let air = Block::AIR.default_state.id;
        let mut encoded = vec![1, 0, 2];
        encoded.put_u16(plate.as_u16());
        encoded.put_u16(0);
        encoded.put_u16(air.as_u16());
        encoded.put_u16(BlockPalette::VOLUME as u16);
        encoded.resize(encoded.len() + BlockPalette::VOLUME, 0);
        let palette = BlockPalette::read_pump_binary(&mut encoded.as_slice())?;
        assert!(palette.iter().all(|value| value == plate));
        assert!(palette.contains_matching(|value| value == plate));
        assert!(!palette.contains_matching(|value| value == air));
        Ok(())
    }

    fn network_palette_values(palette: NetworkPalette<u16>) -> Option<Box<[u16]>> {
        match palette {
            NetworkPalette::Single(value) => Some(Box::new([value])),
            NetworkPalette::Indirect(values) => Some(values),
            NetworkPalette::Direct => None,
        }
    }

    fn assert_bulk_matches_mutations(value_at: impl Fn(usize, usize, usize) -> BlockStateId) {
        let mut mutated = BlockPalette::default();
        for y in 0..BlockPalette::SIZE {
            for z in 0..BlockPalette::SIZE {
                for x in 0..BlockPalette::SIZE {
                    mutated.set(x, y, z, value_at(x, y, z));
                }
            }
        }
        let bulk = BlockPalette::from_fn(value_at);

        assert_eq!(
            mutated.iter().collect::<Vec<_>>(),
            bulk.iter().collect::<Vec<_>>()
        );
        assert_eq!(
            mutated.random_ticking_counts(),
            bulk.random_ticking_counts()
        );
        assert_eq!(mutated.non_air_block_count(), bulk.non_air_block_count());
        assert_eq!(mutated.liquid_block_count(), bulk.liquid_block_count());

        let mutated_network = mutated.convert_network();
        let bulk_network = bulk.convert_network();
        assert_eq!(mutated_network.bits_per_entry, bulk_network.bits_per_entry);
        assert_eq!(mutated_network.packed_data, bulk_network.packed_data);
        assert_eq!(
            network_palette_values(mutated_network.palette),
            network_palette_values(bulk_network.palette)
        );
    }

    #[test]
    fn bulk_palette_matches_individual_mutations() {
        let states = [
            Block::AIR.default_state.id,
            Block::STONE.default_state.id,
            Block::WATER.default_state.id,
            Block::LAVA.default_state.id,
        ];
        assert_bulk_matches_mutations(|x, y, z| states[(x + y + z) % states.len()]);
    }

    #[test]
    fn values_come_and_go_across_all_storages() {
        let state = |id: usize| BlockStateId::new_or_air(id as u16);
        let mut blocks = vec![state(0); BlockPalette::VOLUME];
        let mut palette = BlockPalette::default();
        // More than 256 values, then back to a single one, then a full palette of 16.
        let writes = (0..BlockPalette::VOLUME)
            .map(|i| (i, i % 300))
            .chain((0..BlockPalette::VOLUME).map(|i| (i, 5)))
            .chain((0..BlockPalette::VOLUME).map(|i| (i * 7 % BlockPalette::VOLUME, i * i % 23)))
            .chain((0..BlockPalette::VOLUME).map(|i| (i, i / 256)));
        for (step, (index, id)) in writes.enumerate() {
            let (x, y, z) = (index % 16, index / 256, index / 16 % 16);
            assert_eq!(palette.set(x, y, z, state(id)), blocks[index]);
            blocks[index] = state(id);
            if step % 256 == 255 {
                assert!(palette.iter().eq(blocks.iter().copied()));
                let bulk = BlockPalette::from_fn(|x, y, z| blocks[y * 256 + z * 16 + x]);
                assert_eq!(palette.non_air_block_count(), bulk.non_air_block_count());
                let disk = BlockPalette::from_disk_nbt(palette.to_disk_nbt());
                assert!(disk.iter().eq(blocks.iter().copied()));
            }
        }
    }

    #[test]
    fn bulk_palette_handles_homogeneous_sections() {
        assert_bulk_matches_mutations(|_, _, _| Block::STONE.default_state.id);
    }

    #[test]
    fn bulk_palette_handles_direct_network_palettes() {
        assert_bulk_matches_mutations(|x, y, z| {
            BlockStateId::new_or_air(((y * 256 + z * 16 + x) % 300) as u16)
        });
    }

    #[test]
    fn direct_biome_palette_keeps_the_high_bit() {
        crate::biome::add_biome(240, "puffkin_test:direct_palette");
        let palette = BiomePalette::from_fn(|x, y, z| if x == 0 { 240 } else { (y * 4 + z) as u8 });
        let network = palette.convert_network();
        assert_eq!(network.bits_per_entry, 8);
        assert_eq!(network.packed_data[0] & 0xffff, 240);
    }

    #[test]
    fn section_biomes_use_per_block_network_layout() {
        let palette = SectionBiomePalette::from_fn(|x, _, _| (x % 9) as u8);
        let network = palette.convert_network();

        assert_eq!(network.bits_per_entry, 4);
        assert_eq!(network.packed_data.len(), 4096 / 16);
        assert!(matches!(network.palette, NetworkPalette::Indirect(values) if values.len() == 9));
    }

    #[test]
    fn bedrock_palette_uses_supported_bit_widths() {
        let palette = BlockPalette::from_fn(|x, y, z| {
            BlockStateId::new(((y * 256 + z * 16 + x) % 65) as u16).unwrap()
        });
        let network = palette.convert_be_network(puffkin_data::BlockState::to_be_network_id);

        assert_eq!(network.bits_per_entry, 8);
        assert_eq!(network.packed_data.len(), 1024);
        assert!(matches!(network.palette, NetworkPalette::Indirect(values) if values.len() == 65));
    }

    #[test]
    fn bedrock_water_palette_uses_bedrock_block_order() {
        let mut palette = BlockPalette::default();
        palette.set(1, 2, 3, Block::SEAGRASS.default_state.id);

        let network = palette.convert_be_water_network().unwrap();
        let (x, y, z) = (1, 2, 3);
        let bedrock_index = x * 256 + z * 16 + y;

        assert_eq!(network.bits_per_entry, 1);
        assert_eq!(
            network.packed_data[bedrock_index / 32],
            1 << (bedrock_index % 32)
        );
        assert_eq!(
            network
                .packed_data
                .iter()
                .filter(|&&word| word != 0)
                .count(),
            1
        );
    }

    #[test]
    fn block_biomes_follow_only_the_noise_cells_that_changed() {
        // Two single blocks of biome 7 in a section of biome 1, in the cells (1, 0, 0) and
        // (2, 0, 0).
        let mut blocks = SectionBiomePalette::Homogeneous(1);
        blocks.set(5, 0, 0, 7);
        blocks.set(9, 0, 0, 7);
        let saved = BiomePalette::Homogeneous(1);
        let mut current = saved.clone();
        current.set(1, 0, 0, 3);

        blocks.follow_noise_biomes(&saved, &current);

        // The whole changed cell, from its first block to its last.
        assert_eq!(blocks.get(4, 0, 0), 3);
        assert_eq!(blocks.get(5, 0, 0), 3);
        assert_eq!(blocks.get(7, 3, 3), 3);
        // Its neighbours keep what they had, block by block.
        assert_eq!(blocks.get(3, 0, 0), 1);
        assert_eq!(blocks.get(8, 0, 0), 1);
        assert_eq!(blocks.get(9, 0, 0), 7);
        assert_eq!(blocks.get(4, 4, 0), 1);
    }
}
