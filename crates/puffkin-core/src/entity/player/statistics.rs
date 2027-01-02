use puffkin_data::item::Item;
pub use puffkin_data::statistic::{CustomStatistic, StatisticCategory};
use puffkin_data::{Block, BlockId};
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

/// The name of the item or block that `stat` counts if a data pack added it. Clients do not know
/// it, and its id can change when the server starts.
#[must_use]
pub fn added_name(category: i32, stat: i32) -> Option<&'static str> {
    let id = u16::try_from(stat).ok()?;
    if category == StatisticCategory::Mined as i32 {
        let block = Block::from_id(BlockId::from_raw(id)?);
        return block.custom.is_some().then_some(block.name);
    }
    if !ITEM_CATEGORIES
        .iter()
        .any(|items| *items as i32 == category)
    {
        return None;
    }
    let item = Item::from_id(id)?;
    item.custom.is_some().then_some(item.registry_key)
}

/// The id of what [`added_name`] names.
fn added_id(category: i32, name: &str) -> Option<i32> {
    if !name.contains(':') {
        return None;
    }
    let id = if category == StatisticCategory::Mined as i32 {
        Block::from_name(name)?.id.as_u16()
    } else {
        Item::from_registry_key(name)?.id
    };
    Some(id.into())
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
            let key = added_name(*category, *stat).map_or_else(
                || format!("{category}:{stat}"),
                |name| format!("{category}:{name}"),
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
                    && let Some(stat) = (stat.parse().ok()).or_else(|| added_id(category, stat))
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
    fn saves_what_packs_add_by_name() {
        let ruby =
            puffkin_data::custom_item::add("statistics:ruby", &Item::EMERALD, Vec::new(), None);
        let ruby = i32::from(ruby.unwrap().id);
        let definition = puffkin_data::custom_block::Definition::of(&Block::STONE);
        let ore = puffkin_data::custom_block::add("statistics:ore", &Item::PAPER, definition);
        let ore = i32::from(ore.unwrap().id.as_u16());
        let mut stats = Statistics::default();
        stats.set(StatisticCategory::Mined, ore, 5);
        stats.set(StatisticCategory::Used, ruby, 4);
        stats.set(StatisticCategory::Used, 1, 2);
        // Another registry, with the number of the ruby.
        stats.set(StatisticCategory::Mined, ruby, 3);

        let mut nbt = NbtCompound::new();
        stats.write_nbt(&mut nbt);
        let saved = nbt.get_compound("Statistics").unwrap().clone();
        let used = StatisticCategory::Used as i32;
        assert_eq!(saved.get_int(&format!("{used}:statistics:ruby")), Some(4));
        let mined = StatisticCategory::Mined as i32;
        assert_eq!(saved.get_int(&format!("{mined}:statistics:ore")), Some(5));

        let mut saved = saved;
        saved.put_int(&format!("{used}:statistics:gone"), 9);
        nbt.put_compound("Statistics", saved);
        let mut read = Statistics::default();
        read.read_nbt(&nbt);
        assert_eq!(read.stats, stats.stats);
    }
}
