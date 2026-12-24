//! `AWARD_STATS`.

use std::collections::BTreeMap;

use puffkin_data::statistic::{CustomStatistic, StatisticCategory};
use puffkin_protocol::{
    VarInt,
    ser::{NetworkReadExt, NetworkWriteExt},
};
use puffkin_util::version::JavaMinecraftVersion;

use crate::remap::{
    custom_stat_id_remap::remap_custom_stat_id_for_version,
    entity_id_remap::remap_entity_id_for_version, item_id_remap::remap_item_id_for_version,
};
use crate::translate::tags::block_id;

eras! {
    pub enum StatFormat {
        /// The name of each.
        V1_7 = V_1_7_2,
        /// Category and id; same as 26.4.
        V1_13 = V_1_13,
    }
}

/// Name before 1.13. Clients ignore names they don't know.
const fn legacy_name(statistic: CustomStatistic) -> Option<&'static str> {
    use CustomStatistic as S;
    Some(match statistic {
        S::LeaveGame => "stat.leaveGame",
        S::PlayTime => "stat.playOneMinute",
        S::TimeSinceDeath => "stat.timeSinceDeath",
        S::SneakTime => "stat.sneakTime",
        S::WalkOneCm => "stat.walkOneCm",
        S::CrouchOneCm => "stat.crouchOneCm",
        S::SprintOneCm => "stat.sprintOneCm",
        S::SwimOneCm => "stat.swimOneCm",
        S::FallOneCm => "stat.fallOneCm",
        S::ClimbOneCm => "stat.climbOneCm",
        S::FlyOneCm => "stat.flyOneCm",
        S::WalkUnderWaterOneCm => "stat.diveOneCm",
        S::MinecartOneCm => "stat.minecartOneCm",
        S::BoatOneCm => "stat.boatOneCm",
        S::PigOneCm => "stat.pigOneCm",
        S::HorseOneCm => "stat.horseOneCm",
        S::AviateOneCm => "stat.aviateOneCm",
        S::Jump => "stat.jump",
        S::Drop => "stat.drop",
        S::DamageDealt => "stat.damageDealt",
        S::DamageTaken => "stat.damageTaken",
        S::Deaths => "stat.deaths",
        S::MobKills => "stat.mobKills",
        S::AnimalsBred => "stat.animalsBred",
        S::PlayerKills => "stat.playerKills",
        S::FishCaught => "stat.fishCaught",
        S::TalkedToVillager => "stat.talkedToVillager",
        S::TradedWithVillager => "stat.tradedWithVillager",
        S::EatCakeSlice => "stat.cakeSlicesEaten",
        S::FillCauldron => "stat.cauldronFilled",
        S::UseCauldron => "stat.cauldronUsed",
        S::CleanArmor => "stat.armorCleaned",
        S::CleanBanner => "stat.bannerCleaned",
        S::InteractWithBrewingstand => "stat.brewingstandInteraction",
        S::InteractWithBeacon => "stat.beaconInteraction",
        S::InteractWithCraftingTable => "stat.craftingTableInteraction",
        S::InteractWithFurnace => "stat.furnaceInteraction",
        S::InspectDispenser => "stat.dispenserInspected",
        S::InspectDropper => "stat.dropperInspected",
        S::InspectHopper => "stat.hopperInspected",
        S::OpenChest => "stat.chestOpened",
        S::OpenEnderchest => "stat.enderchestOpened",
        S::OpenShulkerBox => "stat.shulkerBoxOpened",
        S::TriggerTrappedChest => "stat.trappedChestTriggered",
        S::PlayNoteblock => "stat.noteblockPlayed",
        S::TuneNoteblock => "stat.noteblockTuned",
        S::PlayRecord => "stat.recordPlayed",
        S::PotFlower => "stat.flowerPotted",
        S::EnchantItem => "stat.itemEnchanted",
        S::SleepInBed => "stat.sleepInBed",
        _ => return None,
    })
}

