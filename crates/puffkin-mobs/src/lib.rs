//! The mobs of the Puffkin server.

#![deny(clippy::unwrap_used)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]
#![allow(clippy::significant_drop_in_scrutinee)]
// Not warn event sending macros
#![allow(unused_labels, deprecated)]

pub mod ai;
pub mod boss;
pub mod mob;
pub mod passive;
#[cfg(test)]
mod test_support;

use std::sync::Arc;

use crate::boss::ender_dragon::EnderDragonEntity;
use crate::boss::wither::WitherEntity;
use crate::mob::bat::BatEntity;
use crate::mob::blaze::BlazeEntity;
use crate::mob::breeze::BreezeEntity;
use crate::mob::cave_spider::CaveSpiderEntity;
use crate::mob::creaking::CreakingEntity;
use crate::mob::creeper::CreeperEntity;
use crate::mob::enderman::EndermanEntity;
use crate::mob::endermite::EndermiteEntity;
use crate::mob::evoker::EvokerEntity;
use crate::mob::ghast::GhastEntity;
use crate::mob::giant::GiantEntity;
use crate::mob::guardian::GuardianEntity;
use crate::mob::hoglin::HoglinEntity;
use crate::mob::illusioner::IllusionerEntity;
use crate::mob::magma_cube::MagmaCubeEntity;
use crate::mob::phantom::PhantomEntity;
use crate::mob::piglin::PiglinEntity;
use crate::mob::piglin_brute::PiglinBruteEntity;
use crate::mob::pillager::PillagerEntity;
use crate::mob::ravager::RavagerEntity;
use crate::mob::shulker::ShulkerEntity;
use crate::mob::silverfish::SilverfishEntity;
use crate::mob::skeleton::{
    bogged::BoggedSkeletonEntity, parched::ParchedSkeletonEntity, skeleton::SkeletonEntity,
    stray::StraySkeletonEntity, wither::WitherSkeletonEntity,
};
use crate::mob::slime::SlimeEntity;
use crate::mob::spider::SpiderEntity;
use crate::mob::sulfur_cube::SulfurCubeEntity;
use crate::mob::vex::VexEntity;
use crate::mob::vindicator::VindicatorEntity;
use crate::mob::warden::WardenEntity;
use crate::mob::witch::WitchEntity;
use crate::mob::zoglin::ZoglinEntity;
use crate::mob::zombie::zombie_villager::ZombieVillagerEntity;
use crate::mob::zombie::{
    drowned::DrownedEntity, frostbite::FrostbiteEntity, husk::HuskEntity, zombie::ZombieEntity,
};
use crate::mob::zombified_piglin::ZombifiedPiglinEntity;
use crate::passive::allay::AllayEntity;
use crate::passive::armadillo::ArmadilloEntity;
use crate::passive::axolotl::AxolotlEntity;
use crate::passive::bee::BeeEntity;
use crate::passive::camel::CamelEntity;
use crate::passive::cat::CatEntity;
use crate::passive::chicken::ChickenEntity;
use crate::passive::cod::CodEntity;
use crate::passive::copper_golem::CopperGolemEntity;
use crate::passive::cow::CowEntity;
use crate::passive::dolphin::DolphinEntity;
use crate::passive::donkey::DonkeyEntity;
use crate::passive::fox::FoxEntity;
use crate::passive::frog::FrogEntity;
use crate::passive::glow_squid::GlowSquidEntity;
use crate::passive::goat::GoatEntity;
use crate::passive::happy_ghast::HappyGhastEntity;
use crate::passive::horse::HorseEntity;
use crate::passive::iron_golem::IronGolemEntity;
use crate::passive::llama::LlamaEntity;
use crate::passive::mooshroom::MooshroomEntity;
use crate::passive::mule::MuleEntity;
use crate::passive::nautilus::NautilusEntity;
use crate::passive::ocelot::OcelotEntity;
use crate::passive::panda::PandaEntity;
use crate::passive::parrot::ParrotEntity;
use crate::passive::pig::PigEntity;
use crate::passive::polar_bear::PolarBearEntity;
use crate::passive::pufferfish::PufferfishEntity;
use crate::passive::rabbit::RabbitEntity;
use crate::passive::salmon::SalmonEntity;
use crate::passive::sheep::SheepEntity;
use crate::passive::skeleton_horse::SkeletonHorseEntity;
use crate::passive::sniffer::SnifferEntity;
use crate::passive::snow_golem::SnowGolemEntity;
use crate::passive::squid::SquidEntity;
use crate::passive::strider::StriderEntity;
use crate::passive::tadpole::TadpoleEntity;
use crate::passive::trader_llama::TraderLlamaEntity;
use crate::passive::tropical_fish::TropicalFishEntity;
use crate::passive::turtle::TurtleEntity;
use crate::passive::villager::VillagerEntity;
use crate::passive::wandering_trader::WanderingTraderEntity;
use crate::passive::wolf::WolfEntity;
use crate::passive::zombie_horse::ZombieHorseEntity;
use crate::passive::zombie_nautilus::ZombieNautilusEntity;
use puffkin_core::entity::{Entity, EntityBase};
use puffkin_data::entity::EntityType;

