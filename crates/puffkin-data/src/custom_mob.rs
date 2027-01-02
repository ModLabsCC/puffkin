//! Mobs that data packs add.
//!
//! Each one is a mob of the game with its own name, attributes and sounds. Its [`EntityType`] has
//! the id of that mob and is equal to it, so that it works the same and clients can show it. Saves,
//! commands, loot and tags tell the two apart by [`EntityType::full_name`].

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{PoisonError, RwLock};

use crate::attributes::Attributes;
use crate::entity_type::EntityType;

/// Worlds keep the types of their mobs, so they stay until the server stops.
static MOBS: RwLock<Vec<&'static EntityType>> = RwLock::new(Vec::new());

static WITH_SPAWNS: AtomicUsize = AtomicUsize::new(0);

/// What sets an added mob apart from those of the game.
#[derive(Debug)]
pub struct CustomMob {
    /// With its namespace.
    pub name: &'static str,
    /// The mob of the game that it works like.
    pub base: &'static EntityType,
    /// What stands for it in tags. Those of the game have their [`EntityType::id`] there.
    pub tag_id: u16,
    pub definition: Definition,
}

/// What a pack says about a mob. Everything that is `None` or empty is as in the base.
#[derive(Clone, Debug, PartialEq)]
pub struct Definition {
    pub base: &'static EntityType,
    /// Only those that the base has.
    pub attributes: Vec<(Attributes, f64)>,
    pub experience: Option<u32>,
    pub sounds: Sounds,
    pub spawns: Vec<Spawn>,
    /// Without one, Java players see the base.
    pub java_look: Option<JavaLook>,
    /// Without one, Bedrock players see the base.
    pub bedrock_look: Option<BedrockLook>,
}

impl Definition {
    #[must_use]
    pub fn of(base: &'static EntityType) -> Self {
        Self {
            base,
            attributes: Vec::new(),
            experience: None,
            sounds: Sounds::default(),
            spawns: Vec::new(),
            java_look: None,
            bedrock_look: None,
        }
    }
}

/// How Java players see a mob: models of a resource pack in item displays.
#[derive(Clone, Debug, PartialEq)]
pub struct JavaLook {
    pub scale: f32,
    /// The first one is the body.
    pub parts: Vec<Part>,
}

/// A model, drawn where it is in the mob: 16 pixels are a block, and its feet are at `[8, 0, 8]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// The full name of the item model.
    pub model: Box<str>,
    /// The point that it turns around.
    pub pivot: [f32; 3],
    /// It turns with the body without one.
    pub movement: Option<Movement>,
}

/// What moves a [`Part`] by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Movement {
    /// It looks where the head of the base does.
    Head,
    /// It swings like a leg.
    Walk,
    /// It swings like the other leg.
    WalkOpposite,
}

/// How Bedrock players see a mob, who don't get the resource pack of Java.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BedrockLook {
    /// What their resource pack needs for it, by the path in there.
    pub files: BTreeMap<Box<str>, Box<[u8]>>,
}

/// The full names of sounds, of the game or of a resource pack.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sounds {
    pub ambient: Option<Box<str>>,
    pub hurt: Option<Box<str>>,
    pub death: Option<Box<str>>,
}

/// Where a mob appears by itself, next to those of the biome.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spawn {
    /// The full names of biomes, and those of tags with a `#`.
    pub biomes: Vec<Box<str>>,
    pub weight: i32,
    pub min_count: i32,
    pub max_count: i32,
}

/// Adds the mob `name` for as long as the server runs. Adding the same one again changes nothing.
///
/// # Errors
/// There is another one with this name, or there is no room for it.
pub fn add(name: &str, definition: Definition) -> Result<&'static EntityType, String> {
    let mut mobs = MOBS.write().unwrap_or_else(PoisonError::into_inner);
    if let Some(known) = find(&mobs, name) {
        let is_same = known.custom.is_some_and(|mob| mob.definition == definition);
        return is_same
            .then_some(known)
            .ok_or_else(|| "it changed, which takes a restart of the server".to_owned());
    }
    let tag_id = EntityType::ALL.len() + mobs.len();
    let tag_id = u16::try_from(tag_id).map_err(|_| "there are too many mobs".to_owned())?;

    let base = definition.base;
    let appears = !definition.spawns.is_empty();
    let mut attributes = base.attributes.to_vec();
    for (attribute, value) in &mut attributes {
        let own = definition
            .attributes
            .iter()
            .find(|(own, _)| own == attribute);
        *value = own.map_or(*value, |(_, own)| *own);
    }
    let scale = attributes.iter().find(|(own, _)| *own == Attributes::SCALE);
    let scale = scale.map_or(1.0, |(_, scale)| *scale as f32);
    let mob: &EntityType = Box::leak(Box::new(EntityType {
        attributes: attributes.leak(),
        spawn_dimensions_scale: base.spawn_dimensions_scale * scale,
        experience_reward: definition.experience.unwrap_or(base.experience_reward),
        custom: Some(Box::leak(Box::new(CustomMob {
            name: Box::leak(name.into()),
            base,
            tag_id,
            definition,
        }))),
        ..base.clone()
    }));
    mobs.push(mob);
    WITH_SPAWNS.fetch_add(appears.into(), Ordering::Release);
    Ok(mob)
}

