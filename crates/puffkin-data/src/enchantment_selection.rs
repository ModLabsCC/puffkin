use puffkin_util::random::RandomImpl;

use crate::{Enchantment, item::Item};

impl Enchantment {
    /// Vanilla `EnchantmentHelper.selectEnchantment`. `enchantability` is the value of the
    /// item's enchantable component.
    pub fn select(
        random: &mut (impl RandomImpl + ?Sized),
        item: &'static Item,
        enchantability: i32,
        cost: i32,
        source: &[&'static Self],
    ) -> Vec<(&'static Self, i32)> {
        let bonus = enchantability / 4 + 1;
        let cost = cost + 1 + random.next_bounded_i32(bonus) + random.next_bounded_i32(bonus);
        let span = (random.next_f32() + random.next_f32() - 1.0) * 0.15;
        let mut cost = ((cost as f32 + cost as f32 * span).round() as i32).max(1);
        let mut available = Self::available_results(cost, item, source);
        let mut results = Vec::new();
        while let Some(result) = Self::pick_weighted(random, &available) {
            results.push(result);
            if random.next_bounded_i32(50) > cost {
                break;
            }
            available.retain(|(enchantment, _)| enchantment.are_compatible(result.0));
            cost /= 2;
        }
        results
    }

    /// Vanilla `EnchantmentHelper.getAvailableEnchantmentResults`.
    fn available_results(
        cost: i32,
        item: &'static Item,
        source: &[&'static Self],
    ) -> Vec<(&'static Self, i32)> {
        source
            .iter()
            .filter(|enchantment| item == &Item::BOOK || enchantment.is_primary_item(item))
            .filter_map(|enchantment| {
                let costs = |level: &i32| {
                    enchantment.min_cost.calculate(*level)..=enchantment.max_cost.calculate(*level)
                };
                (1..=enchantment.max_level)
                    .rev()
                    .find(|level| costs(level).contains(&cost))
                    .map(|level| (*enchantment, level))
            })
            .collect()
    }

    /// Vanilla `WeightedRandom.getRandomItem`. Draws nothing without a choice.
    fn pick_weighted(
        random: &mut (impl RandomImpl + ?Sized),
        available: &[(&'static Self, i32)],
    ) -> Option<(&'static Self, i32)> {
        let total = available
            .iter()
            .map(|(enchantment, _)| enchantment.weight)
            .sum();
        if total <= 0 {
            return None;
        }
        let mut roll = random.next_bounded_i32(total);
        available
            .iter()
            .find(|(enchantment, _)| {
                roll -= enchantment.weight;
                roll < 0
            })
            .copied()
    }
}
