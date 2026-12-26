use super::CarverOutput;

pub struct CarvingMask {
    min_y: i32,
    max_y: i32,
    height: usize,
    mask: Vec<u64>,
}

impl CarvingMask {
    #[must_use]
    pub fn new(min_y: i32, max_y: i32) -> Self {
        let height = ((max_y - min_y) + 1).max(0) as usize;
        let total_bits = 256 * height;
        let num_u64s = total_bits.div_ceil(64);
        Self {
            min_y,
            max_y,
            height,
            mask: vec![0; num_u64s],
        }
    }

    #[must_use]
    pub const fn min_y(&self) -> i32 {
        self.min_y
    }

    #[must_use]
    pub const fn max_y(&self) -> i32 {
        self.max_y
    }

    #[must_use]
    pub const fn height(&self) -> usize {
        self.height
    }

    pub fn set(&mut self, x: usize, y: i32, z: usize) {
        if y < self.min_y || y > self.max_y || x >= 16 || z >= 16 {
            return;
        }
        let index = (y - self.min_y) as usize + ((z + (x << 4)) * self.height);
        let u64_idx = index / 64;
        let bit_in_u64 = index % 64;
        self.mask[u64_idx] |= 1 << bit_in_u64;
    }

    #[must_use]
    pub fn get(&self, x: usize, y: i32, z: usize) -> bool {
        if y < self.min_y || y > self.max_y || x >= 16 || z >= 16 {
            return false;
        }
        let index = (y - self.min_y) as usize + ((z + (x << 4)) * self.height);
        let u64_idx = index / 64;
        let bit_in_u64 = index % 64;
        (self.mask[u64_idx] >> bit_in_u64) & 1 != 0
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.mask.iter().all(|&w| w == 0)
    }
}

impl CarverOutput for CarvingMask {
    fn carve(&mut self, x: usize, y: i32, z: usize) {
        self.set(x, y, z);
    }

    fn min_y(&self) -> i32 {
        self.min_y
    }

    fn max_y(&self) -> i32 {
        self.max_y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carving_mask_keeps_its_columns_apart() {
        let mut mask = CarvingMask::new(-63, 312);
        assert!(mask.is_empty());

        mask.set(0, 312, 0);
        mask.set(1, -63, 2);
        mask.set(0, 313, 0);

        let set: Vec<_> = (0..16)
            .flat_map(|x| (0..16).flat_map(move |z| (-64..320).map(move |y| (x, y, z))))
            .filter(|&(x, y, z)| mask.get(x, y, z))
            .collect();
        assert_eq!(set, vec![(0, 312, 0), (1, -63, 2)]);
    }
}
