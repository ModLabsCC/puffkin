use puffkin_util::random::RandomSource;

pub struct WeightedEntry<T> {
    pub data: T,
    pub weight: i32,
    rand_weight: f64,
}

impl<T> WeightedEntry<T> {
    #[must_use]
    pub const fn rand_weight(&self) -> f64 {
        self.rand_weight
    }
}

pub struct ShufflingList<T> {
    entries: Vec<WeightedEntry<T>>,
    random: Option<RandomSource>,
}

impl<T> Default for ShufflingList<T> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            random: None,
        }
    }
}

impl<T> ShufflingList<T> {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, data: T, weight: i32) {
        self.entries.push(WeightedEntry {
            data,
            weight,
            rand_weight: 0.0,
        });
    }

    /// Vanilla gives every list its own random source, which `source` creates the first time.
    pub fn shuffle(&mut self, source: impl FnOnce() -> RandomSource) {
        let random = self.random.get_or_insert_with(source);
        for entry in &mut self.entries {
            let sample = random.next_f32();
            // Java computes `1.0F / weight` in float before widening, so the float division stays.
            entry.rand_weight = -f64::from(sample).powf(f64::from(1.0f32 / entry.weight as f32));
        }
        self.entries
            .sort_by(|a, b| a.rand_weight.total_cmp(&b.rand_weight));
    }

    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.entries.iter().map(|entry| &entry.data)
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.entries.iter_mut().map(|entry| &mut entry.data)
    }

    #[must_use]
    pub fn entries(&self) -> &[WeightedEntry<T>] {
        &self.entries
    }

    #[must_use]
    pub const fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heavier_weights_sort_first() {
        let mut list = ShufflingList::new();
        list.add("light", 1);
        list.add("heavy", i32::MAX);
        for _ in 0..50 {
            list.shuffle(|| RandomSource::from_seed(7));
            assert_eq!(list.iter().next(), Some(&"heavy"));
        }
    }

    #[test]
    fn weight_one_stays_within_minus_one_to_zero() {
        let mut list = ShufflingList::new();
        for index in 0..32 {
            list.add(index, 1);
        }
        list.shuffle(|| RandomSource::from_seed(11));
        for entry in list.entries() {
            assert!(entry.rand_weight() > -1.0 && entry.rand_weight() <= 0.0);
        }
    }

    #[test]
    fn equal_random_weights_keep_insertion_order() {
        let mut list = ShufflingList::new();
        // Weight 0 turns every number into the same random weight.
        for index in 0..8 {
            list.add(index, 0);
        }
        list.shuffle(RandomSource::default);
        assert_eq!(
            list.iter().copied().collect::<Vec<_>>(),
            (0..8).collect::<Vec<_>>()
        );
    }
}
