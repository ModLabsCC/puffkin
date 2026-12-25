//! Parrot sounds, also for parrots on a shoulder.

use crate::entity::EntityBase;
use puffkin_data::entity::EntityType;
use puffkin_data::sound::Sound;
use puffkin_util::random::RandomSource;

pub const AMBIENT_IMITATION_INTERVAL: i32 = 1000;

pub const IMITATION_VOLUME: f32 = 0.7;

pub fn imitate_nearby(entity: &dyn EntityBase) -> bool {
    let e = entity.get_entity();
    let world = e.world.load();
    let random = world.random();
    if !e.is_alive() || e.is_silent() || random.next_bounded_i32(2) != 0 {
        return false;
    }
    let candidates: Vec<_> = world
        .get_entities_at_box(&e.bounding_box.load().expand(20.0, 20.0, 20.0))
        .into_iter()
        .filter(|m| {
            m.get_mob().is_some()
                && !m.get_entity().is_silent()
                && IMITATIONS
                    .iter()
                    .any(|(kind, _)| *kind == m.get_entity().entity_type)
        })
        .collect();
    let Some(target) = random.choose(&candidates) else {
        return false;
    };
    if let Some((_, sound)) = IMITATIONS
        .iter()
        .find(|(kind, _)| *kind == target.get_entity().entity_type)
    {
        world.play_sound_fine(
            *sound,
            entity.sound_source(),
            &e.pos.load(),
            IMITATION_VOLUME,
            pitch(random),
        );
        return true;
    }
    false
}

pub fn pitch(random: &RandomSource) -> f32 {
    (random.next_f32() - random.next_f32()) * 0.2 + 1.0
}

pub fn ambient(world: &crate::world::World, random: &RandomSource) -> Sound {
    if world.level_info.load().difficulty != puffkin_util::Difficulty::Peaceful
        && random.next_bounded_i32(AMBIENT_IMITATION_INTERVAL) == 0
    {
        IMITATIONS[random.next_index(IMITATIONS.len())].1
    } else {
        Sound::EntityParrotAmbient
    }
}

// Vanilla Parrot.MOB_SOUND_MAP
pub const IMITATIONS: &[(&EntityType, Sound)] = &[
    (&EntityType::BLAZE, Sound::EntityParrotImitateBlaze),
    (&EntityType::BOGGED, Sound::EntityParrotImitateBogged),
    (&EntityType::BREEZE, Sound::EntityParrotImitateBreeze),
    (&EntityType::CAMEL_HUSK, Sound::EntityParrotImitateCamelHusk),
    (&EntityType::CAVE_SPIDER, Sound::EntityParrotImitateSpider),
    (&EntityType::CREAKING, Sound::EntityParrotImitateCreaking),
    (&EntityType::CREEPER, Sound::EntityParrotImitateCreeper),
    (&EntityType::DROWNED, Sound::EntityParrotImitateDrowned),
    (
        &EntityType::ELDER_GUARDIAN,
        Sound::EntityParrotImitateElderGuardian,
    ),
    (
        &EntityType::ENDER_DRAGON,
        Sound::EntityParrotImitateEnderDragon,
    ),
    (&EntityType::ENDERMITE, Sound::EntityParrotImitateEndermite),
    (&EntityType::EVOKER, Sound::EntityParrotImitateEvoker),
    (&EntityType::FROSTBITE, Sound::EntityParrotImitateFrostbite),
    (&EntityType::GHAST, Sound::EntityParrotImitateGhast),
    (&EntityType::GUARDIAN, Sound::EntityParrotImitateGuardian),
    (&EntityType::HOGLIN, Sound::EntityParrotImitateHoglin),
    (&EntityType::HUSK, Sound::EntityParrotImitateHusk),
    (
        &EntityType::ILLUSIONER,
        Sound::EntityParrotImitateIllusioner,
    ),
    (&EntityType::MAGMA_CUBE, Sound::EntityParrotImitateMagmaCube),
    (&EntityType::PARCHED, Sound::EntityParrotImitateParched),
    (&EntityType::PHANTOM, Sound::EntityParrotImitatePhantom),
    (&EntityType::PIGLIN, Sound::EntityParrotImitatePiglin),
    (
        &EntityType::PIGLIN_BRUTE,
        Sound::EntityParrotImitatePiglinBrute,
    ),
    (&EntityType::PILLAGER, Sound::EntityParrotImitatePillager),
    (&EntityType::RAVAGER, Sound::EntityParrotImitateRavager),
    (&EntityType::SHULKER, Sound::EntityParrotImitateShulker),
    (
        &EntityType::SILVERFISH,
        Sound::EntityParrotImitateSilverfish,
    ),
    (&EntityType::SKELETON, Sound::EntityParrotImitateSkeleton),
    (&EntityType::SLIME, Sound::EntityParrotImitateSlime),
    (&EntityType::SPIDER, Sound::EntityParrotImitateSpider),
    (&EntityType::STRAY, Sound::EntityParrotImitateStray),
    (&EntityType::VEX, Sound::EntityParrotImitateVex),
    (
        &EntityType::VINDICATOR,
        Sound::EntityParrotImitateVindicator,
    ),
    (&EntityType::WARDEN, Sound::EntityParrotImitateWarden),
    (&EntityType::WITCH, Sound::EntityParrotImitateWitch),
    (&EntityType::WITHER, Sound::EntityParrotImitateWither),
    (
        &EntityType::WITHER_SKELETON,
        Sound::EntityParrotImitateWitherSkeleton,
    ),
    (&EntityType::ZOGLIN, Sound::EntityParrotImitateZoglin),
    (&EntityType::ZOMBIE, Sound::EntityParrotImitateZombie),
    (
        &EntityType::ZOMBIE_HORSE,
        Sound::EntityParrotImitateZombieHorse,
    ),
    (
        &EntityType::ZOMBIE_NAUTILUS,
        Sound::EntityParrotImitateZombieNautilus,
    ),
    (
        &EntityType::ZOMBIE_VILLAGER,
        Sound::EntityParrotImitateZombieVillager,
    ),
];
