use std::borrow::Borrow;
use std::sync::Arc;

use puffkin_data::entity::{EntityType, MobCategory};
use puffkin_data::tag::{self, Tag, Taggable};
use puffkin_util::math::boundingbox::BoundingBox;
use puffkin_util::math::vector3::Vector3;

use crate::entity::player::Player;
use crate::entity::{Entity, EntityBase};
use crate::world::{World, tick_graph};

/// Which entity types a target or threat search accepts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetMatch {
    /// Every type. The goal's predicate does the filtering.
    Any,
    Type(&'static EntityType),
    AnyOf(&'static [&'static EntityType]),
    Tag(&'static Tag),
    /// Every type outside the tag. e.g. Wither: `wither_friends`.
    AllExcept(&'static Tag),
    /// Vanilla `Enemy`: every monster but the undead mounts and the sulfur cube.
    Enemy,
    /// Vanilla `Monster.class`: an [`Self::Enemy`] that is not a slime, ghast, phantom,
    /// shulker, hoglin or the dragon.
    Monster,
    /// Vanilla `Mob.class`: every mob, never a player.
    Mob,
}

/// Monster category, but not vanilla `Enemy`.
const NOT_ENEMY: &[&EntityType] = &[
    &EntityType::CAMEL_HUSK,
    &EntityType::ZOMBIE_HORSE,
    &EntityType::ZOMBIE_NAUTILUS,
    &EntityType::SULFUR_CUBE,
];

/// Vanilla `Enemy` outside the `Monster` class.
const ENEMY_NOT_MONSTER: &[&EntityType] = &[
    &EntityType::ENDER_DRAGON,
    &EntityType::GHAST,
    &EntityType::HOGLIN,
    &EntityType::MAGMA_CUBE,
    &EntityType::PHANTOM,
    &EntityType::SHULKER,
    &EntityType::SLIME,
];

fn is_enemy(entity_type: &EntityType) -> bool {
    entity_type.category == &MobCategory::MONSTER && !NOT_ENEMY.contains(&entity_type)
}

impl TargetMatch {
    #[must_use]
    pub fn matches(self, entity_type: &EntityType) -> bool {
        match self {
            Self::Any => true,
            Self::Type(t) => t == entity_type,
            Self::AnyOf(types) => types.contains(&entity_type),
            Self::Tag(tag) => entity_type.has_tag(tag),
            Self::AllExcept(tag) => !entity_type.has_tag(tag),
            Self::Enemy => is_enemy(entity_type),
            Self::Monster => is_enemy(entity_type) && !ENEMY_NOT_MONSTER.contains(&entity_type),
            Self::Mob => entity_type.mob,
        }
    }

    /// Only players can match -> the search can use the player list.
    #[must_use]
    pub fn is_player(self) -> bool {
        matches!(self, Self::Type(t) if t == &EntityType::PLAYER)
    }

    /// Nearest matching entity in `area` that passes `accept`, which must not change anything:
    /// nobody asks it about the entities behind the nearest one.
    /// Players live in their own list, so it is searched whenever they can match.
    pub fn find_nearest(
        self,
        world: &World,
        area: &SearchArea,
        accept: impl Fn(&dyn EntityBase) -> bool,
    ) -> Option<Arc<dyn EntityBase>> {
        let player = if !self.matches(&EntityType::PLAYER) {
            None
        } else if area.players_anywhere {
            let players = world.players.load();
            area.nearest(players.iter(), |player: &Player| accept(player))
                .map(|(distance, player)| (distance, player.clone()))
                .inspect(|(_, player)| tick_graph::check_reached(player.entity_id()))
        } else {
            area.nearest(world.get_players_at_box(&area.area), |player: &Player| {
                accept(player)
            })
        };
        let player = player.map(|(distance, player)| (distance, player as Arc<dyn EntityBase>));
        if self.is_player() {
            return player.map(|(_, player)| player);
        }
        let entity = area.nearest(
            world.get_entities_of_type_at_box(&area.area, |entity_type| self.matches(entity_type)),
            |entity: &dyn EntityBase| accept(entity),
        );
        match (player, entity) {
            (Some((to_player, player)), Some((to_entity, entity))) => {
                Some(if to_player <= to_entity {
                    player
                } else {
                    entity
                })
            }
            (player, entity) => player.or(entity).map(|(_, nearest)| nearest),
        }
    }
}

/// Vanilla's candidate box before the targeting test.
#[derive(Clone, Copy)]
pub struct SearchArea {
    /// The nearest candidate to this point wins.
    pub origin: Vector3<f64>,
    pub area: BoundingBox,
    /// Vanilla `getNearestPlayer` has no box: only the targeting test limits players.
    pub players_anywhere: bool,
}

impl SearchArea {
    /// The mob's box grown by `horizontal` and `vertical`, ranked from its eyes.
    #[must_use]
    pub fn from_eyes(entity: &Entity, horizontal: f64, vertical: f64) -> Self {
        let mut area = Self::from_feet(entity, horizontal, vertical);
        area.origin.y += f64::from(entity.entity_dimension.load().eye_height);
        area
    }

    /// The mob's box grown by `horizontal` and `vertical`, ranked from its feet.
    #[must_use]
    pub fn from_feet(entity: &Entity, horizontal: f64, vertical: f64) -> Self {
        Self {
            origin: entity.pos.load(),
            area: entity
                .bounding_box
                .load()
                .expand(horizontal, vertical, horizontal),
            players_anywhere: false,
        }
    }

    /// Players are not limited by the box, vanilla `getNearestPlayer`.
    #[must_use]
    pub const fn players_anywhere(mut self) -> Self {
        self.players_anywhere = true;
        self
    }

    /// The nearest of `candidates` that passes `accept`, and its squared distance. The near ones
    /// are asked first, because the answer often takes a ray through the blocks.
    fn nearest<E: EntityBase + ?Sized, T: Borrow<Arc<E>>>(
        &self,
        candidates: impl IntoIterator<Item = T>,
        accept: impl Fn(&E) -> bool,
    ) -> Option<(f64, T)> {
        let mut candidates: Vec<_> = candidates
            .into_iter()
            .map(|candidate| {
                let pos = candidate.borrow().get_entity().pos.load();
                (pos.squared_distance_to_vec(&self.origin), candidate)
            })
            .collect();
        // Stable, so ties go to the first in list order like vanilla.
        candidates.sort_by(|(a, _), (b, _)| a.total_cmp(b));
        candidates
            .into_iter()
            .find(|(_, candidate)| accept(candidate.borrow()))
    }

    #[must_use]
    pub fn holds(&self, candidate: &dyn EntityBase) -> bool {
        candidate
            .get_entity()
            .bounding_box
            .load()
            .intersects(&self.area)
    }
}

/// Mob families vanilla goals refer to by class. A tag is used only where it has
/// exactly the class's members: `skeletons` adds the skeleton horse, `zombies` adds horses and zoglin.
impl TargetMatch {
    pub const NOBODY: Self = Self::AnyOf(&[]);
    pub const UNDEAD: Self = Self::Tag(&tag::EntityType::MINECRAFT_UNDEAD);
    /// `AbstractIllager`.
    pub const ILLAGER: Self = Self::Tag(&tag::EntityType::MINECRAFT_ILLAGER);
    pub const CAT_LIKE: Self = Self::AnyOf(&[&EntityType::CAT, &EntityType::OCELOT]);
    /// `AbstractSchoolingFish`: the ones that swim in schools.
    pub const FISH: Self = Self::AnyOf(&[
        &EntityType::COD,
        &EntityType::SALMON,
        &EntityType::TROPICAL_FISH,
    ]);
    pub const GUARDIAN_LIKE: Self =
        Self::AnyOf(&[&EntityType::GUARDIAN, &EntityType::ELDER_GUARDIAN]);
    pub const SQUID_LIKE: Self = Self::AnyOf(&[&EntityType::SQUID, &EntityType::GLOW_SQUID]);
    /// `AbstractVillager`.
    pub const VILLAGER_LIKE: Self =
        Self::AnyOf(&[&EntityType::VILLAGER, &EntityType::WANDERING_TRADER]);
    /// `Zombie`.
    pub const ZOMBIE_LIKE: Self = Self::AnyOf(&[
        &EntityType::ZOMBIE,
        &EntityType::HUSK,
        &EntityType::DROWNED,
        &EntityType::ZOMBIE_VILLAGER,
        &EntityType::ZOMBIFIED_PIGLIN,
        &EntityType::FROSTBITE,
    ]);
    /// `AbstractSkeleton`.
    pub const SKELETON_LIKE: Self = Self::AnyOf(&[
        &EntityType::SKELETON,
        &EntityType::STRAY,
        &EntityType::WITHER_SKELETON,
        &EntityType::BOGGED,
        &EntityType::PARCHED,
    ]);
    /// `AbstractPiglin`.
    pub const PIGLIN_LIKE: Self = Self::AnyOf(&[&EntityType::PIGLIN, &EntityType::PIGLIN_BRUTE]);
    /// A piglin's nemesis: wither skeleton or wither, whichever is closest.
    pub const WITHER_LIKE: Self = Self::AnyOf(&[&EntityType::WITHER_SKELETON, &EntityType::WITHER]);
    /// `Llama`.
    pub const LLAMA_LIKE: Self = Self::AnyOf(&[&EntityType::LLAMA, &EntityType::TRADER_LLAMA]);
    /// `AbstractHorse`.
    pub const ABSTRACT_HORSE: Self = Self::AnyOf(&[
        &EntityType::HORSE,
        &EntityType::DONKEY,
        &EntityType::MULE,
        &EntityType::SKELETON_HORSE,
        &EntityType::ZOMBIE_HORSE,
        &EntityType::CAMEL,
        &EntityType::CAMEL_HUSK,
        &EntityType::LLAMA,
        &EntityType::TRADER_LLAMA,
    ]);
}

impl From<&'static EntityType> for TargetMatch {
    fn from(entity_type: &'static EntityType) -> Self {
        Self::Type(entity_type)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::interaction::InteractionEntity;
    use crate::test_support::world;
    use rand::{RngExt, SeedableRng, rngs::StdRng};

    /// Few places for many entities, so that most distances occur more than once.
    #[tokio::test]
    async fn the_nearest_accepted_entity_wins_and_ties_go_to_the_first()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let world = world(&folder);
        let mut random = StdRng::seed_from_u64(7);
        let area = SearchArea {
            origin: Vector3::new(0.0, 64.0, 0.0),
            area: BoundingBox::new(Vector3::new(-9.0, 60.0, -9.0), Vector3::new(9.0, 70.0, 9.0)),
            players_anywhere: false,
        };
        for _ in 0..50 {
            let entities: Vec<Arc<dyn EntityBase>> = (0..20)
                .map(|_| {
                    let [x, z] = [0, 1].map(|_| f64::from(random.random_range(-2..=2)));
                    InteractionEntity::new(Entity::new(
                        world.clone(),
                        Vector3::new(x, 64.0, z),
                        &EntityType::INTERACTION,
                    )) as Arc<dyn EntityBase>
                })
                .collect();
            let accepted: Vec<i32> = entities
                .iter()
                .map(|entity| entity.get_entity().entity_id)
                .filter(|_| random.random_bool(0.3))
                .collect();
            let accepts =
                |entity: &dyn EntityBase| accepted.contains(&entity.get_entity().entity_id);
            let distance = |entity: &Arc<dyn EntityBase>| {
                let pos = entity.get_entity().pos.load();
                pos.squared_distance_to_vec(&area.origin)
            };
            let expected = entities
                .iter()
                .filter(|entity| accepts(entity.as_ref()))
                .min_by(|a, b| distance(a).total_cmp(&distance(b)))
                .map(|entity| entity.get_entity().entity_id);
            world.entities.store(Arc::new(entities.clone()));
            let found = TargetMatch::Any.find_nearest(&world, &area, accepts);
            assert_eq!(found.map(|entity| entity.get_entity().entity_id), expected);
        }
        world.level.shutdown().await;
        Ok(())
    }
}
