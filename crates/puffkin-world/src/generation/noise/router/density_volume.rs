use std::cell::RefCell;
use std::ops::{Deref, DerefMut};

pub use puffkin_util::noise::volume::DensityVolume;

const BUFFER_SIZE_INCREMENT: usize = 16;
const MAX_REUSE_SIZE_FACTOR: usize = 2;
const MAX_POOLED_BUFFERS: usize = 1024;

// Bound retained payload, never the scratch space a running generator can request.
const MAX_POOLED_BYTES: usize = 2 * 1024 * 1024;

#[derive(Default)]
struct DensityPool {
    buffers: Vec<Box<[f32]>>,
    bytes: usize,
}

impl DensityPool {
    fn take(&mut self, min: usize) -> Option<Box<[f32]>> {
        let values = take_best(&mut self.buffers, min, min * MAX_REUSE_SIZE_FACTOR)?;
        self.bytes -= size_of_val(&*values);
        Some(values)
    }

    fn recycle(&mut self, values: Box<[f32]>) {
        let bytes = size_of_val(&*values);
        if self.buffers.len() < MAX_POOLED_BUFFERS && bytes <= MAX_POOLED_BYTES - self.bytes {
            self.bytes += bytes;
            self.buffers.push(values);
        }
    }
}

thread_local! {
    static DENSITY_BUFFER_POOL: RefCell<DensityPool> = const {
        RefCell::new(DensityPool { buffers: Vec::new(), bytes: 0 })
    };
}

pub(crate) fn clear_density_buffers() {
    DENSITY_BUFFER_POOL.with(|pool| *pool.borrow_mut() = DensityPool::default());
}

fn take_best(
    pool: &mut Vec<Box<[f32]>>,
    min_capacity: usize,
    max_capacity: usize,
) -> Option<Box<[f32]>> {
    let mut best_index = None;
    let mut best_capacity = max_capacity + 1;
    for i in (0..pool.len()).rev() {
        let capacity = pool[i].len();
        if capacity == min_capacity {
            return Some(pool.remove(i));
        }
        if capacity > min_capacity && capacity < best_capacity {
            best_index = Some(i);
            best_capacity = capacity;
        }
    }
    best_index.map(|i| pool.remove(i))
}

pub struct DensityBuffer {
    values: Box<[f32]>,
    len: usize,
}

impl DensityBuffer {
    #[must_use]
    pub fn acquire(volume: &DensityVolume) -> Self {
        Self::with_len(volume.size())
    }

    #[must_use]
    pub fn with_len(len: usize) -> Self {
        let min_capacity = len.next_multiple_of(BUFFER_SIZE_INCREMENT);
        let values = DENSITY_BUFFER_POOL
            .with(|pool| pool.borrow_mut().take(min_capacity))
            .unwrap_or_else(|| vec![0.0; min_capacity].into_boxed_slice());
        Self { values, len }
    }

    #[must_use]
    pub const fn capacity(&self) -> usize {
        self.values.len()
    }
}

impl Deref for DensityBuffer {
    type Target = [f32];

    #[inline]
    fn deref(&self) -> &[f32] {
        &self.values[..self.len]
    }
}

impl DerefMut for DensityBuffer {
    #[inline]
    fn deref_mut(&mut self) -> &mut [f32] {
        &mut self.values[..self.len]
    }
}

impl Drop for DensityBuffer {
    fn drop(&mut self) {
        let values = std::mem::take(&mut self.values);
        DENSITY_BUFFER_POOL.with(|pool| pool.borrow_mut().recycle(values));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retained_bytes_count_capacity_and_reset_on_idle() {
        clear_density_buffers();
        let tiny = DensityBuffer::with_len(1);
        let full = DensityBuffer::with_len(MAX_POOLED_BYTES / size_of::<f32>());
        drop(full);
        drop(tiny);
        DENSITY_BUFFER_POOL.with(|pool| {
            assert_eq!(pool.borrow().bytes, MAX_POOLED_BYTES);
            assert_eq!(pool.borrow().buffers.len(), 1);
        });
        let reused = DensityBuffer::with_len(MAX_POOLED_BYTES / size_of::<f32>() - 16);
        assert_eq!(reused.capacity() * size_of::<f32>(), MAX_POOLED_BYTES);
        DENSITY_BUFFER_POOL.with(|pool| assert_eq!(pool.borrow().bytes, 0));
        drop(reused);
        clear_density_buffers();
        DENSITY_BUFFER_POOL.with(|pool| {
            assert_eq!(pool.borrow().buffers.capacity(), 0);
            assert_eq!(pool.borrow().bytes, 0);
        });
    }

    #[test]
    fn oversized_request_is_served_but_never_cached() {
        clear_density_buffers();
        let len = MAX_POOLED_BYTES / size_of::<f32>() + 1;
        let mut buffer = DensityBuffer::with_len(len);
        buffer[len - 1] = 1.0;
        drop(buffer);
        DENSITY_BUFFER_POOL.with(|pool| assert_eq!(pool.borrow().bytes, 0));
    }
}
