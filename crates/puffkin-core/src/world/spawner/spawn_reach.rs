use std::sync::Arc;

use arc_swap::ArcSwapOption;
use puffkin_data::biome::{Biome, Spawner};
use puffkin_data::custom_biome;
use puffkin_data::entity::MobCategory;
use puffkin_data::structures::{Structure, StructureKeys};

use super::natural_spawner::spawned_type;
use crate::world::environment::EnvironmentAttributes;

const CATEGORIES: usize = MobCategory::SPAWNING_CATEGORIES.len();

/// Limits that hold for every spawner of a category. An attempt to spawn mobs that can't get close
/// enough to a player needs no further look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct SpawnReach {
    /// How far mobs can be from the nearest player.
    pub(super) player_distance: f64,
    /// How far a group can get from its first position along x and z.
    pub(super) drift: f64,
}

pub(super) struct SpawnReaches {
    /// The [`custom_biome::version`] that they are for.
    version: u64,
    /// By the ID of the category.
    categories: [SpawnReach; CATEGORIES],
}

static SPAWN_REACHES: ArcSwapOption<SpawnReaches> = ArcSwapOption::const_empty();

impl SpawnReaches {
    /// The limits with the biomes that are loaded now.
    pub(super) fn current() -> Arc<Self> {
        let version = custom_biome::version();
        if let Some(reaches) = &*SPAWN_REACHES.load()
            && reaches.version == version
        {
            return Arc::clone(reaches);
        }
        let reaches = Arc::new(Self {
            version,
            categories: Self::of(Biome::all()),
        });
        SPAWN_REACHES.store(Some(Arc::clone(&reaches)));
        reaches
    }

    pub(super) const fn get(&self, category: &MobCategory) -> SpawnReach {
        self.categories[category.id]
    }

    fn of(biomes: impl Iterator<Item = &'static Biome>) -> [SpawnReach; CATEGORIES] {
        let mut reaches = [SpawnReach::NONE; CATEGORIES];
        let mut add = |category: &MobCategory, spawners: &[Spawner]| {
            for spawner in spawners {
                reaches[category.id].add(spawner);
            }
        };
        for biome in biomes {
            for category in MobCategory::SPAWNING_CATEGORIES {
                let spawners = EnvironmentAttributes::get_natural_mob_spawners(category, biome);
                add(category, spawners);
            }
        }
        let structures = StructureKeys::all_names().iter();
        for structure in structures.filter_map(|name| StructureKeys::from_name(name)) {
            for spawns in Structure::get(&structure).spawn_overrides {
                add(spawns.category, spawns.spawns);
            }
        }
        reaches
    }
}

impl SpawnReach {
    /// A group tries up to 4 places until it knows its mob.
    const NONE: Self = Self {
        player_distance: 0.0,
        drift: Self::drift(4),
    };

    /// Each place is up to 5 blocks away from the one before.
    const fn drift(places: i32) -> f64 {
        (places * 5) as f64
    }

    fn add(&mut self, spawner: &Spawner) {
        let Some(entity_type) = spawned_type(spawner) else {
            return;
        };
        let player_distance = if entity_type.can_spawn_far_from_player {
            f64::INFINITY
        } else {
            f64::from(entity_type.category.despawn_distance)
        };
        self.player_distance = self.player_distance.max(player_distance);
        self.drift = self.drift.max(Self::drift(spawner.max_count));
    }
}

#[cfg(test)]
mod tests {
    use puffkin_data::biome::SpawnGroups;

    use super::*;

    #[test]
    fn added_biomes_can_widen_the_reach() {
        let built_in = || (0..=u8::MAX).filter_map(Biome::built_in);
        let reach = SpawnReaches::of(built_in())[MobCategory::AMBIENT.id];
        // Bats come in groups of 8 and despawn 128 blocks away.
        assert_eq!(
            reach,
            SpawnReach {
                player_distance: 128.0,
                drift: 40.0
            }
        );

        let cows: &[Spawner] = &[Spawner {
            r#type: "minecraft:cow",
            min_count: 1,
            max_count: 20,
            weight: 1,
        }];
        let biome: &Biome = Box::leak(Box::new(Biome {
            spawners: SpawnGroups {
                ambient: cows,
                ..Biome::THE_VOID.spawners
            },
            ..Biome::THE_VOID
        }));
        let biomes = built_in().chain(std::iter::once(biome));
        assert_eq!(
            SpawnReaches::of(biomes)[MobCategory::AMBIENT.id],
            SpawnReach {
                player_distance: f64::INFINITY,
                drift: 100.0
            }
        );
    }
}
