use puffkin_data::item::Item;
pub use puffkin_data::statistic::{CustomStatistic, StatisticCategory};
use puffkin_nbt::compound::NbtCompound;
use puffkin_nbt::tag::NbtTag;
use rustc_hash::FxHashMap;

#[derive(Default)]
pub struct Statistics {
    /// (Category ID, Statistic ID) -> Value
    pub stats: FxHashMap<(i32, i32), i32>,
}

const ITEM_CATEGORIES: [StatisticCategory; 5] = [
    StatisticCategory::Crafted,
    StatisticCategory::Used,
    StatisticCategory::Broken,
    StatisticCategory::PickedUp,
    StatisticCategory::Dropped,
];

/// The item that `stat` counts if a data pack added it. Clients do not know it, and its id can
/// change when the server starts.
#[must_use]
pub fn custom_item(category: i32, stat: i32) -> Option<&'static Item> {
    if !ITEM_CATEGORIES
        .iter()
        .any(|items| *items as i32 == category)
    {
        return None;
    }
    let item = Item::from_id(u16::try_from(stat).ok()?)?;
    item.custom.is_some().then_some(item)
}

impl Statistics {
    pub fn increment(&mut self, category: StatisticCategory, stat: i32, amount: i32) {
        let entry = self.stats.entry((category as i32, stat)).or_insert(0);
        *entry = entry.saturating_add(amount);
    }

    pub fn increment_custom(&mut self, stat: CustomStatistic, amount: i32) {
        self.increment(StatisticCategory::Custom, stat as i32, amount);
    }

    pub fn set(&mut self, category: StatisticCategory, stat: i32, value: i32) {
        self.stats.insert((category as i32, stat), value);
    }

    #[must_use]
    pub fn get(&self, category: StatisticCategory, stat: i32) -> i32 {
        *self.stats.get(&(category as i32, stat)).unwrap_or(&0)
    }

    pub fn write_nbt(&self, nbt: &mut NbtCompound) {
        let mut stats_compound = NbtCompound::new();
        for ((category, stat), value) in &self.stats {
            let key = custom_item(*category, *stat).map_or_else(
                || format!("{category}:{stat}"),
                |item| format!("{category}:{}", item.registry_key),
            );
            stats_compound.put_int(&key, *value);
        }
        nbt.put_compound("Statistics", stats_compound);
    }

    pub fn read_nbt(&mut self, nbt: &NbtCompound) {
        if let Some(stats_compound) = nbt.get_compound("Statistics") {
            for (key, tag) in &stats_compound.child_tags {
                if let (NbtTag::Int(value), Some((category, stat))) = (tag, key.split_once(':'))
                    && let Ok(category) = category.parse::<i32>()
                    && let Some(stat) = stat.parse::<i32>().ok().or_else(|| {
                        let item = stat
                            .contains(':')
                            .then(|| Item::from_registry_key(stat))??;
                        Some(i32::from(item.id))
                    })
                {
                    self.stats.insert((category, stat), *value);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_custom_items_by_name() {
        let ruby =
            puffkin_data::custom_item::add("statistics:ruby", &Item::EMERALD, Vec::new(), None);
        let ruby = i32::from(ruby.unwrap().id);
        let mut stats = Statistics::default();
        stats.set(StatisticCategory::Used, ruby, 4);
        stats.set(StatisticCategory::Used, 1, 2);
        // Another registry, with the number of the ruby.
        stats.set(StatisticCategory::Mined, ruby, 3);

        let mut nbt = NbtCompound::new();
        stats.write_nbt(&mut nbt);
        let saved = nbt.get_compound("Statistics").unwrap().clone();
        let used = StatisticCategory::Used as i32;
        assert_eq!(saved.get_int(&format!("{used}:statistics:ruby")), Some(4));

        let mut saved = saved;
        saved.put_int(&format!("{used}:statistics:gone"), 9);
        nbt.put_compound("Statistics", saved);
        let mut read = Statistics::default();
        read.read_nbt(&nbt);
        assert_eq!(read.stats, stats.stats);
    }
}
