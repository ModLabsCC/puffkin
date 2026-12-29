use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use puffkin_util::math::{floor_to_i32, vector2::Vector2};

use super::{CARVER_RADIUS, CarverOutput};

const SIZE: i32 = CARVER_RADIUS * 2 + 1;
const REGION_SIZE: i32 = 16;
/// 12 KiB each. Enough for eight players that are far away from each other.
const MAX_REGIONS: usize = 128;

/// The chunks around a chunk that its carvers can touch.
#[derive(Clone, Copy, Default)]
pub struct CarverReach([u64; (SIZE * SIZE) as usize / 64 + 1]);

impl CarverReach {
    fn bit(offset: Vector2<i32>) -> Option<(usize, u64)> {
        let (x, z) = (offset.x + CARVER_RADIUS, offset.y + CARVER_RADIUS);
        if !(0..SIZE).contains(&x) || !(0..SIZE).contains(&z) {
            return None;
        }
        let index = (x * SIZE + z) as usize;
        Some((index / 64, 1 << (index % 64)))
    }

    fn add(&mut self, offset: Vector2<i32>) {
        if let Some((word, bit)) = Self::bit(offset) {
            self.0[word] |= bit;
        }
    }

    #[must_use]
    pub fn contains(&self, offset: Vector2<i32>) -> bool {
        Self::bit(offset).is_some_and(|(word, bit)| self.0[word] & bit != 0)
    }
}

/// Follows the carvers of a chunk to their end. Finds every chunk they carve, and a few more.
pub struct ReachFinder {
    pub carver_chunk_pos: Vector2<i32>,
    pub reach: CarverReach,
}

impl CarverOutput for ReachFinder {
    fn can_reach(&self, _x: f64, _z: f64, _step: i32, _total_steps: i32, _thickness: f32) -> bool {
        true
    }

    fn carve_ellipsoid(
        &mut self,
        x: f64,
        _y: f64,
        z: f64,
        horizontal_radius: f64,
        _vertical_radius: f64,
        _skip_checker: impl Fn(f64, f64, f64, i32) -> bool,
    ) {
        // Data packs can also have negative and huge ones.
        let radius = horizontal_radius.abs() + 1.0;
        let chunks = |center: f64, carver_chunk: i32| {
            let min = floor_to_i32(center - radius) >> 4;
            let max = floor_to_i32(center + radius) >> 4;
            min.max(carver_chunk - CARVER_RADIUS)..=max.min(carver_chunk + CARVER_RADIUS)
        };
        for chunk_x in chunks(x, self.carver_chunk_pos.x) {
            for chunk_z in chunks(z, self.carver_chunk_pos.y) {
                self.reach.add(Vector2::new(
                    chunk_x - self.carver_chunk_pos.x,
                    chunk_z - self.carver_chunk_pos.y,
                ));
            }
        }
    }
}

type Region = [OnceLock<CarverReach>; (REGION_SIZE * REGION_SIZE) as usize];

/// Remembers the reach of carvers. Each chunk needs the one of the 289 chunks around it, and most
/// carvers that start there never touch it.
#[derive(Default)]
pub struct CarverReachCache {
    /// The last used one is at the end.
    regions: Mutex<Vec<(Vector2<i32>, Arc<Region>)>>,
}

impl CarverReachCache {
    /// The regions of the chunks that can have carvers which reach `chunk_pos`.
    pub fn around(&self, chunk_pos: Vector2<i32>) -> CarverReachesAround {
        let min = Vector2::new(
            (chunk_pos.x - CARVER_RADIUS).div_euclid(REGION_SIZE),
            (chunk_pos.y - CARVER_RADIUS).div_euclid(REGION_SIZE),
        );
        let mut regions = self.regions.lock().unwrap_or_else(PoisonError::into_inner);
        let regions = [(0, 0), (0, 1), (1, 0), (1, 1)].map(|(x, z)| {
            let pos = Vector2::new(min.x + x, min.y + z);
            let known = regions.iter().rposition(|(other, _)| *other == pos);
            let entry = known.map_or_else(
                || (pos, Arc::new([const { OnceLock::new() }; _])),
                |index| regions.remove(index),
            );
            let region = entry.1.clone();
            regions.push(entry);
            if regions.len() > MAX_REGIONS {
                regions.remove(0);
            }
            region
        });
        CarverReachesAround { min, regions }
    }