/// The client's id of a statistic, `None` if it lacks the block, item, entity or statistic.
fn stat_id(category: StatisticCategory, id: i32, version: JavaMinecraftVersion) -> Option<i32> {
    use StatisticCategory as C;
    let mapped = match category {
        C::Mined => block_id(u32::try_from(id).ok()?, version) as i32,
        C::Crafted | C::Used | C::Broken | C::PickedUp | C::Dropped => {
            i32::from(remap_item_id_for_version(u16::try_from(id).ok()?, version))
        }
        C::Killed | C::KilledBy => i32::from(remap_entity_id_for_version(
            u16::try_from(id).ok()?,
            version,
        )),
        C::Custom => remap_custom_stat_id_for_version(u32::try_from(id).ok()?, version) as i32,
    };
    // The remaps give 0 for anything missing
    (mapped != 0 || id == 0).then_some(mapped)
}

pub fn award_stats_from_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<Vec<u8>> {
    let named = StatFormat::of(version) == StatFormat::V1_7;
    // Added up, as what the client lacks can share the id of something it has
    let mut stats = BTreeMap::<(i32, i32), i32>::new();
    for _ in 0..payload.get_var_int().ok()?.0 {
        let category_id = payload.get_var_int().ok()?.0;
        let id = payload.get_var_int().ok()?.0;
        let value = payload.get_var_int().ok()?.0;
        let category = StatisticCategory::from_i32(category_id)?;
        let id = if named {
            // TODO: blocks, items and entities, which are named by their old ids
            (category == StatisticCategory::Custom && custom_name(id).is_some()).then_some(id)
        } else {
            stat_id(category, id, version)
        };
        if let Some(id) = id {
            let total = stats.entry((category_id, id)).or_default();
            *total = total.saturating_add(value);
        }
    }

    let mut out = Vec::with_capacity(payload.len());
    out.write_var_int(&VarInt(stats.len() as i32)).ok()?;
    for ((category_id, id), value) in stats {
        if named {
            out.write_string(custom_name(id)?).ok()?;
        } else {
            out.write_var_int(&VarInt(category_id)).ok()?;
            out.write_var_int(&VarInt(id)).ok()?;
        }
        out.write_var_int(&VarInt(value)).ok()?;
    }
    Some(out)
}

fn custom_name(id: i32) -> Option<&'static str> {
    legacy_name(CustomStatistic::from_i32(id)?)
}

#[cfg(test)]
mod tests {
    use puffkin_data::{item::Item, packet::CURRENT_MC_VERSION};
    use puffkin_protocol::{
        ClientPacket,
        java::client::play::{CAwardStats, Statistic},
    };

    use super::*;

    #[test]
    fn statistics_with_the_same_client_id_add_up() {
        use CustomStatistic as S;
        use StatisticCategory as C;

        let stat = |category, id, value| Statistic {
            category_id: VarInt(category as i32),
            statistic_id: VarInt(id),
            value: VarInt(value),
        };
        let mut current = Vec::new();
        CAwardStats {
            stats: &[
                stat(C::Custom, S::LeaveGame as i32, 1),
                stat(C::Custom, S::SleepInStrawBed as i32, 2),
                stat(C::Custom, S::SleepInBed as i32, 5),
                stat(C::Custom, S::Jump as i32, 3),
                stat(C::Used, i32::from(Item::STONE.id), 4),
            ],
        }
        .write_packet_data(&mut current, &CURRENT_MC_VERSION)
        .unwrap();
        assert_eq!(
            award_stats_from_current(&current, JavaMinecraftVersion::V_1_12_2).unwrap(),
            b"\x03\x0estat.leaveGame\x01\x09stat.jump\x03\x0fstat.sleepInBed\x05"
        );
        // 1.16 has no straw beds, and stone is its item 1
        let client = award_stats_from_current(&current, JavaMinecraftVersion::V_1_16_4).unwrap();
        assert_eq!(client[..4], [4, C::Used as u8, 1, 4]);
        assert_eq!(client.last(), Some(&7));
    }
}