/// Returns how to create a mob of this type, or `None` for everything that is no mob.
#[must_use]
pub fn constructor(entity_type: &EntityType) -> Option<fn(Entity) -> Arc<dyn EntityBase>> {
    Some(match entity_type.id {
        // Zombie
        id if id == EntityType::ZOMBIE.id => |entity| ZombieEntity::new(entity),
        id if id == EntityType::DROWNED.id => |entity| DrownedEntity::new(entity),
        id if id == EntityType::HUSK.id => |entity| HuskEntity::new(entity),
        id if id == EntityType::FROSTBITE.id => |entity| FrostbiteEntity::new(entity),
        id if id == EntityType::ZOMBIE_VILLAGER.id => |entity| ZombieVillagerEntity::new(entity),
        id if id == EntityType::ZOMBIFIED_PIGLIN.id => |entity| ZombifiedPiglinEntity::new(entity),

        // Skeleton
        id if id == EntityType::SKELETON.id => |entity| SkeletonEntity::new(entity),
        id if id == EntityType::BOGGED.id => |entity| BoggedSkeletonEntity::new(entity),
        id if id == EntityType::PARCHED.id => |entity| ParchedSkeletonEntity::new(entity),
        id if id == EntityType::WITHER_SKELETON.id => |entity| WitherSkeletonEntity::new(entity),
        id if id == EntityType::STRAY.id => |entity| StraySkeletonEntity::new(entity),

        id if id == EntityType::BAT.id => |entity| BatEntity::new(entity),
        id if id == EntityType::CREEPER.id => |entity| CreeperEntity::new(entity),
        id if id == EntityType::ENDERMAN.id => |entity| EndermanEntity::new(entity),

        id if id == EntityType::BLAZE.id => |entity| BlazeEntity::new(entity),
        id if id == EntityType::SPIDER.id => |entity| SpiderEntity::new(entity),
        id if id == EntityType::CAVE_SPIDER.id => |entity| CaveSpiderEntity::new(entity),
        id if id == EntityType::GHAST.id => |entity| GhastEntity::new(entity),
        id if id == EntityType::MAGMA_CUBE.id => |entity| MagmaCubeEntity::new(entity),
        id if id == EntityType::PHANTOM.id => |entity| PhantomEntity::new(entity),
        id if id == EntityType::WITCH.id => |entity| WitchEntity::new(entity),
        id if id == EntityType::PIGLIN.id => |entity| PiglinEntity::new(entity),
        id if id == EntityType::PIGLIN_BRUTE.id => |entity| PiglinBruteEntity::new(entity),
        id if id == EntityType::PILLAGER.id => |entity| PillagerEntity::new(entity),
        id if id == EntityType::VINDICATOR.id => |entity| VindicatorEntity::new(entity),
        id if id == EntityType::EVOKER.id => |entity| EvokerEntity::new(entity),
        id if id == EntityType::RAVAGER.id => |entity| RavagerEntity::new(entity),
        id if id == EntityType::GUARDIAN.id || id == EntityType::ELDER_GUARDIAN.id => {
            |entity| GuardianEntity::new(entity)
        }
        id if id == EntityType::WARDEN.id => |entity| WardenEntity::new(entity),
        id if id == EntityType::HOGLIN.id => |entity| HoglinEntity::new(entity),
        id if id == EntityType::ZOGLIN.id => |entity| ZoglinEntity::new(entity),
        id if id == EntityType::BREEZE.id => |entity| BreezeEntity::new(entity),
        id if id == EntityType::CREAKING.id => |entity| CreakingEntity::new(entity),
        id if id == EntityType::ILLUSIONER.id => |entity| IllusionerEntity::new(entity),
        id if id == EntityType::VEX.id => |entity| VexEntity::new(entity),
        id if id == EntityType::ENDERMITE.id => |entity| EndermiteEntity::new(entity),
        id if id == EntityType::GIANT.id => |entity| GiantEntity::new(entity),

        id if id == EntityType::CAT.id => |entity| CatEntity::new(entity),
        id if id == EntityType::CHICKEN.id => |entity| ChickenEntity::new(entity),
        id if id == EntityType::COW.id => |entity| CowEntity::new(entity),
        id if id == EntityType::PIG.id => |entity| PigEntity::new(entity),
        id if id == EntityType::SHEEP.id => |entity| SheepEntity::new(entity),
        id if id == EntityType::WOLF.id => |entity| WolfEntity::new(entity),
        id if id == EntityType::FOX.id => |entity| FoxEntity::new(entity),
        id if id == EntityType::RABBIT.id => |entity| RabbitEntity::new(entity),
        id if id == EntityType::TURTLE.id => |entity| TurtleEntity::new(entity),
        id if id == EntityType::VILLAGER.id => |entity| VillagerEntity::new(entity),
        id if id == EntityType::SQUID.id => |entity| SquidEntity::new(entity),
        id if id == EntityType::HORSE.id => |entity| HorseEntity::new(entity),
        id if id == EntityType::DONKEY.id => |entity| DonkeyEntity::new(entity),
        id if id == EntityType::MULE.id => |entity| MuleEntity::new(entity),
        id if id == EntityType::ZOMBIE_HORSE.id => |entity| ZombieHorseEntity::new(entity),
        id if id == EntityType::SKELETON_HORSE.id => |entity| SkeletonHorseEntity::new(entity),
        id if id == EntityType::LLAMA.id => |entity| LlamaEntity::new(entity),
        id if id == EntityType::TRADER_LLAMA.id => |entity| TraderLlamaEntity::new(entity),
        id if id == EntityType::WANDERING_TRADER.id => |entity| WanderingTraderEntity::new(entity),
        id if id == EntityType::ALLAY.id => |entity| AllayEntity::new(entity),
        id if id == EntityType::ARMADILLO.id => |entity| ArmadilloEntity::new(entity),
        id if id == EntityType::AXOLOTL.id => |entity| AxolotlEntity::new(entity),
        id if id == EntityType::BEE.id => |entity| BeeEntity::new(entity),
        id if id == EntityType::CAMEL.id => |entity| CamelEntity::new(entity),
        id if id == EntityType::CAMEL_HUSK.id => |entity| CamelEntity::new(entity),
        id if id == EntityType::COPPER_GOLEM.id => |entity| CopperGolemEntity::new(entity),
        id if id == EntityType::FROG.id => |entity| FrogEntity::new(entity),
        id if id == EntityType::GOAT.id => |entity| GoatEntity::new(entity),
        id if id == EntityType::HAPPY_GHAST.id => |entity| HappyGhastEntity::new(entity),
        id if id == EntityType::MOOSHROOM.id => |entity| MooshroomEntity::new(entity),
        id if id == EntityType::OCELOT.id => |entity| OcelotEntity::new(entity),
        id if id == EntityType::PANDA.id => |entity| PandaEntity::new(entity),
        id if id == EntityType::PARROT.id => |entity| ParrotEntity::new(entity),
        id if id == EntityType::POLAR_BEAR.id => |entity| PolarBearEntity::new(entity),
        id if id == EntityType::SNIFFER.id => |entity| SnifferEntity::new(entity),
        id if id == EntityType::STRIDER.id => |entity| StriderEntity::new(entity),
        id if id == EntityType::GLOW_SQUID.id => |entity| GlowSquidEntity::new(entity),
        id if id == EntityType::COD.id => |entity| CodEntity::new(entity),
        id if id == EntityType::SALMON.id => |entity| SalmonEntity::new(entity),
        id if id == EntityType::PUFFERFISH.id => |entity| PufferfishEntity::new(entity),
        id if id == EntityType::TROPICAL_FISH.id => |entity| TropicalFishEntity::new(entity),
        id if id == EntityType::TADPOLE.id => |entity| TadpoleEntity::new(entity),
        id if id == EntityType::DOLPHIN.id => |entity| DolphinEntity::new(entity),
        id if id == EntityType::NAUTILUS.id => |entity| NautilusEntity::new(entity),
        id if id == EntityType::ZOMBIE_NAUTILUS.id => |entity| ZombieNautilusEntity::new(entity),

        id if id == EntityType::SNOW_GOLEM.id => |entity| SnowGolemEntity::new(entity),
        id if id == EntityType::IRON_GOLEM.id => |entity| IronGolemEntity::new(entity),

        id if id == EntityType::WITHER.id => |entity| WitherEntity::new(entity),
        id if id == EntityType::ENDER_DRAGON.id => |entity| EnderDragonEntity::new(entity),

        id if id == EntityType::SILVERFISH.id => |entity| SilverfishEntity::new(entity),
        id if id == EntityType::SLIME.id => |entity| SlimeEntity::new(entity),
        id if id == EntityType::SULFUR_CUBE.id => |entity| SulfurCubeEntity::new(entity),
        id if id == EntityType::SHULKER.id => |entity| ShulkerEntity::new(entity),
        _ => return None,
    })
}