    pub fn clear(&self) {
        *self.regions.lock().unwrap_or_else(PoisonError::into_inner) = Vec::new();
    }
}

pub struct CarverReachesAround {
    min: Vector2<i32>,
    regions: [Arc<Region>; 4],
}

impl CarverReachesAround {
    pub fn get(&self, pos: Vector2<i32>, find: impl FnOnce() -> CarverReach) -> &CarverReach {
        let x = (pos.x - self.min.x * REGION_SIZE) as usize;
        let z = (pos.y - self.min.y * REGION_SIZE) as usize;
        let size = REGION_SIZE as usize;
        self.regions[x / size * 2 + z / size][x % size * size + z % size].get_or_init(find)
    }
}

#[cfg(test)]
mod tests {
    use puffkin_data::dimension::Dimension;

    use super::*;
    use crate::generation::{
        Seed,
        carver::{ChunkCarving, carve_from, mask::CarvingMask},
        generator::{GeneratorInit, VanillaGenerator},
    };

    #[test]
    fn reach_has_every_chunk_that_gets_carved() {
        for dimension in [Dimension::OVERWORLD, Dimension::THE_NETHER] {
            let generator = VanillaGenerator::new(Seed(42), dimension);
            let carvers = generator
                .uniform_carvers
                .expect("biomes share their carvers");
            let starts = (0..).filter_map(|x| {
                let mut finder = ReachFinder {
                    carver_chunk_pos: Vector2::new(x * 7, x),
                    reach: CarverReach::default(),
                };
                carve_from(finder.carver_chunk_pos, carvers, &generator, &mut finder);
                (finder.reach.0 != CarverReach::default().0).then_some(finder)
            });
            // Most chunks have no carver.
            for finder in starts.take(12) {
                let mut carved = 0;
                for dx in -CARVER_RADIUS..=CARVER_RADIUS {
                    for dz in -CARVER_RADIUS..=CARVER_RADIUS {
                        let mut carving = ChunkCarving {
                            chunk_pos: finder.carver_chunk_pos.add_raw(dx, dz),
                            mask: CarvingMask::new(-63, 312),
                        };
                        carve_from(finder.carver_chunk_pos, carvers, &generator, &mut carving);
                        if !carving.mask.is_empty() {
                            carved += 1;
                            assert!(finder.reach.contains(Vector2::new(dx, dz)));
                        }
                    }
                }
                assert!(carved > 0, "from {:?}", finder.carver_chunk_pos);
            }
        }
    }

    #[test]
    fn reach_covers_the_unusual_radii_of_data_packs() {
        let reach = |radius| {
            let mut finder = ReachFinder {
                carver_chunk_pos: Vector2::new(0, 0),
                reach: CarverReach::default(),
            };
            finder.carve_ellipsoid(-1.2, 0.0, -1.2, radius, 1.0, |_, _, _, _| false);
            finder.reach
        };
        assert!(reach(-3.0).contains(Vector2::new(0, 0)));
        assert!(!reach(-3.0).contains(Vector2::new(1, 0)));
        let huge = reach(1.0e9);
        assert!(huge.contains(Vector2::new(-CARVER_RADIUS, CARVER_RADIUS)));
        assert!(huge.contains(Vector2::new(CARVER_RADIUS, -CARVER_RADIUS)));
    }

    #[test]
    fn regions_keep_their_chunks_apart() {
        let cache = CarverReachCache::default();
        let around = cache.around(Vector2::new(-3, 20));
        for x in -11..=5 {
            for z in 12..=28 {
                let reach = around.get(Vector2::new(x, z), || {
                    CarverReach([x as u64, z as u64, 0, 0, 0])
                });
                assert_eq!(reach.0[..2], [x as u64, z as u64]);
            }
        }
        let known = cache.around(Vector2::new(-4, 21));
        let reach = known.get(Vector2::new(-11, 13), CarverReach::default);
        assert_eq!(reach.0[..2], [-11i32 as u64, 13]);
    }
}