fn find(mobs: &[&'static EntityType], name: &str) -> Option<&'static EntityType> {
    let has_name = |mob: &&EntityType| mob.custom.is_some_and(|mob| mob.name == name);
    mobs.iter().copied().find(has_name)
}

/// Whether there are any.
#[must_use]
pub fn exist() -> bool {
    !MOBS
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .is_empty()
}

/// How many of them appear by themselves.
#[inline]
#[must_use]
pub fn with_spawns() -> usize {
    WITH_SPAWNS.load(Ordering::Acquire)
}

/// The mobs that packs added so far. Others only come after them.
#[must_use]
pub fn all() -> Vec<&'static EntityType> {
    MOBS.read().unwrap_or_else(PoisonError::into_inner).clone()
}

pub(crate) fn by_name(name: &str) -> Option<&'static EntityType> {
    if !name.contains(':') {
        return None;
    }
    find(&MOBS.read().unwrap_or_else(PoisonError::into_inner), name)
}

impl EntityType {
    /// Those of the game and the mobs that packs add.
    pub fn all() -> impl Iterator<Item = &'static Self> {
        Self::ALL.iter().copied().chain(all())
    }

    /// Whether packs can add mobs that work like it.
    #[must_use]
    pub fn can_be_base(&self) -> bool {
        // The fight for the End belongs to the dragon.
        self.mob && self.summonable && self.custom.is_none() && *self != Self::ENDER_DRAGON
    }

    /// The mob of the game that it works like, or itself if it is of the game. Clients know this one.
    #[must_use]
    pub const fn base(&self) -> &Self {
        match self.custom {
            Some(mob) => mob.base,
            None => self,
        }
    }

    /// How Java players see it, if that isn't its base.
    #[must_use]
    pub fn java_look(&self) -> Option<&'static JavaLook> {
        self.custom?.definition.java_look.as_ref()
    }

    /// How Bedrock players see it, if that isn't its base.
    #[must_use]
    pub fn bedrock_look(&self) -> Option<&'static BedrockLook> {
        self.custom?.definition.bedrock_look.as_ref()
    }

    /// The value that the attribute starts with.
    #[must_use]
    pub fn default_attribute(&self, attribute: &Attributes) -> f64 {
        let own = self.attributes.iter().find(|(own, _)| own == attribute);
        own.map_or(attribute.default_value, |(_, value)| *value)
    }

    /// The name, without the namespace if that is `minecraft`.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self.custom {
            Some(mob) => mob.name,
            None => self.resource_name,
        }
    }

    /// The name with its namespace.
    #[must_use]
    pub fn full_name(&self) -> Cow<'static, str> {
        self.custom.map_or_else(
            || Cow::Owned(format!("minecraft:{}", self.resource_name)),
            |mob| Cow::Borrowed(mob.name),
        )
    }

    /// Whether it is this very one. An added mob is equal to its base otherwise.
    #[must_use]
    pub fn is_exactly(&self, other: &Self) -> bool {
        self.tag_id() == other.tag_id()
    }

    /// Whether this is its name or the one of its base. The namespace can be left out for
    /// `minecraft`.
    #[must_use]
    pub fn is_named(&self, name: &str) -> bool {
        self.resource_name == name.strip_prefix("minecraft:").unwrap_or(name)
            || self.custom.is_some_and(|mob| mob.name == name)
    }

    /// What stands for it in tags.
    #[must_use]
    pub const fn tag_id(&self) -> u16 {
        match self.custom {
            Some(mob) => mob.tag_id,
            None => self.id,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mob_works_like_its_base_under_another_name() {
        let definition = Definition {
            attributes: vec![(Attributes::MAX_HEALTH, 60.0)],
            experience: Some(12),
            ..Definition::of(&EntityType::ZOMBIE)
        };
        let golem = add("mobs:golem", definition.clone()).unwrap();
        assert_eq!(golem, &EntityType::ZOMBIE);
        assert_eq!(
            (golem.id, golem.experience_reward),
            (EntityType::ZOMBIE.id, 12)
        );
        assert_eq!(golem.default_attribute(&Attributes::MAX_HEALTH), 60.0);
        for attribute in [Attributes::MOVEMENT_SPEED, Attributes::ATTACK_DAMAGE] {
            let of_base = EntityType::ZOMBIE.default_attribute(&attribute);
            assert_ne!(of_base, attribute.default_value);
            assert_eq!(golem.default_attribute(&attribute), of_base);
        }

        assert!(golem.is_exactly(EntityType::from_name("mobs:golem").unwrap()));
        assert!(!golem.is_exactly(&EntityType::ZOMBIE));
        assert!(golem.is_exactly(add("mobs:golem", definition).unwrap()));
        assert!(EntityType::all().any(|other| other.is_exactly(golem)));
        assert_eq!(golem.full_name(), "mobs:golem");
        assert_eq!(EntityType::ZOMBIE.full_name(), "minecraft:zombie");
        for name in ["mobs:golem", "zombie", "minecraft:zombie"] {
            assert!(golem.is_named(name), "{name}");
        }
        for name in ["golem", "mobs:zombie", "minecraft:husk"] {
            assert!(!golem.is_named(name), "{name}");
        }
        assert!(!EntityType::ZOMBIE.is_named("mobs:golem"));
    }

    #[test]
    fn a_mob_only_changes_with_a_restart() {
        add("mobs:changes", Definition::of(&EntityType::COW)).unwrap();
        let error = add("mobs:changes", Definition::of(&EntityType::PIG)).unwrap_err();
        assert!(error.contains("restart"), "{error}");
        let kept = EntityType::from_name("mobs:changes").unwrap();
        assert_eq!(kept, &EntityType::COW);
    }
}
