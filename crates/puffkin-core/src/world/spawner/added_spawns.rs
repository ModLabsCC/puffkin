//! Where the mobs that packs add appear by themselves, next to those of the biomes.

use std::sync::Arc;

use arc_swap::ArcSwapOption;
use puffkin_data::biome::{Biome, Spawner};
use puffkin_data::entity::{EntityType, MobCategory};
use puffkin_data::tag::Taggable;
use puffkin_data::{custom_biome, custom_mob, loaded_tags};
use rustc_hash::FxHashMap;
use tracing::warn;

use crate::world::environment::EnvironmentAttributes;

/// The biomes, tags and mobs that something is for.
pub(super) type Version = [u64; 3];

pub(super) fn version() -> Version {
    [
        custom_biome::version(),
        loaded_tags::version(),
        custom_mob::with_spawns() as u64,
    ]
}

struct AddedSpawns {
    version: Version,
    /// All spawns of a category in a biome with added ones, by their IDs.
    spawners: FxHashMap<(u8, usize), &'static [Spawner]>,
}

static ADDED_SPAWNS: ArcSwapOption<AddedSpawns> = ArcSwapOption::const_empty();

/// The spawns of `category` in `biome`, if packs add any there.
pub(in crate::world) fn with_added(
    category: &MobCategory,
    biome: &Biome,
) -> Option<&'static [Spawner]> {
    if custom_mob::with_spawns() == 0 {
        return None;
    }
    let version = version();
    let loaded = ADDED_SPAWNS.load();
    let current = loaded.as_ref().filter(|added| added.version == version);
    let current = current.cloned().unwrap_or_else(|| {
        let added = Arc::new(AddedSpawns {
            version,
            spawners: spawners(&custom_mob::all(), Biome::all()),
        });
        ADDED_SPAWNS.store(Some(Arc::clone(&added)));
        added
    });
    current.spawners.get(&(biome.id, category.id)).copied()
}

fn spawners(
    mobs: &[&'static EntityType],
    biomes: impl Iterator<Item = &'static Biome>,
) -> FxHashMap<(u8, usize), &'static [Spawner]> {
    let mut added: FxHashMap<_, Vec<Spawner>> = FxHashMap::default();
    let spawns = || {
        let with_mob = |mob: &&'static EntityType| {
            let definition = &mob.custom?.definition;
            Some((*mob, &definition.spawns))
        };
        let of_mobs = mobs.iter().filter_map(with_mob);
        of_mobs.flat_map(|(mob, spawns)| spawns.iter().map(move |spawn| (mob, spawn)))
    };
    for biome in biomes {
        let name = biome.full_name();
        for (mob, spawn) in spawns() {
            let is_here = |wanted: &str| {
                let tag = wanted.strip_prefix('#');
                tag.map_or_else(
                    || wanted == name,
                    |tag| biome.is_tagged_with(tag) == Some(true),
                )
            };
            if spawn.biomes.iter().any(|wanted| is_here(wanted)) {
                let category = mob.category;
                let of_biome =
                    || EnvironmentAttributes::spawners_of_biome(category, biome).to_vec();
                let spawners = added
                    .entry((biome.id, category.id))
                    .or_insert_with(of_biome);
                spawners.push(Spawner {
                    r#type: mob.name(),
                    min_count: spawn.min_count,
                    max_count: spawn.max_count,
                    weight: spawn.weight,
                });
            }
        }
    }
    for (mob, spawn) in spawns() {
        for name in &spawn.biomes {
            let exists = name.strip_prefix('#').map_or_else(
                || Biome::from_name(name).is_some(),
                |tag| Biome::THE_VOID.is_tagged_with(tag).is_some(),
            );
            if !exists {
                warn!(
                    "Mob {} can't appear in {name}, which doesn't exist",
                    mob.name()
                );
            }
        }
    }
    let leak = |(key, spawners): (_, Vec<Spawner>)| (key, &*spawners.leak());
    added.into_iter().map(leak).collect()
}

#[cfg(test)]
mod tests {
    use puffkin_data::custom_mob::{Definition, Spawn};

    use super::*;

    #[test]
    fn a_mob_appears_next_to_those_of_the_biome() {
        let spawn = |biomes: &[&str], weight| Spawn {
            biomes: biomes.iter().map(|name| (*name).into()).collect(),
            weight,
            min_count: 1,
            max_count: 3,
        };
        let definition = Definition {
            spawns: vec![
                spawn(&["minecraft:desert", "#minecraft:is_forest"], 50),
                spawn(&["minecraft:desert"], 7),
                spawn(&["missing:biome", "#missing:tag"], 9),
            ],
            ..Definition::of(&EntityType::ZOMBIE)
        };
        let golem = custom_mob::add("appears:golem", definition).unwrap();
        let spawners = spawners(&[golem], Biome::all());
        let monster = MobCategory::MONSTER.id;
        assert!(spawners.keys().all(|(_, category)| *category == monster));
        let weights = |biome: &Biome| {
            let all = spawners.get(&(biome.id, monster))?;
            let (own, added) = all.split_at(biome.spawners.monster.len());
            let same = own.iter().zip(biome.spawners.monster);
            assert!(
                same.clone()
                    .all(|(own, of_biome)| own.r#type == of_biome.r#type)
            );
            assert!(
                added
                    .iter()
                    .all(|spawner| spawner.r#type == "appears:golem")
            );
            Some(
                added
                    .iter()
                    .map(|spawner| spawner.weight)
                    .collect::<Vec<_>>(),
            )
        };
        assert_eq!(weights(&Biome::DESERT), Some(vec![50, 7]));
        assert_eq!(weights(&Biome::FOREST), Some(vec![50]));
        assert_eq!(weights(&Biome::PLAINS), None);
    }
}
