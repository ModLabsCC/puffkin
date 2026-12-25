//! The behaviours of the items.

#![deny(clippy::unwrap_used)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]
#![allow(clippy::significant_drop_in_scrutinee)]
// Not warn event sending macros
#![allow(unused_labels, deprecated)]

pub mod armor_stand;
pub mod arrow;
pub mod axe;
pub mod boat;
pub mod bone_meal;
pub mod bow;
pub mod brush;
pub mod bucket;
pub mod bundle;
pub mod clock;
pub mod compass;
pub mod crossbow;
pub mod cushion;
pub mod debug_stick;
pub mod dye;
pub mod egg;
pub mod end_crystal;
pub mod ender_eye;
pub mod ender_pearl;
pub mod experience_bottle;
pub mod firework_rocket;
pub mod fishing_rod;
pub mod glass_bottle;
pub mod glowing_ink_sac;
pub mod goat_horn;
pub mod hanging_entity;
pub mod hoe;
pub mod honeycomb;
pub mod ice_ball;
pub mod ignite;
pub mod ink_sac;
pub mod knowledge_book;
pub mod lead;
pub mod mace;
pub mod map;
pub mod minecart;
pub mod name_tag;
pub mod on_a_stick;
pub mod place_on_water;
pub mod potions;
pub mod scaffolding;
pub mod shears;
pub mod shield;
pub mod shovel;
pub mod snowball;
pub mod spawn_egg;
pub mod spear;
pub mod spyglass;
pub mod swords;
pub mod trident;
pub mod wind_charge;
pub mod writable_book;

#[cfg(test)]
mod test_support;

use crate::armor_stand::ArmorStandItem;
use crate::boat::BoatItem;
use crate::bone_meal::BoneMealItem;
use crate::brush::BrushItem;
use crate::bundle::BundleItem;
use crate::clock::ClockItem;
use crate::compass::CompassItem;
use crate::cushion::CushionItem;
use crate::debug_stick::DebugStickItem;
use crate::end_crystal::EndCrystalItem;
use crate::experience_bottle::ExperienceBottleItem;
use crate::glass_bottle::GlassBottleItem;
use crate::goat_horn::GoatHornItem;
use crate::hanging_entity::HangingEntityItem;
use crate::knowledge_book::{DiscFragmentItem, KnowledgeBookItem};
use crate::lead::LeadItem;
use crate::map::{FilledMapItem, MapItem};

use crate::minecart::MinecartItem;
use crate::name_tag::NameTagItem;
use crate::on_a_stick::{CarrotOnAStickItem, WarpedFungusOnAStickItem};
use crate::place_on_water::PlaceOnWaterBlockItem;
use crate::scaffolding::ScaffoldingBlockItem;
use crate::shears::ShearsItem;
use crate::shield::ShieldItem;
use crate::spawn_egg::SpawnEggItem;
use crate::spyglass::SpyglassItem;
use crate::wind_charge::WindChargeItem;
use crate::writable_book::WritableBookItem;
use firework_rocket::FireworkRocketItem;
use fishing_rod::FishingRodItem;
use glowing_ink_sac::GlowingInkSacItem;

use crate::potions::{LingeringPotionItem, PotionItem, SplashPotionItem};
use arrow::ArrowItem;
use axe::AxeItem;
use bow::BowItem;
use bucket::{EmptyBucketItem, FilledBucketItem, MilkBucketItem};
use crossbow::CrossbowItem;
use dye::DyeItem;
use egg::EggItem;
use ender_eye::EnderEyeItem;
use ender_pearl::EnderPearlItem;
use hoe::HoeItem;
use honeycomb::HoneyCombItem;
use ice_ball::IceBallItem;
use ignite::fire_charge::FireChargeItem;
use ignite::flint_and_steel::FlintAndSteelItem;
use ink_sac::InkSacItem;
use mace::MaceItem;
use puffkin_core::item::registry::ItemRegistry;
use shovel::ShovelItem;
use snowball::SnowBallItem;
use spear::SpearItem;
use std::sync::Arc;
use swords::SwordItem;
use trident::TridentItem;

#[must_use]
pub fn default_registry() -> Arc<ItemRegistry> {
    let mut manager = ItemRegistry::default();

    manager.register(ArrowItem);
    manager.register(BowItem);
    manager.register(CrossbowItem);
    manager.register(SnowBallItem);
    manager.register(IceBallItem);
    manager.register(HoeItem);
    manager.register(EggItem);
    manager.register(FlintAndSteelItem);
    manager.register(SwordItem);
    manager.register(MaceItem);
    manager.register(SpearItem);
    manager.register(TridentItem);
    manager.register(FishingRodItem);
    manager.register(BrushItem);
    manager.register(CarrotOnAStickItem);
    manager.register(WarpedFungusOnAStickItem);
    manager.register(ShearsItem);
    manager.register(BoneMealItem);
    manager.register(GlassBottleItem);
    manager.register(ExperienceBottleItem);
    manager.register(CompassItem);
    manager.register(ClockItem);
    manager.register(WritableBookItem);
    manager.register(SpyglassItem);
    manager.register(GoatHornItem);
    manager.register(EmptyBucketItem);
    manager.register(FilledBucketItem);
    manager.register(MilkBucketItem);
    manager.register(ShovelItem);
    manager.register(SpawnEggItem);
    manager.register(AxeItem);
    manager.register(EndCrystalItem);
    manager.register(MinecartItem);
    manager.register(HoneyCombItem);
    manager.register(NameTagItem);
    manager.register(EnderEyeItem);
    manager.register(EnderPearlItem);
    manager.register(FireChargeItem);
    manager.register(DyeItem);
    manager.register(MapItem);
    manager.register(FilledMapItem);
    manager.register(FireworkRocketItem);
    manager.register(InkSacItem);
    manager.register(GlowingInkSacItem);
    manager.register(ArmorStandItem);
    manager.register(CushionItem);
    manager.register(WindChargeItem);
    manager.register(BoatItem);
    manager.register(PotionItem);
    manager.register(SplashPotionItem);
    manager.register(LingeringPotionItem);
    manager.register(BundleItem);
    manager.register(LeadItem);
    manager.register(HangingEntityItem);
    manager.register(PlaceOnWaterBlockItem);
    manager.register(ScaffoldingBlockItem);
    manager.register(KnowledgeBookItem);
    manager.register(DiscFragmentItem);
    manager.register(ShieldItem);
    manager.register(DebugStickItem);

    Arc::new(manager)
}
