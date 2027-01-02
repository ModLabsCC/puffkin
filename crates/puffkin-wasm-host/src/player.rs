use super::{AccessorExt, in_active_context, run_blocking};
use crate::LockIgnorePoison;
use crate::RequireServer;
use puffkin_data::data_component_impl::SwingAnimationImpl;

use crate::forms::FormsHostStateExt;
use puffkin_protocol::bedrock::client::PackIdVersion;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use wasmtime::component::{Accessor, HasSelf, Resource};

use crate::puffkin::plugin::forms::Form;
use crate::puffkin::plugin::java_dialogs::Dialog;
use crate::state::PluginHostState;
use crate::{
    events::{from_wasm_game_mode, from_wasm_position, to_wasm_game_mode, to_wasm_position},
    living_entity::from_wit_damage_type,
    puffkin::{
        self,
        plugin::{
            damage_types::DamageType as WitDamageType,
            player::{
                EntityText as WitEntityText, ParticleShape as WitParticleShape, Player, PlayerSkin,
                ScreenText as WitScreenText, SkinParts, TextPart as WitTextPart,
            },
            scoreboard::Sidebar as WitSidebar,
            statistics::{
                CustomStatistic as WitCustomStatistic, StatisticCategory as WitStatisticCategory,
            },
            text::TextComponent as WitTextComponent,
            uuid::Uuid,
            world::{Entity, World},
        },
    },
    uuid::UuidExt,
    world::from_wit_particle,
};
use puffkin_core::plugin::api::gui::PluginScreenHandler;
use puffkin_core::{
    entity::{
        EntityBase,
        player::{
            TitleMode,
            advancement::{AdvancementAward, PlayerAdvancement},
            entity_texts::EntityText,
            screen_texts::{ScreenText, TextPart},
        },
    },
    net::DisconnectReason,
    plugin::{
        PluginManager,
        events::{
            entity::{EntityKnockbackEvent, EntityPoseChangeEvent},
            player::{
                PlayerLinksSendEvent, PlayerOpenSignEvent, PlayerStatisticIncrementEvent,
                PlayerVelocityEvent,
            },
        },
    },
    world::particles::ParticleShape,
};
use puffkin_inventory::player::player_inventory::PlayerInventory;
use puffkin_protocol::Property;
use puffkin_protocol::bedrock::client::modal_form_request::CModalFormRequest;
use puffkin_protocol::java::client::dialog::DialogNBT;
use puffkin_util::math::position::BlockPos;
use puffkin_util::permission::PermissionLvl;
use puffkin_util::translation::Locale;
use std::str::FromStr;

use puffkin_protocol::bedrock::client::set_actor_data::{
    CSetActorData, MetadataValue, PropertySyncData, SyncedActorDataList, entity_data_key,
};
use puffkin_protocol::codec::var_ulong::VarULong;
use puffkin_util::version::{BedrockMinecraftVersion, JavaMinecraftVersion};

const fn from_wit_client_game_event(
    event: puffkin::plugin::player::ClientGameEvent,
) -> puffkin_protocol::java::client::play::GameEvent {
    use puffkin::plugin::player::ClientGameEvent as W;
    use puffkin_protocol::java::client::play::GameEvent as G;
    match event {
        W::NoRespawnBlockAvailable => G::NoRespawnBlockAvailable,
        W::BeginRaining => G::BeginRaining,
        W::EndRaining => G::EndRaining,
        W::ChangeGameMode => G::ChangeGameMode,
        W::WinGame => G::WinGame,
        W::DemoEvent => G::DemoEvent,
        W::ArrowHitPlayer => G::ArrowHitPlayer,
        W::RainLevelChange => G::RainLevelChange,
        W::ThunderLevelChange => G::ThunderLevelChange,
        W::PlayPufferfishStringSound => G::PlayPufferfishStringSound,
        W::PlayElderGuardianMobAppearance => G::PlayElderGuardianMobAppearance,
        W::EnabledRespawnScreen => G::EnabledRespawnScreen,
        W::LimitedCrafting => G::LimitedCrafting,
        W::StartWaitingChunks => G::StartWaitingChunks,
    }
}

pub(crate) fn from_wit_server_link(
    state: &mut PluginHostState,
    link: puffkin::plugin::player::ServerLink,
) -> wasmtime::Result<(puffkin_protocol::Label, String)> {
    use puffkin::plugin::player::{KnownServerLink, ServerLinkLabel};
    let label = match link.label {
        ServerLinkLabel::Known(known) => {
            let link_type = match known {
                KnownServerLink::BugReport => puffkin_protocol::LinkType::BugReport,
                KnownServerLink::CommunityGuidelines => {
                    puffkin_protocol::LinkType::CommunityGuidelines
                }
                KnownServerLink::Support => puffkin_protocol::LinkType::Support,
                KnownServerLink::Status => puffkin_protocol::LinkType::Status,
                KnownServerLink::Feedback => puffkin_protocol::LinkType::Feedback,
                KnownServerLink::Community => puffkin_protocol::LinkType::Community,
                KnownServerLink::Website => puffkin_protocol::LinkType::Website,
                KnownServerLink::Forums => puffkin_protocol::LinkType::Forums,
                KnownServerLink::News => puffkin_protocol::LinkType::News,
                KnownServerLink::Announcements => puffkin_protocol::LinkType::Announcements,
            };
            puffkin_protocol::Label::BuiltIn(link_type)
        }
        ServerLinkLabel::Custom(text) => {
            let text_res = state.take(text)?;
            puffkin_protocol::Label::TextComponent(Box::new(text_res))
        }
    };
    Ok((label, link.url))
}

pub(crate) const fn to_wasm_java_version(
    version: JavaMinecraftVersion,
) -> puffkin::plugin::player::JavaMinecraftVersion {
    match version {
        JavaMinecraftVersion::V_1_7_2 => puffkin::plugin::player::JavaMinecraftVersion::V172,
        JavaMinecraftVersion::V_1_7_6 => puffkin::plugin::player::JavaMinecraftVersion::V176,
        JavaMinecraftVersion::V_1_8 => puffkin::plugin::player::JavaMinecraftVersion::V18,
        JavaMinecraftVersion::V_1_9 => puffkin::plugin::player::JavaMinecraftVersion::V19,
        JavaMinecraftVersion::V_1_9_1 => puffkin::plugin::player::JavaMinecraftVersion::V191,
        JavaMinecraftVersion::V_1_9_2 => puffkin::plugin::player::JavaMinecraftVersion::V192,
        JavaMinecraftVersion::V_1_9_3 => puffkin::plugin::player::JavaMinecraftVersion::V193,
        JavaMinecraftVersion::V_1_10 => puffkin::plugin::player::JavaMinecraftVersion::V110,
        JavaMinecraftVersion::V_1_11 => puffkin::plugin::player::JavaMinecraftVersion::V111,
        JavaMinecraftVersion::V_1_11_1 => puffkin::plugin::player::JavaMinecraftVersion::V1111,
        JavaMinecraftVersion::V_1_12 => puffkin::plugin::player::JavaMinecraftVersion::V112,
        JavaMinecraftVersion::V_1_12_1 => puffkin::plugin::player::JavaMinecraftVersion::V1121,
        JavaMinecraftVersion::V_1_12_2 => puffkin::plugin::player::JavaMinecraftVersion::V1122,
        JavaMinecraftVersion::V_1_13 => puffkin::plugin::player::JavaMinecraftVersion::V113,
        JavaMinecraftVersion::V_1_13_1 => puffkin::plugin::player::JavaMinecraftVersion::V1131,
        JavaMinecraftVersion::V_1_13_2 => puffkin::plugin::player::JavaMinecraftVersion::V1132,
        JavaMinecraftVersion::V_1_14 => puffkin::plugin::player::JavaMinecraftVersion::V114,
        JavaMinecraftVersion::V_1_14_1 => puffkin::plugin::player::JavaMinecraftVersion::V1141,
        JavaMinecraftVersion::V_1_14_2 => puffkin::plugin::player::JavaMinecraftVersion::V1142,
        JavaMinecraftVersion::V_1_14_3 => puffkin::plugin::player::JavaMinecraftVersion::V1143,
        JavaMinecraftVersion::V_1_14_4 => puffkin::plugin::player::JavaMinecraftVersion::V1144,
        JavaMinecraftVersion::V_1_15 => puffkin::plugin::player::JavaMinecraftVersion::V115,
        JavaMinecraftVersion::V_1_15_1 => puffkin::plugin::player::JavaMinecraftVersion::V1151,
        JavaMinecraftVersion::V_1_15_2 => puffkin::plugin::player::JavaMinecraftVersion::V1152,
        JavaMinecraftVersion::V_1_16 => puffkin::plugin::player::JavaMinecraftVersion::V116,
        JavaMinecraftVersion::V_1_16_1 => puffkin::plugin::player::JavaMinecraftVersion::V1161,
        JavaMinecraftVersion::V_1_16_2 => puffkin::plugin::player::JavaMinecraftVersion::V1162,
        JavaMinecraftVersion::V_1_16_3 => puffkin::plugin::player::JavaMinecraftVersion::V1163,
        JavaMinecraftVersion::V_1_16_4 => puffkin::plugin::player::JavaMinecraftVersion::V1164,
        JavaMinecraftVersion::V_1_17 => puffkin::plugin::player::JavaMinecraftVersion::V117,
        JavaMinecraftVersion::V_1_17_1 => puffkin::plugin::player::JavaMinecraftVersion::V1171,
        JavaMinecraftVersion::V_1_18 => puffkin::plugin::player::JavaMinecraftVersion::V118,
        JavaMinecraftVersion::V_1_18_2 => puffkin::plugin::player::JavaMinecraftVersion::V1182,
        JavaMinecraftVersion::V_1_19 => puffkin::plugin::player::JavaMinecraftVersion::V119,
        JavaMinecraftVersion::V_1_19_1 => puffkin::plugin::player::JavaMinecraftVersion::V1191,
        JavaMinecraftVersion::V_1_19_3 => puffkin::plugin::player::JavaMinecraftVersion::V1193,
        JavaMinecraftVersion::V_1_19_4 => puffkin::plugin::player::JavaMinecraftVersion::V1194,
        JavaMinecraftVersion::V_1_20 => puffkin::plugin::player::JavaMinecraftVersion::V120,
        JavaMinecraftVersion::V_1_20_2 => puffkin::plugin::player::JavaMinecraftVersion::V1202,
        JavaMinecraftVersion::V_1_20_3 => puffkin::plugin::player::JavaMinecraftVersion::V1203,
        JavaMinecraftVersion::V_1_20_5 => puffkin::plugin::player::JavaMinecraftVersion::V1205,
        JavaMinecraftVersion::V_1_21 => puffkin::plugin::player::JavaMinecraftVersion::V121,
        JavaMinecraftVersion::V_1_21_2 => puffkin::plugin::player::JavaMinecraftVersion::V1212,
        JavaMinecraftVersion::V_1_21_4 => puffkin::plugin::player::JavaMinecraftVersion::V1214,
        JavaMinecraftVersion::V_1_21_5 => puffkin::plugin::player::JavaMinecraftVersion::V1215,
        JavaMinecraftVersion::V_1_21_6 => puffkin::plugin::player::JavaMinecraftVersion::V1216,
        JavaMinecraftVersion::V_1_21_7 => puffkin::plugin::player::JavaMinecraftVersion::V1217,
        JavaMinecraftVersion::V_1_21_9 => puffkin::plugin::player::JavaMinecraftVersion::V1219,
        JavaMinecraftVersion::V_1_21_11 => puffkin::plugin::player::JavaMinecraftVersion::V12111,
        JavaMinecraftVersion::V_26_1 => puffkin::plugin::player::JavaMinecraftVersion::V261,
        JavaMinecraftVersion::V_26_2 => puffkin::plugin::player::JavaMinecraftVersion::V262,
        JavaMinecraftVersion::V_26_3 => puffkin::plugin::player::JavaMinecraftVersion::V263,
        // A new enum case would keep plugins built against 0.2.1 from loading.
        JavaMinecraftVersion::V_26_4 | JavaMinecraftVersion::V_26_4_1 => {
            puffkin::plugin::player::JavaMinecraftVersion::V264
        }
        JavaMinecraftVersion::Unknown => puffkin::plugin::player::JavaMinecraftVersion::Unknown,
    }
}

pub(crate) const fn from_wasm_java_version(
    version: puffkin::plugin::player::JavaMinecraftVersion,
) -> JavaMinecraftVersion {
    match version {
        puffkin::plugin::player::JavaMinecraftVersion::V172 => JavaMinecraftVersion::V_1_7_2,
        puffkin::plugin::player::JavaMinecraftVersion::V176 => JavaMinecraftVersion::V_1_7_6,
        puffkin::plugin::player::JavaMinecraftVersion::V18 => JavaMinecraftVersion::V_1_8,
        puffkin::plugin::player::JavaMinecraftVersion::V19 => JavaMinecraftVersion::V_1_9,
        puffkin::plugin::player::JavaMinecraftVersion::V191 => JavaMinecraftVersion::V_1_9_1,
        puffkin::plugin::player::JavaMinecraftVersion::V192 => JavaMinecraftVersion::V_1_9_2,
        puffkin::plugin::player::JavaMinecraftVersion::V193 => JavaMinecraftVersion::V_1_9_3,
        puffkin::plugin::player::JavaMinecraftVersion::V110 => JavaMinecraftVersion::V_1_10,
        puffkin::plugin::player::JavaMinecraftVersion::V111 => JavaMinecraftVersion::V_1_11,
        puffkin::plugin::player::JavaMinecraftVersion::V1111 => JavaMinecraftVersion::V_1_11_1,
        puffkin::plugin::player::JavaMinecraftVersion::V112 => JavaMinecraftVersion::V_1_12,
        puffkin::plugin::player::JavaMinecraftVersion::V1121 => JavaMinecraftVersion::V_1_12_1,
        puffkin::plugin::player::JavaMinecraftVersion::V1122 => JavaMinecraftVersion::V_1_12_2,
        puffkin::plugin::player::JavaMinecraftVersion::V113 => JavaMinecraftVersion::V_1_13,
        puffkin::plugin::player::JavaMinecraftVersion::V1131 => JavaMinecraftVersion::V_1_13_1,
        puffkin::plugin::player::JavaMinecraftVersion::V1132 => JavaMinecraftVersion::V_1_13_2,
        puffkin::plugin::player::JavaMinecraftVersion::V114 => JavaMinecraftVersion::V_1_14,
        puffkin::plugin::player::JavaMinecraftVersion::V1141 => JavaMinecraftVersion::V_1_14_1,
        puffkin::plugin::player::JavaMinecraftVersion::V1142 => JavaMinecraftVersion::V_1_14_2,
        puffkin::plugin::player::JavaMinecraftVersion::V1143 => JavaMinecraftVersion::V_1_14_3,
        puffkin::plugin::player::JavaMinecraftVersion::V1144 => JavaMinecraftVersion::V_1_14_4,
        puffkin::plugin::player::JavaMinecraftVersion::V115 => JavaMinecraftVersion::V_1_15,
        puffkin::plugin::player::JavaMinecraftVersion::V1151 => JavaMinecraftVersion::V_1_15_1,
        puffkin::plugin::player::JavaMinecraftVersion::V1152 => JavaMinecraftVersion::V_1_15_2,
        puffkin::plugin::player::JavaMinecraftVersion::V116 => JavaMinecraftVersion::V_1_16,
        puffkin::plugin::player::JavaMinecraftVersion::V1161 => JavaMinecraftVersion::V_1_16_1,
        puffkin::plugin::player::JavaMinecraftVersion::V1162 => JavaMinecraftVersion::V_1_16_2,
        puffkin::plugin::player::JavaMinecraftVersion::V1163 => JavaMinecraftVersion::V_1_16_3,
        puffkin::plugin::player::JavaMinecraftVersion::V1164 => JavaMinecraftVersion::V_1_16_4,
        puffkin::plugin::player::JavaMinecraftVersion::V117 => JavaMinecraftVersion::V_1_17,
        puffkin::plugin::player::JavaMinecraftVersion::V1171 => JavaMinecraftVersion::V_1_17_1,
        puffkin::plugin::player::JavaMinecraftVersion::V118 => JavaMinecraftVersion::V_1_18,
        puffkin::plugin::player::JavaMinecraftVersion::V1182 => JavaMinecraftVersion::V_1_18_2,
        puffkin::plugin::player::JavaMinecraftVersion::V119 => JavaMinecraftVersion::V_1_19,
        puffkin::plugin::player::JavaMinecraftVersion::V1191 => JavaMinecraftVersion::V_1_19_1,
        puffkin::plugin::player::JavaMinecraftVersion::V1193 => JavaMinecraftVersion::V_1_19_3,
        puffkin::plugin::player::JavaMinecraftVersion::V1194 => JavaMinecraftVersion::V_1_19_4,
        puffkin::plugin::player::JavaMinecraftVersion::V120 => JavaMinecraftVersion::V_1_20,
        puffkin::plugin::player::JavaMinecraftVersion::V1202 => JavaMinecraftVersion::V_1_20_2,
        puffkin::plugin::player::JavaMinecraftVersion::V1203 => JavaMinecraftVersion::V_1_20_3,
        puffkin::plugin::player::JavaMinecraftVersion::V1205 => JavaMinecraftVersion::V_1_20_5,
        puffkin::plugin::player::JavaMinecraftVersion::V121 => JavaMinecraftVersion::V_1_21,
        puffkin::plugin::player::JavaMinecraftVersion::V1212 => JavaMinecraftVersion::V_1_21_2,
        puffkin::plugin::player::JavaMinecraftVersion::V1214 => JavaMinecraftVersion::V_1_21_4,
        puffkin::plugin::player::JavaMinecraftVersion::V1215 => JavaMinecraftVersion::V_1_21_5,
        puffkin::plugin::player::JavaMinecraftVersion::V1216 => JavaMinecraftVersion::V_1_21_6,
        puffkin::plugin::player::JavaMinecraftVersion::V1217 => JavaMinecraftVersion::V_1_21_7,
        puffkin::plugin::player::JavaMinecraftVersion::V1219 => JavaMinecraftVersion::V_1_21_9,
        puffkin::plugin::player::JavaMinecraftVersion::V12111 => JavaMinecraftVersion::V_1_21_11,
        puffkin::plugin::player::JavaMinecraftVersion::V261 => JavaMinecraftVersion::V_26_1,
        puffkin::plugin::player::JavaMinecraftVersion::V262 => JavaMinecraftVersion::V_26_2,
        puffkin::plugin::player::JavaMinecraftVersion::V263 => JavaMinecraftVersion::V_26_3,
        puffkin::plugin::player::JavaMinecraftVersion::V264 => JavaMinecraftVersion::V_26_4_1,
        puffkin::plugin::player::JavaMinecraftVersion::Unknown => JavaMinecraftVersion::Unknown,
    }
}

pub(crate) const fn to_wasm_bedrock_version(
    version: BedrockMinecraftVersion,
) -> puffkin::plugin::player::BedrockMinecraftVersion {
    match version {
        BedrockMinecraftVersion::V_1_21 => puffkin::plugin::player::BedrockMinecraftVersion::V121,
        BedrockMinecraftVersion::V_1_26_51 => {
            puffkin::plugin::player::BedrockMinecraftVersion::V12651
        }
        BedrockMinecraftVersion::V_1_26_60 => {
            puffkin::plugin::player::BedrockMinecraftVersion::V12660
        }
        BedrockMinecraftVersion::V_1_26_70 => {
            puffkin::plugin::player::BedrockMinecraftVersion::V12670
        }
        BedrockMinecraftVersion::Unknown => {
            puffkin::plugin::player::BedrockMinecraftVersion::Unknown
        }
    }
}

const fn to_wasm_chat_mode(
    mode: &puffkin_core::entity::player::ChatMode,
) -> puffkin::plugin::player::ChatMode {
    match mode {
        puffkin_core::entity::player::ChatMode::Enabled => {
            puffkin::plugin::player::ChatMode::Enabled
        }
        puffkin_core::entity::player::ChatMode::CommandsOnly => {
            puffkin::plugin::player::ChatMode::CommandsOnly
        }
        puffkin_core::entity::player::ChatMode::Hidden => puffkin::plugin::player::ChatMode::Hidden,
    }
}

#[must_use]
pub const fn to_wit_statistic_category(
    category: puffkin_data::statistic::StatisticCategory,
) -> WitStatisticCategory {
    match category {
        puffkin_data::statistic::StatisticCategory::Mined => WitStatisticCategory::Mined,
        puffkin_data::statistic::StatisticCategory::Crafted => WitStatisticCategory::Crafted,
        puffkin_data::statistic::StatisticCategory::Used => WitStatisticCategory::Used,
        puffkin_data::statistic::StatisticCategory::Broken => WitStatisticCategory::Broken,
        puffkin_data::statistic::StatisticCategory::PickedUp => WitStatisticCategory::PickedUp,
        puffkin_data::statistic::StatisticCategory::Dropped => WitStatisticCategory::Dropped,
        puffkin_data::statistic::StatisticCategory::Killed => WitStatisticCategory::Killed,
        puffkin_data::statistic::StatisticCategory::KilledBy => WitStatisticCategory::KilledBy,
        puffkin_data::statistic::StatisticCategory::Custom => WitStatisticCategory::Custom,
    }
}

#[must_use]
pub const fn from_wit_statistic_category(
    wit: WitStatisticCategory,
) -> puffkin_data::statistic::StatisticCategory {
    match wit {
        WitStatisticCategory::Mined => puffkin_data::statistic::StatisticCategory::Mined,
        WitStatisticCategory::Crafted => puffkin_data::statistic::StatisticCategory::Crafted,
        WitStatisticCategory::Used => puffkin_data::statistic::StatisticCategory::Used,
        WitStatisticCategory::Broken => puffkin_data::statistic::StatisticCategory::Broken,
        WitStatisticCategory::PickedUp => puffkin_data::statistic::StatisticCategory::PickedUp,
        WitStatisticCategory::Dropped => puffkin_data::statistic::StatisticCategory::Dropped,
        WitStatisticCategory::Killed => puffkin_data::statistic::StatisticCategory::Killed,
        WitStatisticCategory::KilledBy => puffkin_data::statistic::StatisticCategory::KilledBy,
        WitStatisticCategory::Custom => puffkin_data::statistic::StatisticCategory::Custom,
    }
}

#[must_use]
pub const fn to_wit_custom_statistic(
    stat: puffkin_data::statistic::CustomStatistic,
) -> WitCustomStatistic {
    // SAFETY: WitCustomStatistic is generated in the same numerical order as CustomStatistic
    unsafe { std::mem::transmute(stat as u8) }
}

#[must_use]
pub fn from_wit_custom_statistic(
    wit: WitCustomStatistic,
) -> puffkin_data::statistic::CustomStatistic {
    puffkin_data::statistic::CustomStatistic::from_i32(wit as i32)
        .unwrap_or(puffkin_data::statistic::CustomStatistic::PlayTime)
}

const fn to_wasm_bedrock_device_os(os: i32) -> puffkin::plugin::player::BedrockDeviceOs {
    match os {
        1 => puffkin::plugin::player::BedrockDeviceOs::Android,
        2 => puffkin::plugin::player::BedrockDeviceOs::Ios,
        3 => puffkin::plugin::player::BedrockDeviceOs::Osx,
        4 => puffkin::plugin::player::BedrockDeviceOs::Amazon,
        5 => puffkin::plugin::player::BedrockDeviceOs::GearVr,
        6 => puffkin::plugin::player::BedrockDeviceOs::HoloLens,
        7 => puffkin::plugin::player::BedrockDeviceOs::Windows10,
        8 => puffkin::plugin::player::BedrockDeviceOs::Win32,
        9 => puffkin::plugin::player::BedrockDeviceOs::Dedicated,
        10 => puffkin::plugin::player::BedrockDeviceOs::TvOs,
        11 => puffkin::plugin::player::BedrockDeviceOs::Playstation,
        12 => puffkin::plugin::player::BedrockDeviceOs::Nintendo,
        13 => puffkin::plugin::player::BedrockDeviceOs::Xbox,
        14 => puffkin::plugin::player::BedrockDeviceOs::WindowsPhone,
        15 => puffkin::plugin::player::BedrockDeviceOs::Linux,
        _ => puffkin::plugin::player::BedrockDeviceOs::Unknown,
    }
}

const fn to_wasm_bedrock_input_mode(mode: i32) -> puffkin::plugin::player::BedrockInputMode {
    match mode {
        1 => puffkin::plugin::player::BedrockInputMode::Mouse,
        2 => puffkin::plugin::player::BedrockInputMode::Touch,
        3 => puffkin::plugin::player::BedrockInputMode::GamePad,
        4 => puffkin::plugin::player::BedrockInputMode::MotionController,
        _ => puffkin::plugin::player::BedrockInputMode::Unknown,
    }
}

const fn to_wasm_bedrock_ui_profile(profile: i32) -> puffkin::plugin::player::BedrockUiProfile {
    match profile {
        0 => puffkin::plugin::player::BedrockUiProfile::Classic,
        1 => puffkin::plugin::player::BedrockUiProfile::Pocket,
        _ => puffkin::plugin::player::BedrockUiProfile::Unknown,
    }
}

const fn to_wasm_bedrock_graphics_mode(mode: i32) -> puffkin::plugin::player::BedrockGraphicsMode {
    match mode {
        0 => puffkin::plugin::player::BedrockGraphicsMode::Simple,
        1 => puffkin::plugin::player::BedrockGraphicsMode::Fancy,
        2 => puffkin::plugin::player::BedrockGraphicsMode::RayTraced,
        _ => puffkin::plugin::player::BedrockGraphicsMode::Unknown,
    }
}

const fn from_wasm_bedrock_ability(
    ability: puffkin::plugin::player::BedrockAbility,
) -> puffkin_protocol::bedrock::client::update_abilities::Ability {
    match ability {
        puffkin::plugin::player::BedrockAbility::Build => {
            puffkin_protocol::bedrock::client::update_abilities::Ability::Build
        }
        puffkin::plugin::player::BedrockAbility::Mine => {
            puffkin_protocol::bedrock::client::update_abilities::Ability::Mine
        }
        puffkin::plugin::player::BedrockAbility::DoorsAndSwitches => {
            puffkin_protocol::bedrock::client::update_abilities::Ability::DoorsAndSwitches
        }
        puffkin::plugin::player::BedrockAbility::OpenContainers => {
            puffkin_protocol::bedrock::client::update_abilities::Ability::OpenContainers
        }
        puffkin::plugin::player::BedrockAbility::AttackPlayers => {
            puffkin_protocol::bedrock::client::update_abilities::Ability::AttackPlayers
        }
        puffkin::plugin::player::BedrockAbility::AttackMobs => {
            puffkin_protocol::bedrock::client::update_abilities::Ability::AttackMobs
        }
        puffkin::plugin::player::BedrockAbility::OperatorCommands => {
            puffkin_protocol::bedrock::client::update_abilities::Ability::OperatorCommands
        }
        puffkin::plugin::player::BedrockAbility::Teleport => {
            puffkin_protocol::bedrock::client::update_abilities::Ability::Teleport
        }
        puffkin::plugin::player::BedrockAbility::Invulnerable => {
            puffkin_protocol::bedrock::client::update_abilities::Ability::Invulnerable
        }
        puffkin::plugin::player::BedrockAbility::Flying => {
            puffkin_protocol::bedrock::client::update_abilities::Ability::Flying
        }
        puffkin::plugin::player::BedrockAbility::MayFly => {
            puffkin_protocol::bedrock::client::update_abilities::Ability::MayFly
        }
        puffkin::plugin::player::BedrockAbility::Instabuild => {
            puffkin_protocol::bedrock::client::update_abilities::Ability::Instabuild
        }
        puffkin::plugin::player::BedrockAbility::Lightning => {
            puffkin_protocol::bedrock::client::update_abilities::Ability::Lightning
        }
        puffkin::plugin::player::BedrockAbility::FlySpeed => {
            puffkin_protocol::bedrock::client::update_abilities::Ability::FlySpeed
        }
        puffkin::plugin::player::BedrockAbility::WalkSpeed => {
            puffkin_protocol::bedrock::client::update_abilities::Ability::WalkSpeed
        }
        puffkin::plugin::player::BedrockAbility::Muted => {
            puffkin_protocol::bedrock::client::update_abilities::Ability::Muted
        }
        puffkin::plugin::player::BedrockAbility::WorldBuilder => {
            puffkin_protocol::bedrock::client::update_abilities::Ability::WorldBuilder
        }
        puffkin::plugin::player::BedrockAbility::NoClip => {
            puffkin_protocol::bedrock::client::update_abilities::Ability::NoClip
        }
        puffkin::plugin::player::BedrockAbility::PrivilegedBuilder => {
            puffkin_protocol::bedrock::client::update_abilities::Ability::PrivilegedBuilder
        }
        puffkin::plugin::player::BedrockAbility::VerticalFlySpeed => {
            puffkin_protocol::bedrock::client::update_abilities::Ability::VerticalFlySpeed
        }
    }
}

#[allow(clippy::too_many_lines)]
const fn from_wasm_bedrock_status_flag(flag: puffkin::plugin::player::BedrockStatusFlag) -> u32 {
    use puffkin_protocol::bedrock::client::set_actor_data::entity_data_flag;
    match flag {
        puffkin::plugin::player::BedrockStatusFlag::OnFire => entity_data_flag::ON_FIRE,
        puffkin::plugin::player::BedrockStatusFlag::Sneaking => entity_data_flag::SNEAKING,
        puffkin::plugin::player::BedrockStatusFlag::Riding => entity_data_flag::RIDING,
        puffkin::plugin::player::BedrockStatusFlag::Sprinting => entity_data_flag::SPRINTING,
        puffkin::plugin::player::BedrockStatusFlag::UsingItem => entity_data_flag::USING_ITEM,
        puffkin::plugin::player::BedrockStatusFlag::Invisible => entity_data_flag::INVISIBLE,
        puffkin::plugin::player::BedrockStatusFlag::Tempted => entity_data_flag::TEMPTED,
        puffkin::plugin::player::BedrockStatusFlag::InLove => entity_data_flag::IN_LOVE,
        puffkin::plugin::player::BedrockStatusFlag::Saddled => entity_data_flag::SADDLED,
        puffkin::plugin::player::BedrockStatusFlag::Powered => entity_data_flag::POWERED,
        puffkin::plugin::player::BedrockStatusFlag::Ignited => entity_data_flag::IGNITED,
        puffkin::plugin::player::BedrockStatusFlag::Baby => entity_data_flag::BABY,
        puffkin::plugin::player::BedrockStatusFlag::Converting => entity_data_flag::CONVERTING,
        puffkin::plugin::player::BedrockStatusFlag::Critical => entity_data_flag::CRITICAL,
        puffkin::plugin::player::BedrockStatusFlag::ShowName => entity_data_flag::SHOW_NAME,
        puffkin::plugin::player::BedrockStatusFlag::AlwaysShowName => {
            entity_data_flag::ALWAYS_SHOW_NAME
        }
        puffkin::plugin::player::BedrockStatusFlag::NoAi => entity_data_flag::NO_AI,
        puffkin::plugin::player::BedrockStatusFlag::Silent => entity_data_flag::SILENT,
        puffkin::plugin::player::BedrockStatusFlag::WallClimbing => entity_data_flag::WALL_CLIMBING,
        puffkin::plugin::player::BedrockStatusFlag::Climb => entity_data_flag::CLIMB,
        puffkin::plugin::player::BedrockStatusFlag::Swim => entity_data_flag::SWIM,
        puffkin::plugin::player::BedrockStatusFlag::Fly => entity_data_flag::FLY,
        puffkin::plugin::player::BedrockStatusFlag::Walk => entity_data_flag::WALK,
        puffkin::plugin::player::BedrockStatusFlag::Resting => entity_data_flag::RESTING,
        puffkin::plugin::player::BedrockStatusFlag::Sitting => entity_data_flag::SITTING,
        puffkin::plugin::player::BedrockStatusFlag::Angry => entity_data_flag::ANGRY,
        puffkin::plugin::player::BedrockStatusFlag::Interested => entity_data_flag::INTERESTED,
        puffkin::plugin::player::BedrockStatusFlag::Charged => entity_data_flag::CHARGED,
        puffkin::plugin::player::BedrockStatusFlag::Tamed => entity_data_flag::TAMED,
        puffkin::plugin::player::BedrockStatusFlag::Orphaned => entity_data_flag::ORPHANED,
        puffkin::plugin::player::BedrockStatusFlag::Leashed => entity_data_flag::LEASHED,
        puffkin::plugin::player::BedrockStatusFlag::Sheared => entity_data_flag::SHEARED,
        puffkin::plugin::player::BedrockStatusFlag::Gliding => entity_data_flag::GLIDING,
        puffkin::plugin::player::BedrockStatusFlag::Elder => entity_data_flag::ELDER,
        puffkin::plugin::player::BedrockStatusFlag::Moving => entity_data_flag::MOVING,
        puffkin::plugin::player::BedrockStatusFlag::Breathing => entity_data_flag::BREATHING,
        puffkin::plugin::player::BedrockStatusFlag::Chested => entity_data_flag::CHESTED,
        puffkin::plugin::player::BedrockStatusFlag::Stackable => entity_data_flag::STACKABLE,
        puffkin::plugin::player::BedrockStatusFlag::ShowBottom => entity_data_flag::SHOW_BOTTOM,
        puffkin::plugin::player::BedrockStatusFlag::Standing => entity_data_flag::STANDING,
        puffkin::plugin::player::BedrockStatusFlag::Shaking => entity_data_flag::SHAKING,
        puffkin::plugin::player::BedrockStatusFlag::Idling => entity_data_flag::IDLING,
        puffkin::plugin::player::BedrockStatusFlag::Casting => entity_data_flag::CASTING,
        puffkin::plugin::player::BedrockStatusFlag::Charging => entity_data_flag::CHARGING,
        puffkin::plugin::player::BedrockStatusFlag::KeyboardControlled => {
            entity_data_flag::KEYBOARD_CONTROLLED
        }
        puffkin::plugin::player::BedrockStatusFlag::PowerJump => entity_data_flag::POWER_JUMP,
        puffkin::plugin::player::BedrockStatusFlag::Dash => entity_data_flag::DASH,
        puffkin::plugin::player::BedrockStatusFlag::Lingering => entity_data_flag::LINGERING,
        puffkin::plugin::player::BedrockStatusFlag::HasCollision => entity_data_flag::HAS_COLLISION,
        puffkin::plugin::player::BedrockStatusFlag::HasGravity => entity_data_flag::HAS_GRAVITY,
        puffkin::plugin::player::BedrockStatusFlag::FireImmune => entity_data_flag::FIRE_IMMUNE,
        puffkin::plugin::player::BedrockStatusFlag::Dancing => entity_data_flag::DANCING,
        puffkin::plugin::player::BedrockStatusFlag::Enchanted => entity_data_flag::ENCHANTED,
        puffkin::plugin::player::BedrockStatusFlag::ReturnTrident => {
            entity_data_flag::RETURN_TRIDENT
        }
        puffkin::plugin::player::BedrockStatusFlag::ContainerPrivate => {
            entity_data_flag::CONTAINER_PRIVATE
        }
        puffkin::plugin::player::BedrockStatusFlag::Transforming => entity_data_flag::TRANSFORMING,
        puffkin::plugin::player::BedrockStatusFlag::DamageNearbyMobs => {
            entity_data_flag::DAMAGE_NEARBY_MOBS
        }
        puffkin::plugin::player::BedrockStatusFlag::Swimming => entity_data_flag::SWIMMING,
        puffkin::plugin::player::BedrockStatusFlag::Bribed => entity_data_flag::BRIBED,
        puffkin::plugin::player::BedrockStatusFlag::Pregnant => entity_data_flag::PREGNANT,
        puffkin::plugin::player::BedrockStatusFlag::LayingEgg => entity_data_flag::LAYING_EGG,
        puffkin::plugin::player::BedrockStatusFlag::PassengerCanPick => {
            entity_data_flag::PASSENGER_CAN_PICK
        }
        puffkin::plugin::player::BedrockStatusFlag::TransitionSitting => {
            entity_data_flag::TRANSITION_SITTING
        }
        puffkin::plugin::player::BedrockStatusFlag::Eating => entity_data_flag::EATING,
        puffkin::plugin::player::BedrockStatusFlag::LayingDown => entity_data_flag::LAYING_DOWN,
        puffkin::plugin::player::BedrockStatusFlag::Sneezing => entity_data_flag::SNEEZING,
        puffkin::plugin::player::BedrockStatusFlag::Trusting => entity_data_flag::TRUSTING,
        puffkin::plugin::player::BedrockStatusFlag::Rolling => entity_data_flag::ROLLING,
        puffkin::plugin::player::BedrockStatusFlag::Scared => entity_data_flag::SCARED,
        puffkin::plugin::player::BedrockStatusFlag::InScaffolding => {
            entity_data_flag::IN_SCAFFOLDING
        }
        puffkin::plugin::player::BedrockStatusFlag::OverScaffolding => {
            entity_data_flag::OVER_SCAFFOLDING
        }
        puffkin::plugin::player::BedrockStatusFlag::DescendThroughBlock => {
            entity_data_flag::DESCEND_THROUGH_BLOCK
        }
        puffkin::plugin::player::BedrockStatusFlag::Blocking => entity_data_flag::BLOCKING,
        puffkin::plugin::player::BedrockStatusFlag::TransitionBlocking => {
            entity_data_flag::TRANSITION_BLOCKING
        }
        puffkin::plugin::player::BedrockStatusFlag::BlockedUsingShield => {
            entity_data_flag::BLOCKED_USING_SHIELD
        }
        puffkin::plugin::player::BedrockStatusFlag::BlockedUsingDamagedShield => {
            entity_data_flag::BLOCKED_USING_DAMAGED_SHIELD
        }
        puffkin::plugin::player::BedrockStatusFlag::Sleeping => entity_data_flag::SLEEPING,
        puffkin::plugin::player::BedrockStatusFlag::WantsToWake => entity_data_flag::WANTS_TO_WAKE,
        puffkin::plugin::player::BedrockStatusFlag::TradeInterest => {
            entity_data_flag::TRADE_INTEREST
        }
        puffkin::plugin::player::BedrockStatusFlag::DoorBreaker => entity_data_flag::DOOR_BREAKER,
        puffkin::plugin::player::BedrockStatusFlag::BreakingObstruction => {
            entity_data_flag::BREAKING_OBSTRUCTION
        }
        puffkin::plugin::player::BedrockStatusFlag::DoorOpener => entity_data_flag::DOOR_OPENER,
        puffkin::plugin::player::BedrockStatusFlag::Captain => entity_data_flag::CAPTAIN,
        puffkin::plugin::player::BedrockStatusFlag::Stunned => entity_data_flag::STUNNED,
        puffkin::plugin::player::BedrockStatusFlag::Roaring => entity_data_flag::ROARING,
        puffkin::plugin::player::BedrockStatusFlag::DelayedAttack => {
            entity_data_flag::DELAYED_ATTACK
        }
        puffkin::plugin::player::BedrockStatusFlag::AvoidingMobs => entity_data_flag::AVOIDING_MOBS,
        puffkin::plugin::player::BedrockStatusFlag::AvoidingBlock => {
            entity_data_flag::AVOIDING_BLOCK
        }
        puffkin::plugin::player::BedrockStatusFlag::FacingTargetToRangeAttack => {
            entity_data_flag::FACING_TARGET_TO_RANGE_ATTACK
        }
        puffkin::plugin::player::BedrockStatusFlag::HiddenWhenInvisible => {
            entity_data_flag::HIDDEN_WHEN_INVISIBLE
        }
        puffkin::plugin::player::BedrockStatusFlag::InUi => entity_data_flag::IN_UI,
        puffkin::plugin::player::BedrockStatusFlag::Stalking => entity_data_flag::STALKING,
        puffkin::plugin::player::BedrockStatusFlag::Emoting => entity_data_flag::EMOTING,
        puffkin::plugin::player::BedrockStatusFlag::Celebrating => entity_data_flag::CELEBRATING,
        puffkin::plugin::player::BedrockStatusFlag::Admiring => entity_data_flag::ADMIRING,
        puffkin::plugin::player::BedrockStatusFlag::CelebratingSpecial => {
            entity_data_flag::CELEBRATING_SPECIAL
        }
        puffkin::plugin::player::BedrockStatusFlag::OutOfControl => {
            entity_data_flag::OUT_OF_CONTROL
        }
        puffkin::plugin::player::BedrockStatusFlag::RamAttack => entity_data_flag::RAM_ATTACK,
        puffkin::plugin::player::BedrockStatusFlag::PlayingDead => entity_data_flag::PLAYING_DEAD,
        puffkin::plugin::player::BedrockStatusFlag::InAscendingBlock => {
            entity_data_flag::IN_ASCENDING_BLOCK
        }
        puffkin::plugin::player::BedrockStatusFlag::OverDescendingBlock => {
            entity_data_flag::OVER_DESCENDING_BLOCK
        }
        puffkin::plugin::player::BedrockStatusFlag::Croaking => entity_data_flag::CROAKING,
        puffkin::plugin::player::BedrockStatusFlag::DigestMob => entity_data_flag::DIGEST_MOB,
        puffkin::plugin::player::BedrockStatusFlag::JumpGoal => entity_data_flag::JUMP_GOAL,
        puffkin::plugin::player::BedrockStatusFlag::Emerging => entity_data_flag::EMERGING,
        puffkin::plugin::player::BedrockStatusFlag::Sniffing => entity_data_flag::SNIFFING,
        puffkin::plugin::player::BedrockStatusFlag::Digging => entity_data_flag::DIGGING,
        puffkin::plugin::player::BedrockStatusFlag::SonicBoom => entity_data_flag::SONIC_BOOM,
        puffkin::plugin::player::BedrockStatusFlag::HasDashTimeout => {
            entity_data_flag::HAS_DASH_TIMEOUT
        }
        puffkin::plugin::player::BedrockStatusFlag::PushTowardsClosestSpace => {
            entity_data_flag::PUSH_TOWARDS_CLOSEST_SPACE
        }
        puffkin::plugin::player::BedrockStatusFlag::Scenting => entity_data_flag::SCENTING,
        puffkin::plugin::player::BedrockStatusFlag::Rising => entity_data_flag::RISING,
        puffkin::plugin::player::BedrockStatusFlag::FeelingHappy => entity_data_flag::FEELING_HAPPY,
        puffkin::plugin::player::BedrockStatusFlag::Searching => entity_data_flag::SEARCHING,
        puffkin::plugin::player::BedrockStatusFlag::Crawling => entity_data_flag::CRAWLING,
        puffkin::plugin::player::BedrockStatusFlag::BodyRotationBlocked => {
            entity_data_flag::BODY_ROTATION_BLOCKED
        }
        puffkin::plugin::player::BedrockStatusFlag::RenderWhenInvisible => {
            entity_data_flag::RENDER_WHEN_INVISIBLE
        }
        puffkin::plugin::player::BedrockStatusFlag::BodyRotationAxisAligned => {
            entity_data_flag::BODY_ROTATION_AXIS_ALIGNED
        }
        puffkin::plugin::player::BedrockStatusFlag::Collidable => entity_data_flag::COLLIDABLE,
        puffkin::plugin::player::BedrockStatusFlag::WasdAirControlled => {
            entity_data_flag::WASD_AIR_CONTROLLED
        }
        puffkin::plugin::player::BedrockStatusFlag::DoesServerAuthOnlyDismount => {
            entity_data_flag::DOES_SERVER_AUTH_ONLY_DISMOUNT
        }
        puffkin::plugin::player::BedrockStatusFlag::BodyRotationAlwaysFollowsHead => {
            entity_data_flag::BODY_ROTATION_ALWAYS_FOLLOWS_HEAD
        }
        puffkin::plugin::player::BedrockStatusFlag::CanUseVerticalMovementAction => {
            entity_data_flag::CAN_USE_VERTICAL_MOVEMENT_ACTION
        }
        puffkin::plugin::player::BedrockStatusFlag::RotationLockedToVehicle => {
            entity_data_flag::ROTATION_LOCKED_TO_VEHICLE
        }
    }
}

pub(crate) fn text_component_from_resource(
    state: &PluginHostState,
    text: &Resource<puffkin::plugin::text::TextComponent>,
) -> puffkin_util::text::TextComponent {
    state
        .get(text)
        .expect("invalid text-component resource handle")
        .clone()
}

pub(crate) const fn to_wit_permission_level(
    level: PermissionLvl,
) -> puffkin::plugin::permission::PermissionLevel {
    match level {
        PermissionLvl::Zero => puffkin::plugin::permission::PermissionLevel::Zero,
        PermissionLvl::One => puffkin::plugin::permission::PermissionLevel::One,
        PermissionLvl::Two => puffkin::plugin::permission::PermissionLevel::Two,
        PermissionLvl::Three => puffkin::plugin::permission::PermissionLevel::Three,
        PermissionLvl::Four => puffkin::plugin::permission::PermissionLevel::Four,
    }
}

pub(crate) const fn from_wit_permission_level(
    level: puffkin::plugin::permission::PermissionLevel,
) -> PermissionLvl {
    match level {
        puffkin::plugin::permission::PermissionLevel::Zero => PermissionLvl::Zero,
        puffkin::plugin::permission::PermissionLevel::One => PermissionLvl::One,
        puffkin::plugin::permission::PermissionLevel::Two => PermissionLvl::Two,
        puffkin::plugin::permission::PermissionLevel::Three => PermissionLvl::Three,
        puffkin::plugin::permission::PermissionLevel::Four => PermissionLvl::Four,
    }
}

pub(crate) fn parse_ban_expiry(
    expires_at_utc: Option<String>,
    duration_seconds: Option<u64>,
) -> Option<time::OffsetDateTime> {
    if let Some(dur) = duration_seconds {
        let seconds = i64::try_from(dur).unwrap_or(i64::MAX);
        return Some(time::OffsetDateTime::now_utc() + time::Duration::seconds(seconds));
    }
    if let Some(s) = expires_at_utc {
        if s.eq_ignore_ascii_case("forever") || s.is_empty() {
            return None;
        }
        if let Ok(parsed) =
            time::OffsetDateTime::parse(&s, &time::format_description::well_known::Rfc3339)
        {
            return Some(parsed);
        }
        if let Ok(parsed) = time::OffsetDateTime::parse(
            &s,
            time::macros::format_description!(
                "[year]-[month]-[day] [hour]:[minute]:[second][offset_hour sign:mandatory]:[offset_minute]"
            ),
        ) {
            return Some(parsed);
        }
    }
    None
}

#[allow(clippy::too_many_lines)]
const fn from_wasm_bedrock_disconnect_reason(
    reason: puffkin::plugin::player::BedrockDisconnectReason,
) -> DisconnectReason {
    match reason {
        puffkin::plugin::player::BedrockDisconnectReason::Unknown => DisconnectReason::Unknown,
        puffkin::plugin::player::BedrockDisconnectReason::CantConnectNoInternet => {
            DisconnectReason::CantConnectNoInternet
        }
        puffkin::plugin::player::BedrockDisconnectReason::NoPermissions => {
            DisconnectReason::NoPermissions
        }
        puffkin::plugin::player::BedrockDisconnectReason::UnrecoverableError => {
            DisconnectReason::UnrecoverableError
        }
        puffkin::plugin::player::BedrockDisconnectReason::ThirdPartyBlocked => {
            DisconnectReason::ThirdPartyBlocked
        }
        puffkin::plugin::player::BedrockDisconnectReason::ThirdPartyNoInternet => {
            DisconnectReason::ThirdPartyNoInternet
        }
        puffkin::plugin::player::BedrockDisconnectReason::ThirdPartyBadIp => {
            DisconnectReason::ThirdPartyBadIP
        }
        puffkin::plugin::player::BedrockDisconnectReason::ThirdPartyNoServerOrServerLocked => {
            DisconnectReason::ThirdPartyNoServerOrServerLocked
        }
        puffkin::plugin::player::BedrockDisconnectReason::VersionMismatch => {
            DisconnectReason::VersionMismatch
        }
        puffkin::plugin::player::BedrockDisconnectReason::SkinIssue => DisconnectReason::SkinIssue,
        puffkin::plugin::player::BedrockDisconnectReason::InviteSessionNotFound => {
            DisconnectReason::InviteSessionNotFound
        }
        puffkin::plugin::player::BedrockDisconnectReason::EduLevelSettingsMissing => {
            DisconnectReason::EduLevelSettingsMissing
        }
        puffkin::plugin::player::BedrockDisconnectReason::LocalServerNotFound => {
            DisconnectReason::LocalServerNotFound
        }
        puffkin::plugin::player::BedrockDisconnectReason::LegacyDisconnect => {
            DisconnectReason::LegacyDisconnect
        }
        puffkin::plugin::player::BedrockDisconnectReason::UserLeaveGameAttempted => {
            DisconnectReason::UserLeaveGameAttempted
        }
        puffkin::plugin::player::BedrockDisconnectReason::PlatformLockedSkinsError => {
            DisconnectReason::PlatformLockedSkinsError
        }
        puffkin::plugin::player::BedrockDisconnectReason::RealmsWorldUnassigned => {
            DisconnectReason::RealmsWorldUnassigned
        }
        puffkin::plugin::player::BedrockDisconnectReason::RealmsServerCantConnect => {
            DisconnectReason::RealmsServerCantConnect
        }
        puffkin::plugin::player::BedrockDisconnectReason::RealmsServerHidden => {
            DisconnectReason::RealmsServerHidden
        }
        puffkin::plugin::player::BedrockDisconnectReason::RealmsServerDisabledBeta => {
            DisconnectReason::RealmsServerDisabledBeta
        }
        puffkin::plugin::player::BedrockDisconnectReason::RealmsServerDisabled => {
            DisconnectReason::RealmsServerDisabled
        }
        puffkin::plugin::player::BedrockDisconnectReason::CrossPlatformDisabled => {
            DisconnectReason::CrossPlatformDisabled
        }
        puffkin::plugin::player::BedrockDisconnectReason::CantConnect => {
            DisconnectReason::CantConnect
        }
        puffkin::plugin::player::BedrockDisconnectReason::SessionNotFound => {
            DisconnectReason::SessionNotFound
        }
        puffkin::plugin::player::BedrockDisconnectReason::ClientSettingsIncompatibleWithServer => {
            DisconnectReason::ClientSettingsIncompatibleWithServer
        }
        puffkin::plugin::player::BedrockDisconnectReason::ServerFull => {
            DisconnectReason::ServerFull
        }
        puffkin::plugin::player::BedrockDisconnectReason::InvalidPlatformSkin => {
            DisconnectReason::InvalidPlatformSkin
        }
        puffkin::plugin::player::BedrockDisconnectReason::EditionVersionMismatch => {
            DisconnectReason::EditionVersionMismatch
        }
        puffkin::plugin::player::BedrockDisconnectReason::EditionMismatch => {
            DisconnectReason::EditionMismatch
        }
        puffkin::plugin::player::BedrockDisconnectReason::LevelNewerThanExeVersion => {
            DisconnectReason::LevelNewerThanExeVersion
        }
        puffkin::plugin::player::BedrockDisconnectReason::NoFailOccurred => {
            DisconnectReason::NoFailOccurred
        }
        puffkin::plugin::player::BedrockDisconnectReason::BannedSkin => {
            DisconnectReason::BannedSkin
        }
        puffkin::plugin::player::BedrockDisconnectReason::Timeout => DisconnectReason::Timeout,
        puffkin::plugin::player::BedrockDisconnectReason::ServerNotFound => {
            DisconnectReason::ServerNotFound
        }
        puffkin::plugin::player::BedrockDisconnectReason::OutdatedServer => {
            DisconnectReason::OutdatedServer
        }
        puffkin::plugin::player::BedrockDisconnectReason::OutdatedClient => {
            DisconnectReason::OutdatedClient
        }
        puffkin::plugin::player::BedrockDisconnectReason::NoPremiumPlatform => {
            DisconnectReason::NoPremiumPlatform
        }
        puffkin::plugin::player::BedrockDisconnectReason::MultiplayerDisabled => {
            DisconnectReason::MultiplayerDisabled
        }
        puffkin::plugin::player::BedrockDisconnectReason::NoWifi => DisconnectReason::NoWiFi,
        puffkin::plugin::player::BedrockDisconnectReason::WorldCorruption => {
            DisconnectReason::WorldCorruption
        }
        puffkin::plugin::player::BedrockDisconnectReason::NoReason => DisconnectReason::NoReason,
        puffkin::plugin::player::BedrockDisconnectReason::Disconnected => {
            DisconnectReason::Disconnected
        }
        puffkin::plugin::player::BedrockDisconnectReason::InvalidPlayer => {
            DisconnectReason::InvalidPlayer
        }
        puffkin::plugin::player::BedrockDisconnectReason::LoggedInOtherLocation => {
            DisconnectReason::LoggedInOtherLocation
        }
        puffkin::plugin::player::BedrockDisconnectReason::ServerIdConflict => {
            DisconnectReason::ServerIdConflict
        }
        puffkin::plugin::player::BedrockDisconnectReason::NotAllowed => {
            DisconnectReason::NotAllowed
        }
        puffkin::plugin::player::BedrockDisconnectReason::NotAuthenticated => {
            DisconnectReason::NotAuthenticated
        }
        puffkin::plugin::player::BedrockDisconnectReason::InvalidTenant => {
            DisconnectReason::InvalidTenant
        }
        puffkin::plugin::player::BedrockDisconnectReason::UnknownPacket => {
            DisconnectReason::UnknownPacket
        }
        puffkin::plugin::player::BedrockDisconnectReason::UnexpectedPacket => {
            DisconnectReason::UnexpectedPacket
        }
        puffkin::plugin::player::BedrockDisconnectReason::InvalidCommandRequestPacket => {
            DisconnectReason::InvalidCommandRequestPacket
        }
        puffkin::plugin::player::BedrockDisconnectReason::HostSuspended => {
            DisconnectReason::HostSuspended
        }
        puffkin::plugin::player::BedrockDisconnectReason::LoginPacketNoRequest => {
            DisconnectReason::LoginPacketNoRequest
        }
        puffkin::plugin::player::BedrockDisconnectReason::LoginPacketNoCert => {
            DisconnectReason::LoginPacketNoCert
        }
        puffkin::plugin::player::BedrockDisconnectReason::MissingClient => {
            DisconnectReason::MissingClient
        }
        puffkin::plugin::player::BedrockDisconnectReason::Kicked => DisconnectReason::Kicked,
        puffkin::plugin::player::BedrockDisconnectReason::KickedForExploit => {
            DisconnectReason::KickedForExploit
        }
        puffkin::plugin::player::BedrockDisconnectReason::KickedForIdle => {
            DisconnectReason::KickedForIdle
        }
        puffkin::plugin::player::BedrockDisconnectReason::ResourcePackProblem => {
            DisconnectReason::ResourcePackProblem
        }
        puffkin::plugin::player::BedrockDisconnectReason::IncompatiblePack => {
            DisconnectReason::IncompatiblePack
        }
        puffkin::plugin::player::BedrockDisconnectReason::OutOfStorage => {
            DisconnectReason::OutOfStorage
        }
        puffkin::plugin::player::BedrockDisconnectReason::InvalidLevel => {
            DisconnectReason::InvalidLevel
        }
        puffkin::plugin::player::BedrockDisconnectReason::DisconnectPacket => {
            DisconnectReason::DisconnectPacket
        }
        puffkin::plugin::player::BedrockDisconnectReason::BlockMismatch => {
            DisconnectReason::BlockMismatch
        }
        puffkin::plugin::player::BedrockDisconnectReason::InvalidHeights => {
            DisconnectReason::InvalidHeights
        }
        puffkin::plugin::player::BedrockDisconnectReason::InvalidWidths => {
            DisconnectReason::InvalidWidths
        }
        puffkin::plugin::player::BedrockDisconnectReason::ConnectionLost => {
            DisconnectReason::ConnectionLost
        }
        puffkin::plugin::player::BedrockDisconnectReason::ZombieConnection => {
            DisconnectReason::ZombieConnection
        }
        puffkin::plugin::player::BedrockDisconnectReason::Shutdown => DisconnectReason::Shutdown,
        puffkin::plugin::player::BedrockDisconnectReason::ReasonNotSet => {
            DisconnectReason::ReasonNotSet
        }
        puffkin::plugin::player::BedrockDisconnectReason::LoadingStateTimeout => {
            DisconnectReason::LoadingStateTimeout
        }
        puffkin::plugin::player::BedrockDisconnectReason::ResourcePackLoadingFailed => {
            DisconnectReason::ResourcePackLoadingFailed
        }
        puffkin::plugin::player::BedrockDisconnectReason::SearchingForSessionLoadingScreenFailed => {
            DisconnectReason::SearchingForSessionLoadingScreenFailed
        }
        puffkin::plugin::player::BedrockDisconnectReason::NetherNetProtocolVersion => {
            DisconnectReason::NetherNetProtocolVersion
        }
        puffkin::plugin::player::BedrockDisconnectReason::SubsystemStatusError => {
            DisconnectReason::SubsystemStatusError
        }
        puffkin::plugin::player::BedrockDisconnectReason::EmptyAuthFromDiscovery => {
            DisconnectReason::EmptyAuthFromDiscovery
        }
        puffkin::plugin::player::BedrockDisconnectReason::EmptyUrlFromDiscovery => {
            DisconnectReason::EmptyUrlFromDiscovery
        }
        puffkin::plugin::player::BedrockDisconnectReason::ExpiredAuthFromDiscovery => {
            DisconnectReason::ExpiredAuthFromDiscovery
        }
        puffkin::plugin::player::BedrockDisconnectReason::UnknownSignalServiceSignInFailure => {
            DisconnectReason::UnknownSignalServiceSignInFailure
        }
        puffkin::plugin::player::BedrockDisconnectReason::XblJoinLobbyFailure => {
            DisconnectReason::XBLJoinLobbyFailure
        }
        puffkin::plugin::player::BedrockDisconnectReason::UnspecifiedClientInstanceDisconnection => {
            DisconnectReason::UnspecifiedClientInstanceDisconnection
        }
        puffkin::plugin::player::BedrockDisconnectReason::NetherNetSessionNotFound => {
            DisconnectReason::NetherNetSessionNotFound
        }
        puffkin::plugin::player::BedrockDisconnectReason::NetherNetCreatePeerConnection => {
            DisconnectReason::NetherNetCreatePeerConnection
        }
        puffkin::plugin::player::BedrockDisconnectReason::NetherNetIce => {
            DisconnectReason::NetherNetICE
        }
        puffkin::plugin::player::BedrockDisconnectReason::NetherNetConnectRequest => {
            DisconnectReason::NetherNetConnectRequest
        }
        puffkin::plugin::player::BedrockDisconnectReason::NetherNetConnectResponse => {
            DisconnectReason::NetherNetConnectResponse
        }
        puffkin::plugin::player::BedrockDisconnectReason::NetherNetNegotiationTimeout => {
            DisconnectReason::NetherNetNegotiationTimeout
        }
        puffkin::plugin::player::BedrockDisconnectReason::NetherNetInactivityTimeout => {
            DisconnectReason::NetherNetInactivityTimeout
        }
        puffkin::plugin::player::BedrockDisconnectReason::StaleConnectionBeingReplaced => {
            DisconnectReason::StaleConnectionBeingReplaced
        }
        puffkin::plugin::player::BedrockDisconnectReason::RealmsSessionNotFound => {
            DisconnectReason::RealmsSessionNotFound
        }
        puffkin::plugin::player::BedrockDisconnectReason::BadPacket => DisconnectReason::BadPacket,
        puffkin::plugin::player::BedrockDisconnectReason::NetherNetFailedToCreateOffer => {
            DisconnectReason::NetherNetFailedToCreateOffer
        }
        puffkin::plugin::player::BedrockDisconnectReason::NetherNetFailedToCreateAnswer => {
            DisconnectReason::NetherNetFailedToCreateAnswer
        }
        puffkin::plugin::player::BedrockDisconnectReason::NetherNetFailedToSetLocalDescription => {
            DisconnectReason::NetherNetFailedToSetLocalDescription
        }
        puffkin::plugin::player::BedrockDisconnectReason::NetherNetFailedToSetRemoteDescription => {
            DisconnectReason::NetherNetFailedToSetRemoteDescription
        }
        puffkin::plugin::player::BedrockDisconnectReason::NetherNetNegotiationTimeoutWaitingForResponse => {
            DisconnectReason::NetherNetNegotiationTimeoutWaitingForResponse
        }
        puffkin::plugin::player::BedrockDisconnectReason::NetherNetNegotiationTimeoutWaitingForAccept => {
            DisconnectReason::NetherNetNegotiationTimeoutWaitingForAccept
        }
        puffkin::plugin::player::BedrockDisconnectReason::NetherNetIncomingConnectionIgnored => {
            DisconnectReason::NetherNetIncomingConnectionIgnored
        }
        puffkin::plugin::player::BedrockDisconnectReason::NetherNetSignalingParsingFailure => {
            DisconnectReason::NetherNetSignalingParsingFailure
        }
        puffkin::plugin::player::BedrockDisconnectReason::NetherNetSignalingUnknownError => {
            DisconnectReason::NetherNetSignalingUnknownError
        }
        puffkin::plugin::player::BedrockDisconnectReason::NetherNetSignalingUnicastDeliveryFailed => {
            DisconnectReason::NetherNetSignalingUnicastDeliveryFailed
        }
        puffkin::plugin::player::BedrockDisconnectReason::NetherNetSignalingBroadcastDeliveryFailed => {
            DisconnectReason::NetherNetSignalingBroadcastDeliveryFailed
        }
        puffkin::plugin::player::BedrockDisconnectReason::NetherNetSignalingGenericDeliveryFailed => {
            DisconnectReason::NetherNetSignalingGenericDeliveryFailed
        }
        puffkin::plugin::player::BedrockDisconnectReason::EditorMismatchEditorWorld => {
            DisconnectReason::EditorMismatchEditorWorld
        }
        puffkin::plugin::player::BedrockDisconnectReason::EditorMismatchVanillaWorld => {
            DisconnectReason::EditorMismatchVanillaWorld
        }
        puffkin::plugin::player::BedrockDisconnectReason::WorldTransferNotPrimaryClient => {
            DisconnectReason::WorldTransferNotPrimaryClient
        }
        puffkin::plugin::player::BedrockDisconnectReason::RequestServerShutdown => {
            DisconnectReason::RequestServerShutdown
        }
        puffkin::plugin::player::BedrockDisconnectReason::ClientGameSetupCancelled => {
            DisconnectReason::ClientGameSetupCancelled
        }
        puffkin::plugin::player::BedrockDisconnectReason::ClientGameSetupFailed => {
            DisconnectReason::ClientGameSetupFailed
        }
        puffkin::plugin::player::BedrockDisconnectReason::NoVenue => DisconnectReason::NoVenue,
        puffkin::plugin::player::BedrockDisconnectReason::NetherNetSignalingSigninFailed => {
            DisconnectReason::NetherNetSignalingSigninFailed
        }
        puffkin::plugin::player::BedrockDisconnectReason::SessionAccessDenied => {
            DisconnectReason::SessionAccessDenied
        }
        puffkin::plugin::player::BedrockDisconnectReason::ServiceSigninIssue => {
            DisconnectReason::ServiceSigninIssue
        }
        puffkin::plugin::player::BedrockDisconnectReason::NetherNetNoSignalingChannel => {
            DisconnectReason::NetherNetNoSignalingChannel
        }
        puffkin::plugin::player::BedrockDisconnectReason::NetherNetNotLoggedIn => {
            DisconnectReason::NetherNetNotLoggedIn
        }
        puffkin::plugin::player::BedrockDisconnectReason::NetherNetClientSignalingError => {
            DisconnectReason::NetherNetClientSignalingError
        }
        puffkin::plugin::player::BedrockDisconnectReason::SubClientLoginDisabled => {
            DisconnectReason::SubClientLoginDisabled
        }
        puffkin::plugin::player::BedrockDisconnectReason::DeepLinkTryingToOpenDemoWorldWhileSignedIn => {
            DisconnectReason::DeepLinkTryingToOpenDemoWorldWhileSignedIn
        }
        puffkin::plugin::player::BedrockDisconnectReason::AsyncJoinTaskDenied => {
            DisconnectReason::AsyncJoinTaskDenied
        }
        puffkin::plugin::player::BedrockDisconnectReason::RealmsTimelineRequired => {
            DisconnectReason::RealmsTimelineRequired
        }
        puffkin::plugin::player::BedrockDisconnectReason::GuestWithoutHost => {
            DisconnectReason::GuestWithoutHost
        }
        puffkin::plugin::player::BedrockDisconnectReason::FailedToJoinExperience => {
            DisconnectReason::FailedToJoinExperience
        }
        puffkin::plugin::player::BedrockDisconnectReason::NetherNetDataChannelClosed => {
            DisconnectReason::NetherNetDataChannelClosed
        }
        puffkin::plugin::player::BedrockDisconnectReason::DiscoveryEnvironmentMismatch => {
            DisconnectReason::DiscoveryEnvironmentMismatch
        }
        puffkin::plugin::player::BedrockDisconnectReason::HostWithoutKeys => {
            DisconnectReason::HostWithoutKeys
        }
        puffkin::plugin::player::BedrockDisconnectReason::HostSignedOut => {
            DisconnectReason::HostSignedOut
        }
        puffkin::plugin::player::BedrockDisconnectReason::ScriptWatchdogException => {
            DisconnectReason::ScriptWatchdogException
        }
        puffkin::plugin::player::BedrockDisconnectReason::ScriptMemoryLimitExceeded => {
            DisconnectReason::ScriptMemoryLimitExceeded
        }
        puffkin::plugin::player::BedrockDisconnectReason::StorageLowDuringGameplay => {
            DisconnectReason::StorageLowDuringGameplay
        }
        puffkin::plugin::player::BedrockDisconnectReason::StorageFullDuringGameplay => {
            DisconnectReason::StorageFullDuringGameplay
        }
        puffkin::plugin::player::BedrockDisconnectReason::LevelStorageCorruption => {
            DisconnectReason::LevelStorageCorruption
        }
        puffkin::plugin::player::BedrockDisconnectReason::EditionMismatchVanillaToEdu => {
            DisconnectReason::EditionMismatchVanillaToEdu
        }
        puffkin::plugin::player::BedrockDisconnectReason::EditionMismatchEduToVanilla => {
            DisconnectReason::EditionMismatchEduToVanilla
        }
        puffkin::plugin::player::BedrockDisconnectReason::EditorMismatchEditorToVanilla => {
            DisconnectReason::EditorMismatchEditorToVanilla
        }
        puffkin::plugin::player::BedrockDisconnectReason::EditorMismatchVanillaToEditor => {
            DisconnectReason::EditorMismatchVanillaToEditor
        }
        puffkin::plugin::player::BedrockDisconnectReason::DenyListed => {
            DisconnectReason::DenyListed
        }
        puffkin::plugin::player::BedrockDisconnectReason::NonceMissing => {
            DisconnectReason::NonceMissing
        }
        puffkin::plugin::player::BedrockDisconnectReason::NonceNotFound => {
            DisconnectReason::NonceNotFound
        }
        puffkin::plugin::player::BedrockDisconnectReason::NonceExpired => {
            DisconnectReason::NonceExpired
        }
        puffkin::plugin::player::BedrockDisconnectReason::NonceNotValid => {
            DisconnectReason::NonceNotValid
        }
        puffkin::plugin::player::BedrockDisconnectReason::HostDisconnected => {
            DisconnectReason::HostDisconnected
        }
        puffkin::plugin::player::BedrockDisconnectReason::EditorJoinIntentPolicyFailure => {
            DisconnectReason::EditorJoinIntentPolicyFailure
        }
        puffkin::plugin::player::BedrockDisconnectReason::NetherNetIdentityNotAllowed => {
            DisconnectReason::NetherNetIdentityNotAllowed
        }
        puffkin::plugin::player::BedrockDisconnectReason::InvalidName => {
            DisconnectReason::InvalidName
        }
        puffkin::plugin::player::BedrockDisconnectReason::ExpiredToken => {
            DisconnectReason::ExpiredToken
        }
        puffkin::plugin::player::BedrockDisconnectReason::HostAcceptsNoTypeOfAuth => {
            DisconnectReason::HostAcceptsNoTypeOfAuth
        }
        puffkin::plugin::player::BedrockDisconnectReason::NotAuthenticatedFastFail => {
            DisconnectReason::NotAuthenticatedFastFail
        }
        puffkin::plugin::player::BedrockDisconnectReason::EditorNotAllowed => {
            DisconnectReason::EditorNotAllowed
        }
    }
}

impl puffkin::plugin::player::Host for PluginHostState {
    fn get_world_players(
        &mut self,
        world: Resource<puffkin::plugin::world::World>,
    ) -> wasmtime::Result<Vec<Resource<puffkin::plugin::player::Player>>> {
        let world = self.take(world)?;

        let mut players = Vec::new();
        for player in world.players.load().iter() {
            players.push(self.add(player.clone())?);
        }

        Ok(players)
    }

    fn show_particles(
        &mut self,
        world: Resource<puffkin::plugin::world::World>,
        shape: WitParticleShape,
        players: Option<Vec<Resource<Player>>>,
    ) -> wasmtime::Result<()> {
        let world = self.get(&world)?;
        let shape = ParticleShape {
            particle: from_wit_particle(shape.particle)?,
            options: shape.options,
            spread: shape.spread.into(),
            speed: shape.speed,
            count: shape.count,
            far: shape.far,
            places: shape.places.into_iter().map(Into::into).collect(),
        };
        let Some(players) = players else {
            world.show_particles(&shape, world.players.load().iter());
            return Ok(());
        };
        let players: Vec<_> = (players.iter())
            .map(|player| self.get(player))
            .collect::<wasmtime::Result<_>>()?;
        world.show_particles(&shape, players);
        Ok(())
    }
}
use crate::events::from_wasm_hand;
use puffkin_inventory::Clearable;
use puffkin_inventory::Inventory;
use puffkin_inventory::generic_container_screen_handler::GenericContainerScreenHandler;
use puffkin_inventory::player::ender_chest_inventory::EnderChestInventory;
use puffkin_protocol::codec::item_stack_seralizer::ItemStackSerializer;
use puffkin_protocol::java::client::play::CSetContainerSlot;

use crate::puffkin::plugin::item_stack::ItemStack as WitHostItemStack;

const fn screen_text(text: WitScreenText) -> ScreenText {
    match text {
        WitScreenText::ActionBar => ScreenText::ActionBar,
        WitScreenText::BossBar => ScreenText::BossBar,
        WitScreenText::TabListHeader => ScreenText::TabListHeader,
        WitScreenText::TabListFooter => ScreenText::TabListFooter,
    }
}

impl puffkin::plugin::player::HostPlayer for PluginHostState {
    fn get_inventory(
        &mut self,
        player: Resource<Player>,
    ) -> wasmtime::Result<Resource<crate::puffkin::plugin::inventory::PlayerInventory>> {
        self.add(self.get(&player)?.clone())
    }

    fn get_ender_chest(
        &mut self,
        player: Resource<Player>,
    ) -> wasmtime::Result<Resource<crate::puffkin::plugin::inventory::Inventory>> {
        self.add(crate::state::InventoryProvider::PlayerEnderChest(
            self.get(&player)?.clone(),
        ))
    }

    fn get_inventory_item(
        &mut self,
        player: Resource<Player>,
        slot: u8,
    ) -> wasmtime::Result<Option<Resource<WitHostItemStack>>> {
        let player = self.get(&player)?;
        let stack = player.inventory().get_stack(slot as usize);
        if stack.is_empty() {
            Ok(None)
        } else {
            Ok(Some(self.add(Arc::new(tokio::sync::Mutex::new(stack)))?))
        }
    }

    fn get_ender_chest_item(
        &mut self,
        player: Resource<Player>,
        slot: u8,
    ) -> wasmtime::Result<Option<Resource<WitHostItemStack>>> {
        let player = self.get(&player)?;
        let ec = player.ender_chest_inventory();
        let stack = ec.get_stack(slot as usize);
        if stack.is_empty() {
            Ok(None)
        } else {
            Ok(Some(self.add(Arc::new(tokio::sync::Mutex::new(stack)))?))
        }
    }

    fn get_item_in_hand(
        &mut self,
        player: Resource<Player>,
        hand: puffkin::plugin::common::Hand,
    ) -> wasmtime::Result<Option<Resource<WitHostItemStack>>> {
        let player = self.get(&player)?;
        let hand = from_wasm_hand(hand);
        let stack = player.inventory().get_stack_in_hand(hand);
        if stack.is_empty() {
            Ok(None)
        } else {
            Ok(Some(self.add(Arc::new(tokio::sync::Mutex::new(stack)))?))
        }
    }

    fn as_entity(
        &mut self,
        player: Resource<Player>,
    ) -> wasmtime::Result<Resource<puffkin::plugin::world::Entity>> {
        self.add(self.get(&player)?.clone() as _)
    }

    fn clone(&mut self, player: Resource<Player>) -> wasmtime::Result<Resource<Player>> {
        self.add(Arc::clone(self.get(&player)?))
    }

    fn get_id(&mut self, player: Resource<Player>) -> wasmtime::Result<Uuid> {
        let player = self.get(&player)?;
        Ok(Uuid::to_wit(&player.gameprofile.id))
    }

    fn get_name(&mut self, player: Resource<Player>) -> wasmtime::Result<String> {
        let player = self.get(&player)?;
        Ok(player.gameprofile.name.clone())
    }

    fn get_position(
        &mut self,
        player: Resource<Player>,
    ) -> wasmtime::Result<puffkin::plugin::common::Position> {
        let player = self.get(&player)?;
        Ok(to_wasm_position(player.position()))
    }

    fn get_yaw(&mut self, player: Resource<Player>) -> wasmtime::Result<f32> {
        let player = self.get(&player)?;
        Ok(player.get_entity().yaw.load())
    }

    fn get_pitch(&mut self, player: Resource<Player>) -> wasmtime::Result<f32> {
        let player = self.get(&player)?;
        Ok(player.get_entity().pitch.load())
    }

    fn get_world(
        &mut self,
        player: Resource<Player>,
    ) -> wasmtime::Result<Resource<puffkin::plugin::world::World>> {
        let player = self.get(&player)?;
        let world = player.world();
        self.add(world)
            .map_err(|_| wasmtime::Error::msg("failed to add world resource"))
    }

    fn get_gamemode(
        &mut self,
        player: Resource<Player>,
    ) -> wasmtime::Result<puffkin::plugin::common::GameMode> {
        let player = self.get(&player)?;
        Ok(to_wasm_game_mode(player.gamemode.load()))
    }

    fn get_locale(&mut self, player: Resource<Player>) -> wasmtime::Result<String> {
        let player = self.get(&player)?;
        Ok(player.config.load().locale.clone())
    }

    fn get_ping(&mut self, player: Resource<Player>) -> wasmtime::Result<u32> {
        let player = self.get(&player)?;
        Ok(player.ping.load(Ordering::Relaxed))
    }

    fn get_permission_level(
        &mut self,
        player: Resource<Player>,
    ) -> wasmtime::Result<puffkin::plugin::permission::PermissionLevel> {
        let player = self.get(&player)?;
        Ok(to_wit_permission_level(player.permission_lvl.load()))
    }

    fn set_permission(
        &mut self,
        player: Resource<Player>,
        node: String,
        value: bool,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        let server = self.require_server()?;

        server
            .permission_manager
            .set_permission(player.gameprofile.id, node, value);

        Ok(())
    }

    fn unset_permission(&mut self, player: Resource<Player>, node: String) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        let server = self.require_server()?;

        server
            .permission_manager
            .unset_permission(&player.gameprofile.id, &node);

        Ok(())
    }

    fn has_permission_set(
        &mut self,
        player: Resource<Player>,
        node: String,
    ) -> wasmtime::Result<Option<bool>> {
        let player = self.get(&player)?;
        let server = self.require_server()?;

        Ok(server
            .permission_manager
            .has_permission_set(&player.gameprofile.id, &node))
    }

    fn get_display_name(
        &mut self,
        player: Resource<Player>,
    ) -> wasmtime::Result<Resource<puffkin::plugin::text::TextComponent>> {
        let player = self.get(&player)?;
        let display_name = player.get_display_name();
        self.add(display_name)
            .map_err(|_| wasmtime::Error::msg("failed to add text-component resource"))
    }

    fn set_display_name(
        &mut self,
        player: Resource<Player>,
        display_name: Resource<puffkin::plugin::text::TextComponent>,
    ) -> wasmtime::Result<()> {
        let display_name = self.take(display_name)?;
        let player = self.get(&player)?;
        player.set_display_name(Some(display_name));
        Ok(())
    }

    fn get_tab_list_name(
        &mut self,
        player: Resource<Player>,
    ) -> wasmtime::Result<Option<Resource<puffkin::plugin::text::TextComponent>>> {
        let player = self.get(&player)?;
        let tab_list_name = player.get_tab_list_name();
        tab_list_name.map_or_else(
            || Ok(None),
            |name| {
                self.add(name)
                    .map(Some)
                    .map_err(|_| wasmtime::Error::msg("failed to add text-component resource"))
            },
        )
    }

    fn set_tab_list_name(
        &mut self,
        player: Resource<Player>,
        name: Option<Resource<puffkin::plugin::text::TextComponent>>,
    ) -> wasmtime::Result<()> {
        let name = name.map(|n| self.take(n)).transpose()?;
        let player = self.get(&player)?;
        player.set_tab_list_name(name);
        Ok(())
    }

    fn send_system_message(
        &mut self,
        player: Resource<Player>,
        text: Resource<puffkin::plugin::text::TextComponent>,
        overlay: bool,
    ) -> wasmtime::Result<()> {
        let component = self.take(text)?;
        let player = self.get(&player)?;
        player.send_system_message_raw(&component, overlay);
        Ok(())
    }

    fn set_camera(
        &mut self,
        player: Resource<Player>,
        entity: Option<Resource<crate::puffkin::plugin::world::Entity>>,
    ) -> wasmtime::Result<()> {
        let entity = entity.map(|r| self.take(r)).transpose()?;
        let player = self.get(&player)?;
        if let Some(target) = entity {
            player.set_camera_entity_id(target.get_entity().entity_id);
        } else {
            player.reset_camera();
        }
        Ok(())
    }

    fn set_camera_entity_id(
        &mut self,
        player: Resource<Player>,
        entity_id: u32,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.set_camera_entity_id(entity_id as i32);
        Ok(())
    }

    fn get_camera_entity_id(&mut self, player: Resource<Player>) -> wasmtime::Result<u32> {
        let player = self.get(&player)?;
        Ok(player.get_camera_entity_id() as u32)
    }

    fn reset_camera(&mut self, player: Resource<Player>) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.reset_camera();
        Ok(())
    }

    fn play_sound(
        &mut self,
        player: Resource<Player>,
        sound: puffkin::plugin::sounds::Sound,
        category: puffkin::plugin::sounds::SoundCategory,
        volume: f32,
        pitch: f32,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        let sound_data = super::world::from_wit_sound(sound)?;
        let internal_category = super::world::from_wit_sound_category(category);
        let pos = player.position();
        player.play_sound(
            sound_data as u16,
            internal_category,
            &pos,
            volume,
            pitch,
            rand::random::<i64>(),
        );
        Ok(())
    }

    fn play_sound_at(
        &mut self,
        player: Resource<Player>,
        pos: puffkin::plugin::common::Position,
        sound: puffkin::plugin::sounds::Sound,
        category: puffkin::plugin::sounds::SoundCategory,
        volume: f32,
        pitch: f32,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        let sound_data = super::world::from_wit_sound(sound)?;
        let internal_category = super::world::from_wit_sound_category(category);
        player.play_sound(
            sound_data as u16,
            internal_category,
            &puffkin_util::math::vector3::Vector3::new(pos.0, pos.1, pos.2),
            volume,
            pitch,
            rand::random::<i64>(),
        );
        Ok(())
    }

    fn stop_sound(
        &mut self,
        player: Resource<Player>,
        sound: Option<puffkin::plugin::sounds::Sound>,
        category: Option<puffkin::plugin::sounds::SoundCategory>,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        let sound_rl = sound
            .map(super::world::from_wit_sound)
            .transpose()?
            .map(|s| s.to_name().into());
        let cat = category.map(super::world::from_wit_sound_category);
        player.stop_sound(sound_rl, cat);
        Ok(())
    }

    fn play_custom_sound(
        &mut self,
        player: Resource<Player>,
        sound_name: String,
        category: puffkin::plugin::sounds::SoundCategory,
        volume: f32,
        pitch: f32,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        let internal_category = super::world::from_wit_sound_category(category);
        let pos = player.position();
        player.play_custom_sound(&sound_name, internal_category, &pos, volume, pitch);
        Ok(())
    }

    fn play_custom_sound_at(
        &mut self,
        player: Resource<Player>,
        pos: puffkin::plugin::common::Position,
        sound_name: String,
        category: puffkin::plugin::sounds::SoundCategory,
        volume: f32,
        pitch: f32,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        let internal_category = super::world::from_wit_sound_category(category);
        player.play_custom_sound(
            &sound_name,
            internal_category,
            &puffkin_util::math::vector3::Vector3::new(pos.0, pos.1, pos.2),
            volume,
            pitch,
        );
        Ok(())
    }

    fn stop_custom_sound(
        &mut self,
        player: Resource<Player>,
        sound_name: Option<String>,
        category: Option<puffkin::plugin::sounds::SoundCategory>,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        let sound_rl = sound_name
            .as_deref()
            .map(puffkin_util::resource_location::ResourceLocation::from);
        let cat = category.map(super::world::from_wit_sound_category);
        player.stop_sound(sound_rl, cat);
        Ok(())
    }

    fn stop_all_sounds(&mut self, player: Resource<Player>) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.stop_sound(None, None);
        Ok(())
    }

    fn spawn_particles(
        &mut self,
        player: Resource<Player>,
        particle: puffkin::plugin::particles::Particle,
        pos: puffkin::plugin::common::Position,
        count: u32,
        offset: puffkin::plugin::common::Position,
        max_speed: f32,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        let particle_data = from_wit_particle(particle)?;
        player.spawn_particles(
            particle_data,
            puffkin_util::math::vector3::Vector3::new(pos.0, pos.1, pos.2),
            count,
            puffkin_util::math::vector3::Vector3::new(
                offset.0 as f32,
                offset.1 as f32,
                offset.2 as f32,
            ),
            max_speed,
        );
        Ok(())
    }

    fn send_block_change(
        &mut self,
        player: Resource<Player>,
        pos: puffkin::plugin::common::BlockPos,
        block_id: u16,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.send_block_change(
            puffkin_util::math::position::BlockPos(puffkin_util::math::vector3::Vector3::new(
                pos.x, pos.y, pos.z,
            )),
            block_id,
        );
        Ok(())
    }

    fn reset_block_change(
        &mut self,
        player: Resource<Player>,
        pos: puffkin::plugin::common::BlockPos,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.reset_block_change(puffkin_util::math::position::BlockPos(
            puffkin_util::math::vector3::Vector3::new(pos.x, pos.y, pos.z),
        ));
        Ok(())
    }

    fn send_hurt_animation(&mut self, player: Resource<Player>, yaw: f32) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.send_hurt_animation(yaw);
        Ok(())
    }

    fn send_block_damage(
        &mut self,
        player: Resource<Player>,
        pos: puffkin::plugin::common::BlockPos,
        progress: f32,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        let stage = if (0.0..=1.0).contains(&progress) {
            (progress * 10.0).floor().clamp(0.0, 9.0) as i8
        } else {
            -1
        };
        let block_pos = puffkin_util::math::position::BlockPos(
            puffkin_util::math::vector3::Vector3::new(pos.x, pos.y, pos.z),
        );
        let packet = puffkin_protocol::java::client::play::CSetBlockDestroyStage::new(
            player.entity_id().into(),
            block_pos,
            stage,
        );
        player.try_send_client_packet(&packet);
        Ok(())
    }

    fn look_at(
        &mut self,
        player: Resource<Player>,
        target: puffkin::plugin::common::Position,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        let target_vec = from_wasm_position(target);
        let packet = puffkin_protocol::java::client::play::CPlayerLookAt::at_position(
            puffkin_protocol::codec::var_int::VarInt(1),
            target_vec.x,
            target_vec.y,
            target_vec.z,
        );
        player.try_send_client_packet(&packet);
        Ok(())
    }

    fn add_custom_chat_completions(
        &mut self,
        player: Resource<Player>,
        completions: Vec<String>,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        let str_refs: Vec<&str> = completions.iter().map(String::as_str).collect();
        let packet = puffkin_protocol::java::client::play::CCustomChatCompletions::new(
            puffkin_protocol::codec::var_int::VarInt(0),
            &str_refs,
        );
        player.try_send_client_packet(&packet);
        Ok(())
    }

    fn remove_custom_chat_completions(
        &mut self,
        player: Resource<Player>,
        completions: Vec<String>,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        let str_refs: Vec<&str> = completions.iter().map(String::as_str).collect();
        let packet = puffkin_protocol::java::client::play::CCustomChatCompletions::new(
            puffkin_protocol::codec::var_int::VarInt(1),
            &str_refs,
        );
        player.try_send_client_packet(&packet);
        Ok(())
    }

    fn set_custom_chat_completions(
        &mut self,
        player: Resource<Player>,
        completions: Vec<String>,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        let str_refs: Vec<&str> = completions.iter().map(String::as_str).collect();
        let packet = puffkin_protocol::java::client::play::CCustomChatCompletions::new(
            puffkin_protocol::codec::var_int::VarInt(2),
            &str_refs,
        );
        player.try_send_client_packet(&packet);
        Ok(())
    }

    fn open_book(
        &mut self,
        player: Resource<Player>,
        hand: puffkin::plugin::common::Hand,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        let hand = match hand {
            puffkin::plugin::common::Hand::Right => puffkin_util::Hand::Right,
            puffkin::plugin::common::Hand::Left => puffkin_util::Hand::Left,
        };
        player.open_book(hand);
        Ok(())
    }

    fn open_sign_editor(
        &mut self,
        player: Resource<Player>,
        pos: puffkin::plugin::common::BlockPos,
        is_front_text: bool,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?.clone();
        let pos = BlockPos::new(pos.x, pos.y, pos.z);
        self.run_firing(
            PluginManager::has_handlers::<PlayerOpenSignEvent>,
            move || player.open_sign_editor(pos, is_front_text),
        )
    }

    fn set_velocity(
        &mut self,
        player: Resource<Player>,
        velocity: puffkin::plugin::common::Position,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?.clone();
        let velocity = from_wasm_position(velocity);
        self.run_firing(
            PluginManager::has_handlers::<PlayerVelocityEvent>,
            move || player.set_velocity(velocity),
        )
    }

    fn apply_knockback(
        &mut self,
        player: Resource<Player>,
        strength: f64,
        x: f64,
        z: f64,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?.clone();
        self.run_firing(
            PluginManager::has_handlers::<EntityKnockbackEvent>,
            move || player.apply_knockback(strength, x, z),
        )
    }

    fn is_sneaking(&mut self, player: Resource<Player>) -> wasmtime::Result<bool> {
        let player = self.get(&player)?;
        Ok(player.living_entity.entity.is_sneaking())
    }

    fn set_sneaking(&mut self, player: Resource<Player>, sneaking: bool) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.living_entity.entity.set_sneaking(sneaking);
        Ok(())
    }

    fn is_sprinting(&mut self, player: Resource<Player>) -> wasmtime::Result<bool> {
        let player = self.get(&player)?;
        Ok(player.living_entity.entity.is_sprinting())
    }

    fn set_sprinting(&mut self, player: Resource<Player>, sprinting: bool) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.set_sprinting(sprinting);
        Ok(())
    }

    fn is_on_ground(&mut self, player: Resource<Player>) -> wasmtime::Result<bool> {
        let player = self.get(&player)?;
        Ok(player
            .living_entity
            .entity
            .on_ground
            .load(Ordering::Relaxed))
    }

    fn is_sleeping(&mut self, player: Resource<Player>) -> wasmtime::Result<bool> {
        let player = self.get(&player)?;
        Ok(player.is_sleeping())
    }

    fn is_sleeping_ignored(&mut self, player: Resource<Player>) -> wasmtime::Result<bool> {
        let player = self.get(&player)?;
        Ok(player.sleeping_ignored.load(Ordering::Relaxed))
    }

    fn set_sleeping_ignored(
        &mut self,
        player: Resource<Player>,
        ignored: bool,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.sleeping_ignored.store(ignored, Ordering::Relaxed);
        player.world().update_sleeping_player_list();
        Ok(())
    }

    fn set_movement_locked(
        &mut self,
        player: Resource<Player>,
        locked: bool,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.set_movement_locked(locked);
        Ok(())
    }

    fn is_movement_locked(&mut self, player: Resource<Player>) -> wasmtime::Result<bool> {
        let player = self.get(&player)?;
        Ok(player.is_movement_locked())
    }

    fn set_freeze_ticks(&mut self, player: Resource<Player>, ticks: i32) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.set_freeze_ticks(ticks);
        Ok(())
    }

    fn get_freeze_ticks(&mut self, player: Resource<Player>) -> wasmtime::Result<i32> {
        let player = self.get(&player)?;
        Ok(player.get_freeze_ticks())
    }

    fn set_server_links(
        &mut self,
        player: Resource<Player>,
        links: Vec<puffkin::plugin::player::ServerLink>,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?.clone();
        let mut converted = Vec::new();
        for link in links {
            converted.push(from_wit_server_link(self, link)?);
        }
        self.run_firing(
            PluginManager::has_handlers::<PlayerLinksSendEvent>,
            move || {
                let links: Vec<puffkin_protocol::Link<'_>> = converted
                    .iter()
                    .map(|(label, url)| puffkin_protocol::Link::new(label.clone(), url))
                    .collect();
                player.set_server_links(&links);
            },
        )
    }

    fn remove_effect(
        &mut self,
        player: Resource<Player>,
        effect: puffkin::plugin::status_effect::StatusEffectType,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        let effect_type = super::status_effect::from_wasm_status_effect_type(effect);
        if let Some(status_effect) =
            puffkin_data::effect::StatusEffect::from_name(effect_type.to_name())
        {
            player.remove_effect(status_effect);
        }
        Ok(())
    }

    fn clear_effects(&mut self, player: Resource<Player>) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.remove_all_effects();
        Ok(())
    }

    fn has_effect(
        &mut self,
        player: Resource<Player>,
        effect: puffkin::plugin::status_effect::StatusEffectType,
    ) -> wasmtime::Result<bool> {
        let player = self.get(&player)?;
        let effect_type = super::status_effect::from_wasm_status_effect_type(effect);
        Ok(
            puffkin_data::effect::StatusEffect::from_name(effect_type.to_name())
                .is_some_and(|status_effect| player.has_effect(status_effect)),
        )
    }

    fn get_effect(
        &mut self,
        player: Resource<Player>,
        effect: puffkin::plugin::status_effect::StatusEffectType,
    ) -> wasmtime::Result<Option<puffkin::plugin::status_effect::StatusEffectInstance>> {
        let player = self.get(&player)?;
        let effect_type = super::status_effect::from_wasm_status_effect_type(effect);
        if let Some(status_effect) =
            puffkin_data::effect::StatusEffect::from_name(effect_type.to_name())
            && let Some(eff) = player.get_effect(status_effect)
        {
            return Ok(super::status_effect::to_wasm_status_effect_instance(&eff));
        }
        Ok(None)
    }

    fn get_active_effects(
        &mut self,
        player: Resource<Player>,
    ) -> wasmtime::Result<Vec<puffkin::plugin::status_effect::StatusEffectInstance>> {
        let player = self.get(&player)?;
        let effects = player.get_active_effects();
        let mut list = Vec::with_capacity(effects.len());
        for eff in &effects {
            if let Some(instance) = super::status_effect::to_wasm_status_effect_instance(eff) {
                list.push(instance);
            }
        }
        Ok(list)
    }

    fn get_post_effects(&mut self, player: Resource<Player>) -> wasmtime::Result<Vec<String>> {
        let player = self.get(&player)?;
        Ok(player.get_post_effects())
    }

    fn has_post_effect(
        &mut self,
        player: Resource<Player>,
        effect: String,
    ) -> wasmtime::Result<bool> {
        let player = self.get(&player)?;
        Ok(player.has_post_effect(&effect))
    }

    fn get_statistic(
        &mut self,
        player: Resource<Player>,
        category: WitStatisticCategory,
        stat_id: i32,
    ) -> wasmtime::Result<i32> {
        let player = self.get(&player)?;
        Ok(player.get_stat(from_wit_statistic_category(category), stat_id))
    }

    fn set_statistic(
        &mut self,
        player: Resource<Player>,
        category: WitStatisticCategory,
        stat_id: i32,
        value: i32,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.set_stat(from_wit_statistic_category(category), stat_id, value);
        Ok(())
    }

    fn increment_statistic(
        &mut self,
        player: Resource<Player>,
        category: WitStatisticCategory,
        stat_id: i32,
        amount: i32,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?.clone();
        let category = from_wit_statistic_category(category);
        self.run_firing(
            PluginManager::has_handlers::<PlayerStatisticIncrementEvent>,
            move || {
                player.increment_stat(category, stat_id, amount);
            },
        )
    }

    fn get_custom_statistic(
        &mut self,
        player: Resource<Player>,
        stat: WitCustomStatistic,
    ) -> wasmtime::Result<i32> {
        let player = self.get(&player)?;
        Ok(player.get_custom_stat(from_wit_custom_statistic(stat)))
    }

    fn set_custom_statistic(
        &mut self,
        player: Resource<Player>,
        stat: WitCustomStatistic,
        value: i32,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.set_custom_stat(from_wit_custom_statistic(stat), value);
        Ok(())
    }

    fn increment_custom_statistic(
        &mut self,
        player: Resource<Player>,
        stat: WitCustomStatistic,
        amount: i32,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?.clone();
        let stat = from_wit_custom_statistic(stat);
        self.run_firing(
            PluginManager::has_handlers::<PlayerStatisticIncrementEvent>,
            move || {
                player.increment_custom_stat(stat, amount);
            },
        )
    }

    fn send_stats(&mut self, player: Resource<Player>) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.send_stats();
        Ok(())
    }

    fn get_team(&mut self, player: Resource<Player>) -> wasmtime::Result<Option<String>> {
        let player = self.get(&player)?;
        let team = player.get_team();
        Ok(team.map(|t| t.name))
    }

    fn start_cooldown(
        &mut self,
        player: Resource<Player>,
        group: String,
        duration_ticks: i32,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.start_cooldown(group, duration_ticks);
        Ok(())
    }

    fn get_cooldown(&mut self, player: Resource<Player>, group: String) -> wasmtime::Result<f32> {
        let player = self.get(&player)?;
        Ok(player.get_cooldown(&group))
    }

    fn is_on_cooldown(
        &mut self,
        player: Resource<Player>,
        group: String,
    ) -> wasmtime::Result<bool> {
        let player = self.get(&player)?;
        Ok(player.is_on_cooldown(&group))
    }

    fn set_allow_flight(
        &mut self,
        player: Resource<Player>,
        allowed: bool,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.set_allow_flight(allowed);
        Ok(())
    }

    fn set_fly_speed(&mut self, player: Resource<Player>, speed: f32) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.set_fly_speed(speed);
        Ok(())
    }

    fn set_walk_speed(&mut self, player: Resource<Player>, speed: f32) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.set_walk_speed(speed);
        Ok(())
    }

    fn set_invulnerable(
        &mut self,
        player: Resource<Player>,
        invulnerable: bool,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.set_invulnerable(invulnerable);
        Ok(())
    }

    fn set_player_time(
        &mut self,
        player: Resource<Player>,
        time: u64,
        relative: bool,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.set_player_time(time, relative);
        Ok(())
    }

    fn reset_player_time(&mut self, player: Resource<Player>) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.reset_player_time();
        Ok(())
    }

    fn get_player_time(&mut self, player: Resource<Player>) -> wasmtime::Result<Option<u64>> {
        let player = self.get(&player)?;
        Ok(player.get_player_time())
    }

    fn is_player_time_relative(&mut self, player: Resource<Player>) -> wasmtime::Result<bool> {
        let player = self.get(&player)?;
        Ok(player.is_player_time_relative())
    }

    fn set_player_weather(
        &mut self,
        player: Resource<Player>,
        weather: crate::puffkin::plugin::player::PlayerWeather,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        let w = match weather {
            crate::puffkin::plugin::player::PlayerWeather::Clear => {
                puffkin_core::entity::player::PlayerWeather::Clear
            }
            crate::puffkin::plugin::player::PlayerWeather::Downfall => {
                puffkin_core::entity::player::PlayerWeather::Downfall
            }
        };
        player.set_player_weather(w);
        Ok(())
    }

    fn reset_player_weather(&mut self, player: Resource<Player>) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.reset_player_weather();
        Ok(())
    }

    fn get_player_weather(
        &mut self,
        player: Resource<Player>,
    ) -> wasmtime::Result<Option<crate::puffkin::plugin::player::PlayerWeather>> {
        let player = self.get(&player)?;
        Ok(player.get_player_weather().map(|w| match w {
            puffkin_core::entity::player::PlayerWeather::Clear => {
                crate::puffkin::plugin::player::PlayerWeather::Clear
            }
            puffkin_core::entity::player::PlayerWeather::Downfall => {
                crate::puffkin::plugin::player::PlayerWeather::Downfall
            }
        }))
    }

    fn set_compass_target(
        &mut self,
        player: Resource<Player>,
        pos: crate::puffkin::plugin::common::Position,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        let pos_vec = from_wasm_position(pos);
        let block_pos = puffkin_util::math::position::BlockPos::new(
            pos_vec.x as i32,
            pos_vec.y as i32,
            pos_vec.z as i32,
        );
        player.set_compass_target(block_pos);
        Ok(())
    }

    fn get_compass_target(
        &mut self,
        player: Resource<Player>,
    ) -> wasmtime::Result<crate::puffkin::plugin::common::Position> {
        let player = self.get(&player)?;
        let target = player
            .get_compass_target()
            .unwrap_or(puffkin_util::math::position::BlockPos::new(0, 0, 0));
        let vec3 = puffkin_util::math::vector3::Vector3::new(
            f64::from(target.0.x),
            f64::from(target.0.y),
            f64::from(target.0.z),
        );
        Ok(to_wasm_position(vec3))
    }

    fn set_respawn_location(
        &mut self,
        player: Resource<Player>,
        pos: crate::puffkin::plugin::common::Position,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        let pos_vec = from_wasm_position(pos);
        let block_pos = puffkin_util::math::position::BlockPos::new(
            pos_vec.x as i32,
            pos_vec.y as i32,
            pos_vec.z as i32,
        );
        player.set_respawn_location(block_pos);
        Ok(())
    }

    fn get_respawn_location(
        &mut self,
        player: Resource<Player>,
    ) -> wasmtime::Result<Option<crate::puffkin::plugin::common::Position>> {
        let player = self.get(&player)?;
        Ok(player.get_respawn_location().map(|p| {
            let vec3 = puffkin_util::math::vector3::Vector3::new(
                f64::from(p.0.x),
                f64::from(p.0.y),
                f64::from(p.0.z),
            );
            to_wasm_position(vec3)
        }))
    }

    fn get_last_death_location(
        &mut self,
        player: Resource<Player>,
    ) -> wasmtime::Result<Option<(String, puffkin::plugin::common::BlockPos)>> {
        let player = self.get(&player)?;
        let guard = player.last_death_location.lock_ignore_poison();
        let server = player.world().server.upgrade();
        Ok(guard.as_ref().map(|(key, pos)| {
            (
                server.as_ref().map_or_else(
                    || key.clone(),
                    |server| server.dimension_name_of_world_key(key),
                ),
                puffkin::plugin::common::BlockPos {
                    x: pos.0.x,
                    y: pos.0.y,
                    z: pos.0.z,
                },
            )
        }))
    }

    fn get_client_view_distance(&mut self, player: Resource<Player>) -> wasmtime::Result<u8> {
        let player = self.get(&player)?;
        Ok(player.config.load().view_distance.get())
    }

    fn hide_player(
        &mut self,
        player: Resource<Player>,
        other: Resource<Player>,
    ) -> wasmtime::Result<()> {
        let other = self.take(other)?;
        let player = self.get(&player)?;
        player.hide_player(&other);
        Ok(())
    }

    fn show_player(
        &mut self,
        player: Resource<Player>,
        other: Resource<Player>,
    ) -> wasmtime::Result<()> {
        let other = self.take(other)?;
        let player = self.get(&player)?;
        player.show_player(&other);
        Ok(())
    }

    fn can_see(
        &mut self,
        player: Resource<Player>,
        other: Resource<Player>,
    ) -> wasmtime::Result<bool> {
        let other = self.take(other)?;
        let player = self.get(&player)?;
        Ok(player.can_see(&other.gameprofile.id))
    }

    fn can_see_player(
        &mut self,
        player: Resource<Player>,
        other: Resource<Player>,
    ) -> wasmtime::Result<bool> {
        let other = self.take(other)?;
        let player = self.get(&player)?;
        Ok(player.can_see(&other.gameprofile.id))
    }

    fn hide_entity(
        &mut self,
        player: Resource<Player>,
        entity: Resource<Entity>,
    ) -> wasmtime::Result<()> {
        let entity = self.get(&entity)?.clone();
        let player = self.get(&player)?.clone();
        player.hide_entity(entity.as_ref(), true);
        self.views.add_changed(&player, &entity);
        Ok(())
    }

    fn show_entity(
        &mut self,
        player: Resource<Player>,
        entity: Resource<Entity>,
    ) -> wasmtime::Result<()> {
        let entity = self.get(&entity)?;
        let player = self.get(&player)?;
        player.hide_entity(entity.as_ref(), false);
        Ok(())
    }

    fn can_see_entity(
        &mut self,
        player: Resource<Player>,
        entity: Resource<Entity>,
    ) -> wasmtime::Result<bool> {
        let entity = self.get(&entity)?.get_entity().entity_uuid;
        Ok(self.get(&player)?.can_see(&entity))
    }

    fn set_entity_text(
        &mut self,
        player: Resource<Player>,
        entity: Resource<Entity>,
        part: WitEntityText,
        text: Option<Resource<WitTextComponent>>,
    ) -> wasmtime::Result<bool> {
        let part = match part {
            WitEntityText::Name => EntityText::Name,
            WitEntityText::Description => EntityText::Description,
            WitEntityText::Display => EntityText::Display,
        };
        let text = text.map(|text| self.take(text)).transpose()?;
        let entity = self.get(&entity)?.clone();
        let player = self.get(&player)?.clone();
        let has_own_text = text.is_some();
        let is_set = player.set_entity_text(entity.as_ref(), part, text);
        if is_set && has_own_text {
            self.views.add_changed(&player, &entity);
        }
        Ok(is_set)
    }

    fn set_tab_list_ping(
        &mut self,
        player: Resource<Player>,
        latency_ms: i32,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.set_tab_list_ping(latency_ms);
        Ok(())
    }

    fn set_item_cooldown(
        &mut self,
        player: Resource<Player>,
        item_id: String,
        ticks: i32,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.set_item_cooldown(&item_id, ticks);
        Ok(())
    }

    fn get_item_cooldown(
        &mut self,
        player: Resource<Player>,
        item_id: String,
    ) -> wasmtime::Result<Option<i32>> {
        let player = self.get(&player)?;
        Ok(player.get_item_cooldown(&item_id))
    }

    fn has_item_cooldown(
        &mut self,
        player: Resource<Player>,
        item_id: String,
    ) -> wasmtime::Result<bool> {
        let player = self.get(&player)?;
        Ok(player.has_item_cooldown(&item_id))
    }

    fn ray_trace_block(
        &mut self,
        player: Resource<Player>,
        max_distance: f64,
        include_fluids: bool,
    ) -> wasmtime::Result<Option<puffkin::plugin::world::RayTraceBlockResult>> {
        let player = self.get(&player)?;
        let start = player.living_entity.entity.get_eye_pos();
        let direction = player.living_entity.entity.get_looking_vector();
        let end = start + direction * max_distance;
        let world = player.living_entity.entity.world.load_full();

        let hit = world.ray_trace_block(start, end, include_fluids);

        Ok(hit.map(
            |(pos, face, hit_pos)| puffkin::plugin::world::RayTraceBlockResult {
                pos: puffkin::plugin::world::BlockPos {
                    x: pos.0.x,
                    y: pos.0.y,
                    z: pos.0.z,
                },
                face: crate::world::to_wasm_block_direction(face),
                hit_pos: to_wasm_position(hit_pos),
            },
        ))
    }

    fn ray_trace_entity(
        &mut self,
        player: Resource<Player>,
        max_distance: f64,
    ) -> wasmtime::Result<Option<puffkin::plugin::world::RayTraceEntityResult>> {
        let player = self.get(&player)?;
        let start = player.living_entity.entity.get_eye_pos();
        let direction = player.living_entity.entity.get_looking_vector();
        let end = start + direction * max_distance;
        let world = player.living_entity.entity.world.load_full();
        let self_id = player.living_entity.entity.entity_id;

        let hits = world.ray_trace_entities(start, end);
        for (hit_entity, hit_pos, distance) in hits {
            if hit_entity.get_entity().entity_id != self_id {
                let entity_res = self
                    .add(hit_entity)
                    .map_err(|_| wasmtime::Error::msg("failed to add entity resource"))?;
                return Ok(Some(puffkin::plugin::world::RayTraceEntityResult {
                    entity: entity_res,
                    hit_pos: to_wasm_position(hit_pos),
                    distance,
                }));
            }
        }

        Ok(None)
    }

    fn get_target_entity(
        &mut self,
        player: Resource<Player>,
        max_distance: f64,
    ) -> wasmtime::Result<Option<Resource<puffkin::plugin::world::Entity>>> {
        let res = self.ray_trace_entity(player, max_distance)?;
        Ok(res.map(|r| r.entity))
    }

    fn get_target_block(
        &mut self,
        player: Resource<Player>,
        max_distance: u32,
    ) -> wasmtime::Result<Option<crate::puffkin::plugin::common::Position>> {
        let player = self.get(&player)?;
        let res = player.get_target_block(
            &player.living_entity.entity.world.load_full(),
            f64::from(max_distance),
        );
        Ok(res.map(|p| {
            let vec3 = puffkin_util::math::vector3::Vector3::new(
                f64::from(p.0.x),
                f64::from(p.0.y),
                f64::from(p.0.z),
            );
            to_wasm_position(vec3)
        }))
    }

    fn get_target_block_exact(
        &mut self,
        player: Resource<Player>,
        max_distance: f64,
        include_fluids: bool,
    ) -> wasmtime::Result<Option<puffkin::plugin::world::RayTraceBlockResult>> {
        self.ray_trace_block(player, max_distance, include_fluids)
    }

    fn launch_projectile(
        &mut self,
        _player: Resource<Player>,
        _type_: crate::puffkin::plugin::player::ProjectileType,
    ) -> wasmtime::Result<Option<Resource<crate::puffkin::plugin::world::Entity>>> {
        Ok(None)
    }

    fn set_tab_list_header_footer(
        &mut self,
        player: Resource<Player>,
        header: Resource<puffkin::plugin::text::TextComponent>,
        footer: Resource<puffkin::plugin::text::TextComponent>,
    ) -> wasmtime::Result<()> {
        let header = self.take(header)?;
        let footer = self.take(footer)?;
        let player = self.get(&player)?;
        player.set_tab_list_header_footer(&header, &footer);
        Ok(())
    }

    fn set_tab_list_order(&mut self, player: Resource<Player>, order: i32) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.set_tab_list_order(order);
        Ok(())
    }

    fn set_tab_list_latency(
        &mut self,
        player: Resource<Player>,
        latency: i32,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.set_tab_list_latency(latency);
        Ok(())
    }

    fn set_tab_list_listed(
        &mut self,
        player: Resource<Player>,
        listed: bool,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.set_tab_list_listed(listed);
        Ok(())
    }

    fn show_title(
        &mut self,
        player: Resource<Player>,
        text: Resource<puffkin::plugin::text::TextComponent>,
    ) -> wasmtime::Result<()> {
        let component = self.take(text)?;
        let player = self.get(&player)?;
        player.show_title(&component, &TitleMode::Title);
        Ok(())
    }

    fn show_subtitle(
        &mut self,
        player: Resource<Player>,
        text: Resource<puffkin::plugin::text::TextComponent>,
    ) -> wasmtime::Result<()> {
        let component = self.take(text)?;
        let player = self.get(&player)?;
        player.show_title(&component, &TitleMode::SubTitle);
        Ok(())
    }

    fn show_actionbar(
        &mut self,
        player: Resource<Player>,
        text: Resource<puffkin::plugin::text::TextComponent>,
    ) -> wasmtime::Result<()> {
        let component = self.take(text)?;
        let player = self.get(&player)?;
        player.show_title(&component, &TitleMode::ActionBar);
        Ok(())
    }

    fn show_text_part(
        &mut self,
        player: Resource<Player>,
        shown_in: WitScreenText,
        part: WitTextPart,
    ) -> wasmtime::Result<()> {
        let text = self.take(part.text)?;
        let player = self.get(&player)?.clone();
        let owner = self.name.clone().unwrap_or_default();
        self.views.add_player_with_parts(&player, &owner);
        let part = TextPart {
            owner,
            name: part.name,
            place: part.place,
            ticks: part.ticks,
            text,
        };
        player.show_text_part(screen_text(shown_in), part);
        Ok(())
    }

    fn remove_text_part(
        &mut self,
        player: Resource<Player>,
        shown_in: WitScreenText,
        name: String,
    ) -> wasmtime::Result<()> {
        let owner = self.name.as_deref().unwrap_or_default();
        (self.get(&player)?).remove_text_part(screen_text(shown_in), owner, &name);
        Ok(())
    }

    fn show_sidebar(
        &mut self,
        player: Resource<Player>,
        sidebar: Resource<WitSidebar>,
    ) -> wasmtime::Result<()> {
        self.get(&player)?.show_sidebar(self.get(&sidebar)?);
        Ok(())
    }

    fn hide_sidebar(
        &mut self,
        player: Resource<Player>,
        sidebar: Resource<WitSidebar>,
    ) -> wasmtime::Result<()> {
        self.get(&player)?.hide_sidebar(self.get(&sidebar)?);
        Ok(())
    }

    fn set_sidebar_lines(
        &mut self,
        player: Resource<Player>,
        sidebar: Resource<WitSidebar>,
        lines: Vec<Resource<WitTextComponent>>,
    ) -> wasmtime::Result<()> {
        let lines = self.take_all(lines)?;
        (self.get(&sidebar)?).set_lines_for(self.get(&player)?, lines);
        Ok(())
    }

    fn set_sidebar_line(
        &mut self,
        player: Resource<Player>,
        sidebar: Resource<WitSidebar>,
        index: u32,
        line: Option<Resource<WitTextComponent>>,
    ) -> wasmtime::Result<()> {
        let line = line.map(|line| self.take(line)).transpose()?;
        (self.get(&sidebar)?).set_line_for(self.get(&player)?, index as usize, line);
        Ok(())
    }

    fn send_title_animation(
        &mut self,
        player: Resource<Player>,
        fade_in: i32,
        stay: i32,
        fade_out: i32,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.send_title_animation(fade_in, stay, fade_out);
        Ok(())
    }

    fn get_selected_slot(&mut self, player: Resource<Player>) -> wasmtime::Result<u8> {
        let player = self.get(&player)?;
        Ok(player.inventory.get_selected_slot())
    }

    fn has_open_inventory(&mut self, player: Resource<Player>) -> wasmtime::Result<bool> {
        let player = self.get(&player)?;
        let current = player.current_screen_handler.lock_ignore_poison().clone();
        let player_screen_handler: Arc<
            std::sync::Mutex<dyn puffkin_inventory::screen_handler::ScreenHandler>,
        > = player.player_screen_handler.clone();
        Ok(!Arc::ptr_eq(&current, &player_screen_handler))
    }

    fn get_health(&mut self, player: Resource<Player>) -> wasmtime::Result<f32> {
        let player = self.get(&player)?;
        Ok(player.living_entity.health.load())
    }

    fn set_health(&mut self, player: Resource<Player>, health: f32) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.set_health(health);
        Ok(())
    }

    fn get_max_health(&mut self, player: Resource<Player>) -> wasmtime::Result<f32> {
        let player = self.get(&player)?;
        Ok(player.living_entity.get_max_health())
    }

    fn set_max_health(
        &mut self,
        player: Resource<Player>,
        max_health: f32,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.set_max_health(max_health);
        Ok(())
    }

    fn get_food_level(&mut self, player: Resource<Player>) -> wasmtime::Result<u8> {
        let player = self.get(&player)?;
        Ok(player.hunger_manager.level.load())
    }

    fn get_saturation(&mut self, player: Resource<Player>) -> wasmtime::Result<f32> {
        let player = self.get(&player)?;
        Ok(player.hunger_manager.saturation.load())
    }

    fn set_saturation(
        &mut self,
        player: Resource<Player>,
        saturation: f32,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.set_saturation(saturation);
        Ok(())
    }

    fn get_exhaustion(&mut self, player: Resource<Player>) -> wasmtime::Result<f32> {
        let player = self.get(&player)?;
        Ok(player.get_exhaustion())
    }

    fn set_exhaustion(
        &mut self,
        player: Resource<Player>,
        exhaustion: f32,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.set_exhaustion(exhaustion);
        Ok(())
    }

    fn get_absorption(&mut self, player: Resource<Player>) -> wasmtime::Result<f32> {
        let player = self.get(&player)?;
        Ok(player.get_absorption())
    }

    fn set_absorption(
        &mut self,
        player: Resource<Player>,
        absorption: f32,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.set_absorption(absorption);
        Ok(())
    }

    fn get_experience_level(&mut self, player: Resource<Player>) -> wasmtime::Result<i32> {
        let player = self.get(&player)?;
        Ok(player.experience_level.load(Ordering::Relaxed))
    }

    fn get_experience_progress(&mut self, player: Resource<Player>) -> wasmtime::Result<f32> {
        let player = self.get(&player)?;
        Ok(player.experience_progress.load())
    }

    fn get_experience_points(&mut self, player: Resource<Player>) -> wasmtime::Result<i32> {
        let player = self.get(&player)?;
        Ok(player.experience_points.load(Ordering::Relaxed))
    }

    fn get_exp_to_level(&mut self, player: Resource<Player>) -> wasmtime::Result<i32> {
        let player = self.get(&player)?;
        let level = player.experience_level.load(Ordering::Relaxed);
        Ok(puffkin_util::math::experience::points_in_level(level))
    }

    fn is_flying(&mut self, player: Resource<Player>) -> wasmtime::Result<bool> {
        let player = self.get(&player)?;
        Ok(player.is_flying())
    }

    fn set_flying(&mut self, player: Resource<Player>, flying: bool) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        {
            let mut abilities = player.abilities.lock_ignore_poison();
            abilities.flying = flying;
        };
        player.send_abilities_update();
        Ok(())
    }

    fn get_abilities(
        &mut self,
        player: Resource<Player>,
    ) -> wasmtime::Result<puffkin::plugin::player::PlayerAbilities> {
        let player = self.get(&player)?;
        let abilities = player.abilities.lock_ignore_poison();
        Ok(puffkin::plugin::player::PlayerAbilities {
            invulnerable: abilities.invulnerable,
            flying: abilities.flying,
            allow_flying: abilities.allow_flying,
            creative: abilities.creative,
            allow_modify_world: abilities.allow_modify_world,
            fly_speed: abilities.fly_speed,
            walk_speed: abilities.walk_speed,
        })
    }

    fn set_abilities(
        &mut self,
        player: Resource<Player>,
        abilities: puffkin::plugin::player::PlayerAbilities,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        {
            let mut a = player.abilities.lock_ignore_poison();
            a.invulnerable = abilities.invulnerable;
            a.flying = abilities.flying;
            a.allow_flying = abilities.allow_flying;
            a.creative = abilities.creative;
            a.allow_modify_world = abilities.allow_modify_world;
            a.fly_speed = abilities.fly_speed;
            a.walk_speed = abilities.walk_speed;
        };
        player.send_abilities_update();
        Ok(())
    }

    fn get_ip(&mut self, player: Resource<Player>) -> wasmtime::Result<String> {
        let player = self.get(&player)?;
        Ok(player.get_ip())
    }

    fn get_skin(&mut self, player: Resource<Player>) -> wasmtime::Result<Option<PlayerSkin>> {
        let player = self.get(&player)?;
        Ok(player
            .gameprofile
            .properties
            .load()
            .iter()
            .find(|p| p.name.as_ref() == "textures")
            .map(|p| PlayerSkin {
                value: p.value.to_string(),
                signature: p.signature.as_ref().map(std::string::ToString::to_string),
            }))
    }

    fn set_skin(&mut self, player: Resource<Player>, skin: PlayerSkin) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        let mut properties = (**player.gameprofile.properties.load()).clone();

        properties.retain(|p| p.name.as_ref() != "textures");
        properties.push(Property {
            name: "textures".into(),
            value: skin.value.into(),
            signature: skin.signature.map(std::convert::Into::into),
        });

        player.gameprofile.properties.store(Arc::new(properties));

        Ok(())
    }

    fn get_skin_parts(&mut self, player: Resource<Player>) -> wasmtime::Result<SkinParts> {
        let player = self.get(&player)?;
        let mask = player.config.load().skin_parts;
        let mut parts = SkinParts::empty();
        if mask & 0x01 != 0 {
            parts |= SkinParts::CAPE;
        }
        if mask & 0x02 != 0 {
            parts |= SkinParts::JACKET;
        }
        if mask & 0x04 != 0 {
            parts |= SkinParts::LEFT_SLEEVE;
        }
        if mask & 0x08 != 0 {
            parts |= SkinParts::RIGHT_SLEEVE;
        }
        if mask & 0x10 != 0 {
            parts |= SkinParts::LEFT_PANTS_LEG;
        }
        if mask & 0x20 != 0 {
            parts |= SkinParts::RIGHT_PANTS_LEG;
        }
        if mask & 0x40 != 0 {
            parts |= SkinParts::HAT;
        }
        Ok(parts)
    }

    fn set_skin_parts(
        &mut self,
        player: Resource<Player>,
        parts: SkinParts,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        let mut mask = 0u8;
        if parts.contains(SkinParts::CAPE) {
            mask |= 0x01;
        }
        if parts.contains(SkinParts::JACKET) {
            mask |= 0x02;
        }
        if parts.contains(SkinParts::LEFT_SLEEVE) {
            mask |= 0x04;
        }
        if parts.contains(SkinParts::RIGHT_SLEEVE) {
            mask |= 0x08;
        }
        if parts.contains(SkinParts::LEFT_PANTS_LEG) {
            mask |= 0x10;
        }
        if parts.contains(SkinParts::RIGHT_PANTS_LEG) {
            mask |= 0x20;
        }
        if parts.contains(SkinParts::HAT) {
            mask |= 0x40;
        }

        {
            let mut config = (**player.config.load()).clone();
            config.skin_parts = mask;
            player.config.store(Arc::new(config));
        };
        player.send_client_information();
        Ok(())
    }

    fn get_advancement_progress(
        &mut self,
        player: Resource<Player>,
        advancement_id: String,
    ) -> wasmtime::Result<Option<puffkin::plugin::advancement::AdvancementProgress>> {
        let player = self.get(&player)?;
        let Some(advancement) = crate::advancement::find_advancement(&advancement_id) else {
            return Ok(None);
        };
        let guard = player.advancements.lock_ignore_poison();
        let progress = guard.progress.map.get(advancement).map_or_else(
            || puffkin::plugin::advancement::AdvancementProgress {
                advancement_id: advancement.id.to_string(),
                done: false,
                awarded_criteria: Vec::new(),
                remaining_criteria: advancement
                    .criteria
                    .iter()
                    .map(ToString::to_string)
                    .collect(),
            },
            |progress| puffkin::plugin::advancement::AdvancementProgress {
                advancement_id: advancement.id.to_string(),
                done: progress.is_done(),
                awarded_criteria: progress
                    .get_completed_criteria()
                    .map(|s| s.to_string())
                    .collect(),
                remaining_criteria: progress
                    .get_remaining_criteria()
                    .map(|s| s.to_string())
                    .collect(),
            },
        );
        Ok(Some(progress))
    }

    fn revoke_advancement_criterion(
        &mut self,
        player: Resource<Player>,
        advancement_id: String,
        criterion: String,
    ) -> wasmtime::Result<bool> {
        let player = self.get(&player)?;
        let Some(advancement) = crate::advancement::find_advancement(&advancement_id) else {
            return Ok(false);
        };
        let mut guard = player.advancements.lock_ignore_poison();
        let revoked = guard.revoke(advancement, &criterion);
        if revoked {
            guard.flush_dirty(player, true);
        }
        Ok(revoked)
    }

    fn revoke_advancement(
        &mut self,
        player: Resource<Player>,
        advancement_id: String,
    ) -> wasmtime::Result<bool> {
        let player = self.get(&player)?;
        let Some(advancement) = crate::advancement::find_advancement(&advancement_id) else {
            return Ok(false);
        };
        let mut guard = player.advancements.lock_ignore_poison();
        let progress = guard.progress.get_mut_or_start_progress(advancement);
        if !progress.has_progress() {
            return Ok(false);
        }
        let completed: Vec<Arc<str>> = progress.get_completed_criteria().collect();
        let mut any_revoked = false;
        for criterion in completed {
            if guard.revoke(advancement, &criterion) {
                any_revoked = true;
            }
        }
        if any_revoked {
            guard.flush_dirty(player, true);
        }
        Ok(any_revoked)
    }

    fn has_advancement(
        &mut self,
        player: Resource<Player>,
        advancement_id: String,
    ) -> wasmtime::Result<bool> {
        let player = self.get(&player)?;
        let Some(advancement) = crate::advancement::find_advancement(&advancement_id) else {
            return Ok(false);
        };
        let guard = player.advancements.lock_ignore_poison();
        let done =
            guard.progress.map.get(advancement).is_some_and(
                puffkin_core::entity::player::advancement::AdvancementProgress::is_done,
            );
        Ok(done)
    }

    fn get_completed_advancements(
        &mut self,
        player: Resource<Player>,
    ) -> wasmtime::Result<Vec<String>> {
        let player = self.get(&player)?;
        let guard = player.advancements.lock_ignore_poison();
        let list = guard
            .progress
            .map
            .iter()
            .filter(|(_, p)| p.is_done())
            .map(|(adv, _)| adv.id.to_string())
            .collect();
        Ok(list)
    }

    fn get_selected_advancement_tab(
        &mut self,
        player: Resource<Player>,
    ) -> wasmtime::Result<Option<String>> {
        let player = self.get(&player)?;
        let guard = player.advancements.lock_ignore_poison();
        Ok(guard.last_selected_tab.map(|adv| adv.id.to_string()))
    }

    fn set_selected_advancement_tab(
        &mut self,
        player: Resource<Player>,
        tab_id: Option<String>,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        let target_adv = tab_id
            .as_deref()
            .and_then(crate::advancement::find_advancement);
        let mut guard = player.advancements.lock_ignore_poison();
        guard.set_selected_tab(target_adv);
        Ok(())
    }

    fn as_java(
        &mut self,
        player: Resource<Player>,
    ) -> wasmtime::Result<Option<Resource<puffkin::plugin::player::JavaPlayer>>> {
        let player = self.get(&player)?.clone();
        if let puffkin_core::net::ClientPlatform::Java(_) = player.client.as_ref() {
            Ok(Some(self.add(player)?))
        } else {
            Ok(None)
        }
    }

    fn as_bedrock(
        &mut self,
        player: Resource<Player>,
    ) -> wasmtime::Result<Option<Resource<puffkin::plugin::player::BedrockPlayer>>> {
        let player = self.get(&player)?.clone();
        if let puffkin_core::net::ClientPlatform::Bedrock(_) = player.client.as_ref() {
            Ok(Some(self.add(player)?))
        } else {
            Ok(None)
        }
    }

    fn can_harvest_block(
        &mut self,
        player: Resource<Player>,
        pos: puffkin::plugin::world::BlockPos,
    ) -> wasmtime::Result<bool> {
        let player = self.get(&player)?;
        let internal_pos = puffkin_util::math::position::BlockPos::new(pos.x, pos.y, pos.z);
        let (block, state) = player.world().get_block_and_state(&internal_pos);
        Ok(player.can_harvest(state, block))
    }

    fn get_mining_speed(
        &mut self,
        player: Resource<Player>,
        pos: puffkin::plugin::world::BlockPos,
    ) -> wasmtime::Result<f32> {
        let player = self.get(&player)?;
        let internal_pos = puffkin_util::math::position::BlockPos::new(pos.x, pos.y, pos.z);
        let block = player.world().get_block(&internal_pos);
        Ok(player.get_mining_speed(block))
    }

    fn get_port(&mut self, player: Resource<Player>) -> wasmtime::Result<u16> {
        let player = self.get(&player)?;
        Ok(player.client.address().port())
    }

    fn clear_display_name(&mut self, player: Resource<Player>) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.set_display_name(None);
        Ok(())
    }

    fn send_health(&mut self, player: Resource<Player>) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.send_health();
        Ok(())
    }

    fn reset_title(&mut self, player: Resource<Player>) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        player.try_enqueue_packet_editioned(
            &puffkin_protocol::java::client::play::CClearTitle::new(true),
            &puffkin_protocol::bedrock::client::set_title::CSetTitle::new(
                puffkin_protocol::bedrock::client::TitleType::Reset,
                String::new(),
                0,
                0,
                0,
            ),
        );
        Ok(())
    }

    fn sleep(
        &mut self,
        player: Resource<Player>,
        pos: puffkin::plugin::world::BlockPos,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?.clone();
        let pos = BlockPos::new(pos.x, pos.y, pos.z);
        let listens = |plugins: &PluginManager| {
            plugins.has_handlers::<EntityPoseChangeEvent>()
                || plugins.has_handlers::<PlayerVelocityEvent>()
        };
        self.run_firing(listens, move || player.sleep(pos))
    }

    fn clear_respawn_location(&mut self, player: Resource<Player>) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        *player.respawn_point.lock_ignore_poison() = None;
        player.respawn_location.store(None);
        Ok(())
    }

    fn get_respawn_location_full(
        &mut self,
        player: Resource<Player>,
    ) -> wasmtime::Result<Option<(String, puffkin::plugin::world::BlockPos, f32, f32)>> {
        let player = self.get(&player)?;
        let guard = player.respawn_point.lock_ignore_poison();
        Ok(guard.as_ref().map(|pt| {
            (
                pt.dimension.minecraft_name.to_string(),
                puffkin::plugin::world::BlockPos {
                    x: pt.position.0.x,
                    y: pt.position.0.y,
                    z: pt.position.0.z,
                },
                pt.yaw,
                pt.pitch,
            )
        }))
    }

    fn play_sound_at_with_seed(
        &mut self,
        player: Resource<Player>,
        pos: puffkin::plugin::common::Position,
        sound: puffkin::plugin::sounds::Sound,
        category: puffkin::plugin::sounds::SoundCategory,
        volume: f32,
        pitch: f32,
        seed: i64,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        let sound_data = super::world::from_wit_sound(sound)?;
        let internal_category = super::world::from_wit_sound_category(category);
        player.play_sound(
            sound_data as u16,
            internal_category,
            &puffkin_util::math::vector3::Vector3::new(pos.0, pos.1, pos.2),
            volume,
            pitch,
            seed,
        );
        Ok(())
    }

    fn play_entity_sound(
        &mut self,
        player: Resource<Player>,
        entity_id: i32,
        sound: puffkin::plugin::sounds::Sound,
        category: puffkin::plugin::sounds::SoundCategory,
        volume: f32,
        pitch: f32,
        seed: i64,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        let sound_data = super::world::from_wit_sound(sound)?;
        let internal_category = super::world::from_wit_sound_category(category);
        if let Some(client) = player.client.java() {
            let packet = puffkin_protocol::java::client::play::CEntitySoundEffect::new(
                puffkin_protocol::IdOr::Id(sound_data as u16),
                internal_category,
                entity_id.into(),
                volume,
                pitch,
                seed,
            );
            client.try_send_packet(&packet);
        }
        Ok(())
    }

    fn spawn_particle_raw(
        &mut self,
        player: Resource<Player>,
        particle: puffkin::plugin::particles::Particle,
        force: bool,
        pos: puffkin::plugin::common::Position,
        offset: puffkin::plugin::common::Position,
        max_speed: f32,
        count: i32,
        data: Vec<u8>,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?;
        let particle_data = from_wit_particle(particle)?;
        if let Some(client) = player.client.java() {
            let packet = puffkin_protocol::java::client::play::CParticle::new(
                force,
                false,
                puffkin_util::math::vector3::Vector3::new(pos.0, pos.1, pos.2),
                puffkin_util::math::vector3::Vector3::new(
                    offset.0 as f32,
                    offset.1 as f32,
                    offset.2 as f32,
                ),
                max_speed,
                count,
                puffkin_protocol::codec::var_int::VarInt(particle_data as i32),
                &data,
            );
            client.try_send_packet(&packet);
        }
        Ok(())
    }

    fn send_bossbar_raw(
        &mut self,
        player: Resource<Player>,
        id: Uuid,
        action: u8,
        title: Option<Resource<puffkin::plugin::text::TextComponent>>,
        health: f32,
        color: u8,
        division: u8,
        flags: u8,
    ) -> wasmtime::Result<()> {
        use puffkin_core::world::bossbar::{Bossbar, BossbarColor, BossbarDivisions, BossbarFlags};
        let title_comp = title.map(|t| self.take(t)).transpose()?;
        let player = self.get(&player)?;
        let bossbar_uuid = Uuid::from_wit(&id);
        let color = match color {
            0 => BossbarColor::Pink,
            1 => BossbarColor::Blue,
            2 => BossbarColor::Red,
            3 => BossbarColor::Green,
            4 => BossbarColor::Yellow,
            5 => BossbarColor::Purple,
            _ => BossbarColor::White,
        };
        let division = match division {
            1 => BossbarDivisions::Notches6,
            2 => BossbarDivisions::Notches10,
            3 => BossbarDivisions::Notches12,
            4 => BossbarDivisions::Notches20,
            _ => BossbarDivisions::NoDivision,
        };
        let flags = BossbarFlags::from_bits_truncate(flags);
        match action {
            0 => {
                let bar = Bossbar {
                    uuid: bossbar_uuid,
                    title: title_comp
                        .unwrap_or_else(|| puffkin_util::text::TextComponent::text("")),
                    health: health.clamp(0.0, 1.0),
                    color,
                    division,
                    flags,
                };
                player.send_bossbar(&bar);
            }
            1 => player.remove_bossbar(bossbar_uuid),
            2 => player.update_bossbar_health(&bossbar_uuid, health.clamp(0.0, 1.0)),
            3 => {
                if let Some(title) = title_comp {
                    player.update_bossbar_title(&bossbar_uuid, title);
                }
            }
            4 => player.update_bossbar_style(&bossbar_uuid, color, division),
            5 => player.update_bossbar_flags(&bossbar_uuid, flags),
            _ => {}
        }
        Ok(())
    }

    fn drop(&mut self, rep: Resource<Player>) -> wasmtime::Result<()> {
        self.drop(rep)
    }
}

impl puffkin::plugin::player::HostPlayerWithStore<PluginHostState> for HasSelf<PluginHostState> {
    async fn wake_up(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
    ) -> wasmtime::Result<()> {
        let player = accessor.get_res(&player)?;
        run_blocking(accessor, move || player.stop_sleep_in_bed(false, true)).await
    }

    async fn set_respawn_location_full(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        world: Resource<World>,
        pos: puffkin::plugin::world::BlockPos,
        yaw: f32,
        pitch: f32,
        force: bool,
    ) -> wasmtime::Result<()> {
        let (player, world) = accessor.with(|mut host| -> wasmtime::Result<_> {
            let state = host.get();
            Ok((state.get(&player)?.clone(), state.take(world)?))
        })?;
        run_blocking(accessor, move || {
            player.set_respawn_point(
                &world,
                puffkin_util::math::position::BlockPos::new(pos.x, pos.y, pos.z),
                yaw,
                pitch,
                force,
            );
        })
        .await
    }

    async fn perform_command(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        command: String,
    ) -> wasmtime::Result<bool> {
        let (player, server) = accessor.with(|mut host| -> wasmtime::Result<_> {
            let state = host.get();
            Ok((
                state.get(&player)?.clone(),
                state.require_server().cloned()?,
            ))
        })?;

        run_blocking(accessor, move || {
            let command = command.strip_prefix('/').unwrap_or(&command);
            let dispatcher = server.command_dispatcher.load();
            dispatcher.handle_command(&player.get_command_source(&server), command);
        })
        .await?;
        Ok(true)
    }

    async fn chat(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        message: String,
    ) -> wasmtime::Result<()> {
        let (player, server) = accessor.with(|mut host| -> wasmtime::Result<_> {
            let state = host.get();
            Ok((
                state.get(&player)?.clone(),
                state.require_server().cloned()?,
            ))
        })?;

        run_blocking(accessor, move || {
            if let Some(command) = message.strip_prefix('/') {
                let dispatcher = server.command_dispatcher.load();
                dispatcher.handle_command(&player.get_command_source(&server), command);
            } else {
                let config = &server.advanced_config;
                let decorated = puffkin_util::text::TextComponent::chat_decorated(
                    &config.chat.format,
                    &player.gameprofile.name,
                    &message,
                );
                server.broadcast_message(
                    &decorated,
                    &puffkin_util::text::TextComponent::text(player.gameprofile.name.clone()),
                    0,
                    None,
                );
            }
        })
        .await
    }

    async fn send_equipment_change(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        entity_id: u32,
        slot: puffkin::plugin::world::EquipmentSlot,
        item: Option<Resource<WitHostItemStack>>,
    ) -> wasmtime::Result<()> {
        let stack = if let Some(stack_res) = item {
            accessor.take_res(stack_res)?.lock().await.clone()
        } else {
            puffkin_data::item_stack::ItemStack::EMPTY.clone()
        };
        let player = accessor.get_res(&player)?;
        let slot = crate::living_entity::from_wit_equipment_slot(slot);
        let equipment = vec![(
            slot.discriminant(),
            puffkin_protocol::codec::item_stack_seralizer::ItemStackSerializer::from(stack),
        )];
        let packet = puffkin_protocol::java::client::play::CSetEquipment::new(
            puffkin_protocol::codec::var_int::VarInt(entity_id as i32),
            equipment,
        );
        player.try_send_client_packet(&packet);
        Ok(())
    }
    async fn set_item_in_hand(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        hand: puffkin::plugin::common::Hand,
        stack: Option<Resource<WitHostItemStack>>,
    ) -> wasmtime::Result<()> {
        let stack = if let Some(stack_res) = stack {
            accessor.take_res(stack_res)?.lock().await.clone()
        } else {
            puffkin_data::item_stack::ItemStack::EMPTY.clone()
        };
        let player = accessor.get_res(&player)?;

        let hand = from_wasm_hand(hand);
        let slot = match hand {
            puffkin_util::Hand::Right => player.inventory().get_selected_slot() as usize,
            puffkin_util::Hand::Left => PlayerInventory::OFF_HAND_SLOT,
        };

        player.inventory().set_stack(slot, stack.clone());
        player.sync_hand_slot(slot, stack);

        Ok(())
    }

    async fn set_inventory_item(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        slot: u8,
        stack: Option<Resource<WitHostItemStack>>,
    ) -> wasmtime::Result<()> {
        let stack = if let Some(stack_res) = stack {
            accessor.take_res(stack_res)?.lock().await.clone()
        } else {
            puffkin_data::item_stack::ItemStack::EMPTY.clone()
        };
        let player = accessor.get_res(&player)?;

        player.inventory().set_stack(slot as usize, stack.clone());

        player.sync_hand_slot(slot as usize, stack);

        Ok(())
    }

    async fn damage_item_in_slot(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        slot: puffkin::plugin::world::EquipmentSlot,
        amount: i32,
    ) -> wasmtime::Result<bool> {
        let player = accessor.get_res(&player)?;
        let internal_slot = crate::living_entity::from_wit_equipment_slot(slot);
        run_blocking(accessor, move || {
            let Some(slot_index) = player.inventory().equipment_slot_index(&internal_slot) else {
                return false;
            };
            let was_empty = player.inventory().get_slot(slot_index).is_empty();
            if was_empty {
                return false;
            }
            player.damage_item_in_slot(&internal_slot, amount);
            player.inventory().get_slot(slot_index).is_empty()
        })
        .await
    }

    async fn damage_held_item(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        amount: i32,
    ) -> wasmtime::Result<bool> {
        let player = accessor.get_res(&player)?;
        run_blocking(accessor, move || {
            let slot_index = player.inventory().get_selected_slot() as usize;
            if player.inventory().get_slot(slot_index).is_empty() {
                return false;
            }
            player.damage_held_item(amount);
            player.inventory().get_slot(slot_index).is_empty()
        })
        .await
    }

    async fn damage_item_stack(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        item: Resource<WitHostItemStack>,
        amount: i32,
    ) -> wasmtime::Result<bool> {
        let stack_arc = accessor.get_res(&item)?;
        let mut stack_clone = stack_arc.lock().await.clone();
        let player = accessor.get_res(&player)?;
        let (result, updated_stack) = run_blocking(accessor, move || {
            let res = player.damage_item_stack(&mut stack_clone, amount);
            (res, stack_clone)
        })
        .await?;
        if result != puffkin_data::item_stack::DamageResult::Untouched {
            *stack_arc.lock().await = updated_stack;
        }
        Ok(result == puffkin_data::item_stack::DamageResult::Broken)
    }

    async fn break_block(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        pos: puffkin::plugin::world::BlockPos,
    ) -> wasmtime::Result<bool> {
        let player = accessor.get_res(&player)?;
        let internal_pos = puffkin_util::math::position::BlockPos::new(pos.x, pos.y, pos.z);
        run_blocking(accessor, move || {
            player.break_block(&player.world(), &internal_pos)
        })
        .await
    }

    async fn swing_hand(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        hand: puffkin::plugin::common::Hand,
    ) -> wasmtime::Result<()> {
        let player = accessor.get_res(&player)?;
        let internal_hand = from_wasm_hand(hand);
        run_blocking(accessor, move || {
            player
                .living_entity
                .swing(internal_hand, &SwingAnimationImpl::DEFAULT, true);
        })
        .await
    }

    async fn set_ender_chest_item(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        slot: u8,
        stack: Option<Resource<WitHostItemStack>>,
    ) -> wasmtime::Result<()> {
        let stack = if let Some(stack_res) = stack {
            accessor.take_res(stack_res)?.lock().await.clone()
        } else {
            puffkin_data::item_stack::ItemStack::EMPTY.clone()
        };
        let player = accessor.get_res(&player)?;

        let ec = player.ender_chest_inventory();
        ec.set_stack(slot as usize, stack.clone());

        // If the player currently has their ender chest screen open, sync slot
        let sync_id = {
            let screen_handler_arc = player.current_screen_handler.lock_ignore_poison().clone();
            let handler = screen_handler_arc.lock_ignore_poison();
            if let Some(generic) = handler
                .as_any()
                .downcast_ref::<GenericContainerScreenHandler>()
                && generic.inventory.as_any().is::<EnderChestInventory>()
            {
                Some(handler.sync_id())
            } else {
                None
            }
        };
        if let Some(sync_id) = sync_id {
            let stack_serializer = ItemStackSerializer::from(stack);
            let packet = CSetContainerSlot::new(sync_id as i8, 0, slot as i16, &stack_serializer);
            player.send_client_packet(&packet).await;
        }

        Ok(())
    }

    async fn clear_ender_chest(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
    ) -> wasmtime::Result<()> {
        let player = accessor.get_res(&player)?;
        let ec = player.ender_chest_inventory();
        ec.clear();

        // If the player currently has their ender chest screen open, sync all slots
        let sync_id = {
            let screen_handler_arc = player.current_screen_handler.lock_ignore_poison().clone();
            let handler = screen_handler_arc.lock_ignore_poison();
            if let Some(generic) = handler
                .as_any()
                .downcast_ref::<GenericContainerScreenHandler>()
                && generic.inventory.as_any().is::<EnderChestInventory>()
            {
                Some(handler.sync_id())
            } else {
                None
            }
        };
        if let Some(sync_id) = sync_id {
            let empty_serializer =
                ItemStackSerializer::from(puffkin_data::item_stack::ItemStack::EMPTY.clone());
            for slot in 0..27 {
                let packet =
                    CSetContainerSlot::new(sync_id as i8, 0, slot as i16, &empty_serializer);
                player.send_client_packet(&packet).await;
            }
        }

        Ok(())
    }

    async fn delete_message_by_signature(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        signature: Vec<u8>,
    ) -> wasmtime::Result<()> {
        let player = accessor.get_res(&player)?;
        if let Some(client) = player.client.java() {
            let packet =
                puffkin_protocol::java::client::play::CDeleteChat::from_signature(&signature);
            client.try_send_packet(&packet);
        }
        Ok(())
    }

    async fn delete_message_by_id(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        signature_id: i32,
    ) -> wasmtime::Result<()> {
        let player = accessor.get_res(&player)?;
        if let Some(client) = player.client.java() {
            let packet =
                puffkin_protocol::java::client::play::CDeleteChat::from_cache_id(signature_id);
            client.try_send_packet(&packet);
        }
        Ok(())
    }

    async fn transfer(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        host: String,
        port: u16,
    ) -> wasmtime::Result<bool> {
        let player = accessor.get_res(&player)?;
        run_blocking(accessor, move || player.transfer(&host, port).is_some()).await
    }

    async fn open_ender_chest(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
    ) -> wasmtime::Result<()> {
        let player = accessor.get_res(&player)?;

        run_blocking(accessor, move || {
            player.open_ender_chest();
        })
        .await
    }

    async fn set_gamemode(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        mode: puffkin::plugin::common::GameMode,
    ) -> wasmtime::Result<bool> {
        let player = accessor.get_res(&player)?;
        let mode = from_wasm_game_mode(mode);

        run_blocking(accessor, move || player.set_gamemode(mode)).await
    }

    async fn set_permission_level(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        level: puffkin::plugin::permission::PermissionLevel,
    ) -> wasmtime::Result<()> {
        let (player, server) = accessor.with(|mut host| -> wasmtime::Result<_> {
            let state = host.get();
            Ok((
                state.get(&player)?.clone(),
                state.require_server().cloned()?,
            ))
        })?;
        let level = from_wit_permission_level(level);

        run_blocking(accessor, move || {
            let command_dispatcher = server.command_dispatcher.load();
            player.set_permission_lvl(&server, level, &command_dispatcher);
        })
        .await
    }

    async fn has_permission(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        node: String,
    ) -> wasmtime::Result<bool> {
        let (player, server) = accessor.with(|mut host| -> wasmtime::Result<_> {
            let state = host.get();
            Ok((
                state.get(&player)?.clone(),
                state.require_server().cloned()?,
            ))
        })?;

        run_blocking(accessor, move || player.has_permission(&server, &node)).await
    }

    async fn add_effect(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        effect: puffkin::plugin::status_effect::StatusEffectInstance,
    ) -> wasmtime::Result<()> {
        let player = accessor.get_res(&player)?;
        let effect_type = super::status_effect::from_wasm_status_effect_type(effect.effect_type);
        let Some(status_effect) =
            puffkin_data::effect::StatusEffect::from_name(effect_type.to_name())
        else {
            return Ok(());
        };
        let effect = puffkin_data::potion::Effect {
            effect_type: status_effect,
            duration: effect.duration as i32,
            amplifier: effect.amplifier,
            ambient: effect.ambient,
            show_particles: effect.show_particles,
            show_icon: effect.show_icon,
            blend: false,
        };

        run_blocking(accessor, move || {
            player.add_effect(effect);
        })
        .await
    }

    async fn add_post_effect(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        effect: String,
    ) -> wasmtime::Result<bool> {
        let player = accessor.get_res(&player)?;
        Ok(player.add_post_effect(effect))
    }

    async fn remove_post_effect(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        effect: String,
    ) -> wasmtime::Result<bool> {
        let player = accessor.get_res(&player)?;
        Ok(player.remove_post_effect(&effect))
    }

    async fn clear_post_effects(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
    ) -> wasmtime::Result<u32> {
        let player = accessor.get_res(&player)?;
        Ok(player.clear_post_effects() as u32)
    }

    async fn send_post_effects(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
    ) -> wasmtime::Result<()> {
        let player = accessor.get_res(&player)?;
        player.send_post_effects();
        Ok(())
    }

    async fn heal(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        amount: f32,
    ) -> wasmtime::Result<()> {
        let player = accessor.get_res(&player)?;

        run_blocking(accessor, move || player.heal(amount)).await
    }

    async fn damage(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        amount: f32,
        damage_type: WitDamageType,
    ) -> wasmtime::Result<()> {
        let player = accessor.get_res(&player)?;
        let damage_type = from_wit_damage_type(damage_type);

        run_blocking(accessor, move || {
            player.damage(&*player, amount, damage_type);
        })
        .await
    }

    async fn kill(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
    ) -> wasmtime::Result<()> {
        let player = accessor.get_res(&player)?;

        run_blocking(accessor, move || player.kill()).await
    }

    async fn teleport(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        position: puffkin::plugin::common::Position,
        yaw: Option<f32>,
        pitch: Option<f32>,
        world: Resource<World>,
    ) -> wasmtime::Result<()> {
        let (player, world) = accessor.with(|mut host| -> wasmtime::Result<_> {
            let state = host.get();
            Ok((state.get(&player)?.clone(), state.take(world)?))
        })?;
        let position = from_wasm_position(position);

        // TODO: relative teleport flags and taking passengers along.
        run_blocking(accessor, move || {
            player.teleport_with_cause(
                position,
                yaw,
                pitch,
                world,
                puffkin_core::plugin::player::player_teleport::TeleportCause::Plugin,
            );
        })
        .await
    }

    async fn teleport_world(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        world: Resource<World>,
        position: puffkin::plugin::common::Position,
        yaw: Option<f32>,
        pitch: Option<f32>,
    ) -> wasmtime::Result<()> {
        let (player, world) = accessor.with(|mut host| -> wasmtime::Result<_> {
            let state = host.get();
            Ok((state.get(&player)?.clone(), state.take(world)?))
        })?;
        let position = from_wasm_position(position);
        let runtime = tokio::runtime::Handle::current();
        let level_info = world.level_info.load();
        let yaw = yaw.unwrap_or(level_info.spawn_yaw);
        let pitch = pitch.unwrap_or(level_info.spawn_pitch);
        drop(level_info);

        run_blocking(accessor, move || {
            runtime.block_on(player.teleport_world_with_cause(
                world,
                position,
                Some(yaw),
                Some(pitch),
                puffkin_core::plugin::player::player_teleport::TeleportCause::Plugin,
            ));
        })
        .await
    }

    async fn respawn(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
    ) -> wasmtime::Result<()> {
        let player = accessor.get_res(&player)?;
        let runtime = tokio::runtime::Handle::current();

        run_blocking(accessor, move || runtime.block_on(player.respawn())).await
    }

    async fn open_gui(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        gui: Resource<puffkin::plugin::gui::Gui>,
    ) -> wasmtime::Result<()> {
        let (player, gui) = accessor.with(|mut host| -> wasmtime::Result<_> {
            let state = host.get();
            let gui = state.take(gui)?;
            Ok((state.get(&player)?.clone(), gui))
        })?;

        let gui = gui.lock().await.clone();

        run_blocking(accessor, move || {
            player.increment_screen_handler_sync_id();
            let sync_id = player.screen_handler_sync_id.load(Ordering::Relaxed);
            let screen_handler: Arc<
                std::sync::Mutex<dyn puffkin_inventory::screen_handler::ScreenHandler>,
            > = Arc::new(std::sync::Mutex::new(PluginScreenHandler::new(
                sync_id,
                player.inventory(),
                &gui,
            )));
            player.open_handled_screen_direct(screen_handler, &gui.title);
        })
        .await
    }

    async fn close_inventory(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
    ) -> wasmtime::Result<()> {
        let player = accessor.get_res(&player)?;
        run_blocking(accessor, move || {
            player.close_handled_screen();
        })
        .await
    }

    async fn drop_held_item(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        drop_all: bool,
    ) -> wasmtime::Result<()> {
        let player = accessor.get_res(&player)?;
        run_blocking(accessor, move || {
            player.drop_held_item(drop_all);
        })
        .await
    }

    async fn drop_item(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        item: Resource<WitHostItemStack>,
    ) -> wasmtime::Result<()> {
        let stack = accessor.take_res(item)?.lock().await.clone();
        if stack.is_empty() {
            return Ok(());
        }
        let player = accessor.get_res(&player)?;
        run_blocking(accessor, move || {
            player.drop_item(stack);
        })
        .await
    }

    async fn ban(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        options: puffkin::plugin::player::BanPlayerOptions,
    ) -> wasmtime::Result<()> {
        let puffkin::plugin::player::BanPlayerOptions {
            reason,
            source,
            expires_at_utc,
            duration_seconds,
            kick_if_online,
            log_to_console,
        } = options;
        let (player, server, reason) = accessor.with(|mut host| -> wasmtime::Result<_> {
            let state = host.get();
            Ok((
                state.get(&player)?.clone(),
                state.require_server().cloned()?,
                reason.map(|t| state.take(t)).transpose()?,
            ))
        })?;
        let expires = parse_ban_expiry(expires_at_utc, duration_seconds);

        run_blocking(accessor, move || {
            player.ban_explicit(
                &server,
                reason,
                source,
                expires,
                kick_if_online,
                log_to_console,
            );
        })
        .await
    }

    async fn ban_ip(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        options: puffkin::plugin::player::BanIpOptions,
    ) -> wasmtime::Result<()> {
        let puffkin::plugin::player::BanIpOptions {
            reason,
            source,
            expires_at_utc,
            duration_seconds,
            kick_matching_players,
            log_to_console,
        } = options;
        let (player, server, reason) = accessor.with(|mut host| -> wasmtime::Result<_> {
            let state = host.get();
            Ok((
                state.get(&player)?.clone(),
                state.require_server().cloned()?,
                reason.map(|t| state.take(t)).transpose()?,
            ))
        })?;
        let expires = parse_ban_expiry(expires_at_utc, duration_seconds);

        run_blocking(accessor, move || {
            player.ban_ip_explicit(
                &server,
                reason,
                source,
                expires,
                kick_matching_players,
                log_to_console,
            );
        })
        .await
    }

    async fn set_food_level(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        level: u8,
    ) -> wasmtime::Result<()> {
        let player = accessor.get_res(&player)?;

        player.set_food_level(level);
        Ok(())
    }

    async fn set_experience_level(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        level: i32,
    ) -> wasmtime::Result<()> {
        let player = accessor.get_res(&player)?;

        run_blocking(accessor, move || player.set_experience_level(level, true)).await
    }

    async fn set_experience_progress(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        progress: f32,
    ) -> wasmtime::Result<()> {
        let player = accessor.get_res(&player)?;

        run_blocking(accessor, move || {
            player.set_experience(
                player.experience_level.load(Ordering::Relaxed),
                progress,
                player.experience_points.load(Ordering::Relaxed),
            );
        })
        .await
    }

    async fn set_experience_points(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        points: i32,
    ) -> wasmtime::Result<()> {
        let player = accessor.get_res(&player)?;

        run_blocking(accessor, move || {
            player.set_experience(
                player.experience_level.load(Ordering::Relaxed),
                player.experience_progress.load(),
                points,
            );
        })
        .await
    }

    async fn add_experience_levels(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        levels: i32,
    ) -> wasmtime::Result<()> {
        let player = accessor.get_res(&player)?;

        run_blocking(accessor, move || player.add_experience_levels(levels)).await
    }

    async fn add_experience_points(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        points: i32,
    ) -> wasmtime::Result<()> {
        let player = accessor.get_res(&player)?;

        run_blocking(accessor, move || player.add_experience_points(points)).await
    }

    async fn award_advancement_criterion(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        advancement_id: String,
        criterion: String,
    ) -> wasmtime::Result<bool> {
        let player = accessor.get_res(&player)?;
        let Some(advancement) = crate::advancement::find_advancement(&advancement_id) else {
            return Ok(false);
        };

        run_blocking(accessor, move || {
            let result = {
                let mut guard = player.advancements.lock_ignore_poison();
                guard.award(advancement, &criterion)
            };

            PlayerAdvancement::finish_award(&player, advancement, result);
            if result.awarded() {
                let mut guard = player.advancements.lock_ignore_poison();
                guard.flush_dirty(&player, true);
            }
            result.awarded()
        })
        .await
    }

    async fn award_advancement(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<Player>,
        advancement_id: String,
    ) -> wasmtime::Result<bool> {
        let player = accessor.get_res(&player)?;
        let Some(advancement) = crate::advancement::find_advancement(&advancement_id) else {
            return Ok(false);
        };

        run_blocking(accessor, move || {
            let result = {
                let mut guard = player.advancements.lock_ignore_poison();
                let progress = guard.progress.get_mut_or_start_progress(advancement);
                if progress.is_done() {
                    return false;
                }
                let remaining: Vec<Arc<str>> = progress.get_remaining_criteria().collect();
                let mut result = AdvancementAward::default();
                for criterion in remaining {
                    result = result.combine(guard.award(advancement, &criterion));
                }
                result
            };

            PlayerAdvancement::finish_award(&player, advancement, result);
            if result.awarded() {
                let mut guard = player.advancements.lock_ignore_poison();
                guard.flush_dirty(&player, true);
            }
            result.awarded()
        })
        .await
    }
}

impl puffkin::plugin::player::HostJavaPlayer for PluginHostState {
    fn get_version(
        &mut self,
        player: Resource<puffkin::plugin::player::JavaPlayer>,
    ) -> wasmtime::Result<puffkin::plugin::player::JavaMinecraftVersion> {
        let player = self.get(&player)?.clone();

        let client = player
            .client
            .java()
            .ok_or_else(|| wasmtime::Error::msg("Not a java player"))?;
        Ok(to_wasm_java_version(client.version.load()))
    }

    fn get_connection_id(
        &mut self,
        player: Resource<puffkin::plugin::player::JavaPlayer>,
    ) -> wasmtime::Result<u64> {
        let player = self.get(&player)?.clone();

        let client = player
            .client
            .java()
            .ok_or_else(|| wasmtime::Error::msg("Not a java player"))?;
        Ok(client.id)
    }

    fn send_raw_packet(
        &mut self,
        player: Resource<puffkin::plugin::player::JavaPlayer>,
        packet_id: i32,
        payload: Vec<u8>,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?.clone();

        let client = player
            .client
            .java()
            .ok_or_else(|| wasmtime::Error::msg("Not a java player"))?;
        client.try_enqueue_raw_packet_direct(packet_id, &payload);
        Ok(())
    }

    fn get_brand(
        &mut self,
        player: Resource<puffkin::plugin::player::JavaPlayer>,
    ) -> wasmtime::Result<String> {
        let player = self.get(&player)?.clone();

        let client = player
            .client
            .java()
            .ok_or_else(|| wasmtime::Error::msg("Not a java player"))?;
        Ok(client.brand.load().as_ref().clone().unwrap_or_default())
    }

    fn get_server_address(
        &mut self,
        player: Resource<puffkin::plugin::player::JavaPlayer>,
    ) -> wasmtime::Result<String> {
        let player = self.get(&player)?.clone();

        let client = player
            .client
            .java()
            .ok_or_else(|| wasmtime::Error::msg("Not a java player"))?;
        Ok(client.server_address.clone())
    }

    fn get_settings(
        &mut self,
        player: Resource<puffkin::plugin::player::JavaPlayer>,
    ) -> wasmtime::Result<puffkin::plugin::player::JavaPlayerSettings> {
        let player = self.get(&player)?.clone();

        let config = player.config.load();
        let mask = config.skin_parts;
        let mut parts = SkinParts::empty();
        if mask & 0x01 != 0 {
            parts |= SkinParts::CAPE;
        }
        if mask & 0x02 != 0 {
            parts |= SkinParts::JACKET;
        }
        if mask & 0x04 != 0 {
            parts |= SkinParts::LEFT_SLEEVE;
        }
        if mask & 0x08 != 0 {
            parts |= SkinParts::RIGHT_SLEEVE;
        }
        if mask & 0x10 != 0 {
            parts |= SkinParts::LEFT_PANTS_LEG;
        }
        if mask & 0x20 != 0 {
            parts |= SkinParts::RIGHT_PANTS_LEG;
        }
        if mask & 0x40 != 0 {
            parts |= SkinParts::HAT;
        }

        Ok(puffkin::plugin::player::JavaPlayerSettings {
            locale: config.locale.clone(),
            view_distance: config.view_distance.get(),
            chat_mode: to_wasm_chat_mode(&config.chat_mode),
            chat_colors: config.chat_colors,
            skin_parts: parts,
            main_hand: match config.main_hand {
                puffkin_util::Hand::Left => puffkin::plugin::common::Hand::Left,
                puffkin_util::Hand::Right => puffkin::plugin::common::Hand::Right,
            },
            text_filtering: config.text_filtering,
            server_listing: config.server_listing,
        })
    }

    fn get_scoreboard(
        &mut self,
        player: Resource<puffkin::plugin::player::JavaPlayer>,
    ) -> wasmtime::Result<Resource<puffkin::plugin::scoreboard::Scoreboard>> {
        let player = self.get(&player)?.clone();
        self.add(crate::state::ScoreboardProvider::Player(player))
    }

    fn reset_scoreboard(
        &mut self,
        player: Resource<puffkin::plugin::player::JavaPlayer>,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?.clone();
        player.reset_scoreboard();
        Ok(())
    }

    fn send_game_event(
        &mut self,
        player: Resource<puffkin::plugin::player::JavaPlayer>,
        event: puffkin::plugin::player::ClientGameEvent,
        value: f32,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?.clone();

        let internal_event = from_wit_client_game_event(event);
        player.send_game_event(internal_event, value);
        Ok(())
    }

    fn send_entity_status(
        &mut self,
        player: Resource<puffkin::plugin::player::JavaPlayer>,
        entity_id: i32,
        status: puffkin::plugin::entity_statuses::EntityStatus,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?.clone();

        // SAFETY: The WIT enum variants and discriminants are 1:1 generated from entity_statuses.json
        let internal_status: puffkin_data::entity_status::EntityStatus =
            unsafe { std::mem::transmute(status as u8) };
        let packet = puffkin_protocol::java::client::play::CEntityStatus::new(
            entity_id,
            internal_status as u8 as i8,
        );
        player.try_send_client_packet(&packet);
        Ok(())
    }

    fn send_raw_packet_data_unobserved(
        &mut self,
        player: Resource<puffkin::plugin::player::JavaPlayer>,
        data: Vec<u8>,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?.clone();
        let client = player
            .client
            .java()
            .ok_or_else(|| wasmtime::Error::msg("Not a java player"))?;
        client.try_enqueue_packet_data_unobserved(bytes::Bytes::from(data));
        Ok(())
    }

    fn store_cookie(
        &mut self,
        player: Resource<puffkin::plugin::player::JavaPlayer>,
        name: String,
        value: Vec<u8>,
    ) -> wasmtime::Result<Result<(), String>> {
        let player = self.get(&player)?;
        let client =
            (player.client.java()).ok_or_else(|| wasmtime::Error::msg("Not a java player"))?;
        Ok(client
            .store_cookie(&name, &value)
            .map_err(|error| error.to_string()))
    }

    fn drop(&mut self, rep: Resource<puffkin::plugin::player::JavaPlayer>) -> wasmtime::Result<()> {
        self.drop(rep)
    }
}

impl puffkin::plugin::player::HostJavaPlayerWithStore<PluginHostState>
    for HasSelf<PluginHostState>
{
    async fn send_packet(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<puffkin::plugin::player::JavaPlayer>,
        packet: puffkin::plugin::java_packets::ClientboundPacket,
    ) -> wasmtime::Result<()> {
        let player = accessor.get_res(&player)?;

        let client = player
            .client
            .java()
            .ok_or_else(|| wasmtime::Error::msg("Not a java player"))?;
        if let Some(bytes) = crate::generated_packets::serialize_java_packet(
            &packet,
            puffkin_data::packet::CURRENT_MC_VERSION,
        ) {
            client.try_enqueue_packet_data(bytes);
        } else {
            accessor.with(|mut host| host.get().warn_about_lost_packet(&packet));
        }
        Ok(())
    }

    async fn get_cookie(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<puffkin::plugin::player::JavaPlayer>,
        name: String,
    ) -> wasmtime::Result<Result<Option<Vec<u8>>, String>> {
        let player = accessor.get_res(&player)?.clone();
        let client =
            (player.client.java()).ok_or_else(|| wasmtime::Error::msg("Not a java player"))?;
        let cookie = client.request_cookie(&name).await;
        Ok(cookie
            .map(|cookie| cookie.map(Into::into))
            .map_err(|error| error.to_string()))
    }

    async fn send_custom_payload(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<puffkin::plugin::player::JavaPlayer>,
        channel: String,
        data: Vec<u8>,
    ) -> wasmtime::Result<()> {
        let player = accessor.get_res(&player)?.clone();

        if let puffkin_core::net::ClientPlatform::Java(_) = player.client.as_ref() {
            player
                .send_client_packet(&puffkin_protocol::java::client::play::CCustomPayload::new(
                    &channel, &data,
                ))
                .await;
        }
        Ok(())
    }

    async fn send_resource_pack(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<puffkin::plugin::player::JavaPlayer>,
        pack: puffkin::plugin::player::JavaResourcePack,
    ) -> wasmtime::Result<()> {
        let player = accessor.get_res(&player)?;

        let uuid = Uuid::from_wit(&pack.id);
        let prompt_message = pack
            .prompt_message
            .map(|t| accessor.take_res(t))
            .transpose()?;

        player.send_resource_pack(
            &puffkin_protocol::java::client::play::CAddResourcePack::new(
                &uuid,
                &pack.url,
                &pack.hash,
                pack.forced,
                prompt_message,
            ),
        );
        Ok(())
    }

    async fn remove_resource_pack(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<puffkin::plugin::player::JavaPlayer>,
        id: puffkin::plugin::uuid::Uuid,
    ) -> wasmtime::Result<()> {
        accessor
            .get_res(&player)?
            .remove_resource_packs(Some(Uuid::from_wit(&id)));
        Ok(())
    }

    async fn clear_resource_packs(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<puffkin::plugin::player::JavaPlayer>,
    ) -> wasmtime::Result<()> {
        accessor.get_res(&player)?.remove_resource_packs(None);
        Ok(())
    }

    #[allow(clippy::too_many_lines)]
    async fn show_dialog(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<puffkin::plugin::player::JavaPlayer>,
        dialog: Dialog,
    ) -> wasmtime::Result<()> {
        let (player, protocol_dialog) = accessor.with(|mut host| -> wasmtime::Result<_> {
            let state = host.get();
            let player = state.get(&player)?.clone();
            let protocol_dialog = super::events::dialog::protocol_dialog_from_wasm(state, &dialog);
            Ok((player, protocol_dialog))
        })?;

        let operation = async move {
            if let Some(server) = player.world().server.upgrade() {
                let mut event =
                    puffkin_core::plugin::api::events::dialog::dialog_show::DialogShowEvent::new(
                        player.clone(),
                        protocol_dialog.clone(),
                    );
                event = server.plugin_manager.fire(&server, event).await;
                if event.cancelled {
                    return Ok(());
                }
            }

            if let puffkin_core::net::ClientPlatform::Java(client) = player.client.as_ref() {
                match client.connection_state.load() {
                    puffkin_protocol::ConnectionState::Config => {
                        client.try_send_packet(
                            &puffkin_protocol::java::client::config::CConfigShowDialog::new(
                                puffkin_protocol::IdOr::Value(DialogNBT::from_dialog(
                                    &protocol_dialog,
                                )),
                            ),
                        );
                    }
                    puffkin_protocol::ConnectionState::Play => {
                        client.try_send_packet(
                            &puffkin_protocol::java::client::play::CPlayShowDialog::new(
                                puffkin_protocol::IdOr::Value(DialogNBT::from_dialog(
                                    &protocol_dialog,
                                )),
                            ),
                        );
                    }
                    _ => {}
                }
            }

            Ok(())
        };

        in_active_context(accessor, operation).await?
    }

    async fn clear_dialog(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<puffkin::plugin::player::JavaPlayer>,
    ) -> wasmtime::Result<()> {
        let player = accessor.with(|mut host| -> wasmtime::Result<_> {
            let state = host.get();
            let player = state.get(&player)?.clone();
            Ok(player)
        })?;

        let operation = async move {
            if let Some(server) = player.world().server.upgrade() {
                let mut event =
                    puffkin_core::plugin::api::events::dialog::dialog_clear::DialogClearEvent::new(
                        player.clone(),
                    );
                event = server.plugin_manager.fire(&server, event).await;
                if event.cancelled {
                    return Ok(());
                }
            }

            if let puffkin_core::net::ClientPlatform::Java(client) = player.client.as_ref() {
                match client.connection_state.load() {
                    puffkin_protocol::ConnectionState::Config => {
                        client.try_send_packet(
                            &puffkin_protocol::java::client::config::CConfigClearDialog::new(),
                        );
                    }
                    puffkin_protocol::ConnectionState::Play => {
                        client.try_send_packet(
                            &puffkin_protocol::java::client::play::CPlayClearDialog::new(),
                        );
                    }
                    _ => {}
                }
            }

            Ok(())
        };

        in_active_context(accessor, operation).await?
    }

    async fn kick(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<puffkin::plugin::player::JavaPlayer>,
        options: puffkin::plugin::player::JavaKickOptions,
    ) -> wasmtime::Result<()> {
        let (player, reason) = accessor.with(|mut host| -> wasmtime::Result<_> {
            let state = host.get();
            let player = state.get(&player)?.clone();
            let reason = state.take(options.reason)?;
            Ok((player, reason))
        })?;

        if options.log_to_console {
            tracing::info!(
                "Kicking Java player {} ({}): {}",
                player.gameprofile.name,
                player.gameprofile.id,
                reason.clone().to_pretty_console()
            );
        }

        let operation = async move {
            if let Some(server) = player.world().server.upgrade()
                && let Some(player_arc) = player.world().get_player_by_uuid(player.gameprofile.id)
            {
                let mut event =
                    puffkin_core::plugin::api::events::player::player_kick::PlayerKickEvent::new(
                        player_arc,
                        reason.clone().to_pretty_console(),
                    );
                event = server.plugin_manager.fire(&server, event).await;
                if event.cancelled {
                    return Ok(());
                }
            }

            let send_packet = options.teardown_policy
                != puffkin::plugin::player::SocketTeardownPolicy::DropConnection;
            if let puffkin_core::net::ClientPlatform::Java(java) = player.client.as_ref() {
                java.kick_explicit(&reason, send_packet).await;
            }

            Ok(())
        };

        in_active_context(accessor, operation).await?
    }
}

impl puffkin::plugin::player::HostBedrockPlayer for PluginHostState {
    fn get_version(
        &mut self,
        player: Resource<puffkin::plugin::player::BedrockPlayer>,
    ) -> wasmtime::Result<puffkin::plugin::player::BedrockMinecraftVersion> {
        let player = self.get(&player)?;

        if let puffkin_core::net::ClientPlatform::Bedrock(client) = player.client.as_ref() {
            Ok(to_wasm_bedrock_version(client.version.load()))
        } else {
            Ok(puffkin::plugin::player::BedrockMinecraftVersion::Unknown)
        }
    }

    fn get_protocol_version(
        &mut self,
        player: Resource<puffkin::plugin::player::BedrockPlayer>,
    ) -> wasmtime::Result<u32> {
        let player = self.get(&player)?;

        if let puffkin_core::net::ClientPlatform::Bedrock(client) = player.client.as_ref() {
            Ok(client.protocol_version.load(Ordering::Relaxed))
        } else {
            Ok(0)
        }
    }

    fn get_connection_id(
        &mut self,
        player: Resource<puffkin::plugin::player::BedrockPlayer>,
    ) -> wasmtime::Result<u64> {
        let player = self.get(&player)?;

        if let puffkin_core::net::ClientPlatform::Bedrock(client) = player.client.as_ref() {
            Ok(client.id)
        } else {
            Ok(0)
        }
    }

    fn send_raw_packet(
        &mut self,
        player: Resource<puffkin::plugin::player::BedrockPlayer>,
        packet_id: u16,
        payload: Vec<u8>,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?.clone();

        if let puffkin_core::net::ClientPlatform::Bedrock(client) = player.client.as_ref() {
            client.try_enqueue_raw_packet_direct(packet_id, &payload);
        }
        Ok(())
    }

    fn get_ability(
        &mut self,
        player: Resource<puffkin::plugin::player::BedrockPlayer>,
        ability: puffkin::plugin::player::BedrockAbility,
    ) -> wasmtime::Result<bool> {
        let player = self.get(&player)?.clone();

        let ability = from_wasm_bedrock_ability(ability);
        let abilities = player.abilities.lock_ignore_poison();

        match ability {
            puffkin_protocol::bedrock::client::update_abilities::Ability::Build
            | puffkin_protocol::bedrock::client::update_abilities::Ability::Mine => {
                Ok(abilities.allow_modify_world)
            }
            puffkin_protocol::bedrock::client::update_abilities::Ability::Invulnerable => {
                Ok(abilities.invulnerable)
            }
            puffkin_protocol::bedrock::client::update_abilities::Ability::Flying => {
                Ok(abilities.flying)
            }
            puffkin_protocol::bedrock::client::update_abilities::Ability::MayFly => {
                Ok(abilities.allow_flying)
            }
            puffkin_protocol::bedrock::client::update_abilities::Ability::Instabuild => {
                Ok(abilities.creative)
            }
            _ => Ok(false), // Most Bedrock-specific abilities aren't tracked in generic Abilities struct yet
        }
    }

    fn set_ability(
        &mut self,
        player: Resource<puffkin::plugin::player::BedrockPlayer>,
        ability: puffkin::plugin::player::BedrockAbility,
        value: bool,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?.clone();

        let ability = from_wasm_bedrock_ability(ability);
        {
            let mut abilities = player.abilities.lock_ignore_poison();
            match ability {
                puffkin_protocol::bedrock::client::update_abilities::Ability::Build
                | puffkin_protocol::bedrock::client::update_abilities::Ability::Mine => {
                    abilities.allow_modify_world = value;
                }
                puffkin_protocol::bedrock::client::update_abilities::Ability::Invulnerable => {
                    abilities.invulnerable = value;
                }
                puffkin_protocol::bedrock::client::update_abilities::Ability::Flying => {
                    abilities.flying = value;
                }
                puffkin_protocol::bedrock::client::update_abilities::Ability::MayFly => {
                    abilities.allow_flying = value;
                }
                puffkin_protocol::bedrock::client::update_abilities::Ability::Instabuild => {
                    abilities.creative = value;
                }
                _ => {} // Not supported yet
            }
        };
        player.send_abilities_update();
        Ok(())
    }

    fn get_status_flag(
        &mut self,
        player: Resource<puffkin::plugin::player::BedrockPlayer>,
        flag: puffkin::plugin::player::BedrockStatusFlag,
    ) -> wasmtime::Result<bool> {
        let player = self.get(&player)?.clone();

        let flag_index = from_wasm_bedrock_status_flag(flag);
        if flag_index < 64 {
            let flags = player
                .living_entity
                .entity
                .bedrock_flags
                .load(Ordering::Relaxed);
            Ok((flags & (1 << flag_index)) != 0)
        } else {
            let flags = player
                .living_entity
                .entity
                .bedrock_flags_two
                .load(Ordering::Relaxed);
            Ok((flags & (1 << (flag_index - 64))) != 0)
        }
    }

    fn get_settings(
        &mut self,
        player: Resource<puffkin::plugin::player::BedrockPlayer>,
    ) -> wasmtime::Result<puffkin::plugin::player::BedrockPlayerSettings> {
        let player = self.get(&player)?.clone();

        if let puffkin_core::net::ClientPlatform::Bedrock(client) = player.client.as_ref() {
            let data = client.client_data.load();
            (**data).as_ref().map_or_else(
                || Err(wasmtime::Error::msg("client data not available")),
                |data| {
                    Ok(puffkin::plugin::player::BedrockPlayerSettings {
                        game_version: data.game_version.clone(),
                        device_os: to_wasm_bedrock_device_os(data.device_os),
                        device_id: data.device_id.clone(),
                        device_model: data.device_model.clone(),
                        language_code: data.language_code.clone(),
                        current_input_mode: to_wasm_bedrock_input_mode(data.current_input_mode),
                        default_input_mode: to_wasm_bedrock_input_mode(data.default_input_mode),
                        ui_profile: to_wasm_bedrock_ui_profile(data.ui_profile),
                        gui_scale: data.gui_scale,
                        is_editor_mode: data.client_is_editor_capable,
                        max_view_distance: data.max_view_distance,
                        memory_tier: data.memory_tier,
                        graphics_mode: to_wasm_bedrock_graphics_mode(data.graphics_mode),
                        playfab_id: data.play_fab_id.clone(),
                        client_random_id: data.client_random_id,
                        platform_offline_id: data.platform_offline_id.clone(),
                        platform_online_id: data.platform_online_id.clone(),
                        skin_id: data.skin_id.clone(),
                        arm_size: data.arm_size.clone(),
                        is_persona_skin: data.persona_skin,
                        is_premium_skin: data.premium_skin,
                        is_trusted_skin: data.trusted_skin,
                    })
                },
            )
        } else {
            Err(wasmtime::Error::msg("not a bedrock player"))
        }
    }

    fn get_scoreboard(
        &mut self,
        player: Resource<puffkin::plugin::player::BedrockPlayer>,
    ) -> wasmtime::Result<Resource<puffkin::plugin::scoreboard::BedrockScoreboard>> {
        let player = self.get(&player)?.clone();
        self.add(player)
    }

    fn reset_scoreboard(
        &mut self,
        player: Resource<puffkin::plugin::player::BedrockPlayer>,
    ) -> wasmtime::Result<()> {
        let player = self.get(&player)?.clone();
        player.reset_scoreboard();
        Ok(())
    }

    fn drop(
        &mut self,
        rep: Resource<puffkin::plugin::player::BedrockPlayer>,
    ) -> wasmtime::Result<()> {
        self.drop(rep)
    }
}

impl puffkin::plugin::player::HostBedrockPlayerWithStore<PluginHostState>
    for HasSelf<PluginHostState>
{
    async fn set_status_flag(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<puffkin::plugin::player::BedrockPlayer>,
        flag: puffkin::plugin::player::BedrockStatusFlag,
        value: bool,
    ) -> wasmtime::Result<()> {
        let player = accessor.get_res(&player)?.clone();

        let flag_index = from_wasm_bedrock_status_flag(flag);
        if flag_index < 64 {
            let mut flags = player
                .living_entity
                .entity
                .bedrock_flags
                .load(Ordering::Relaxed);
            if value {
                flags |= 1 << flag_index;
            } else {
                flags &= !(1 << flag_index);
            }
            player
                .living_entity
                .entity
                .bedrock_flags
                .store(flags, Ordering::Relaxed);
        } else {
            let mut flags = player
                .living_entity
                .entity
                .bedrock_flags_two
                .load(Ordering::Relaxed);
            if value {
                flags |= 1 << (flag_index - 64);
            } else {
                flags &= !(1 << (flag_index - 64));
            }
            player
                .living_entity
                .entity
                .bedrock_flags_two
                .store(flags, Ordering::Relaxed);
        }

        let mut metadata = SyncedActorDataList(std::collections::HashMap::new());
        metadata.set(
            entity_data_key::FLAGS,
            MetadataValue::Int64(
                player
                    .living_entity
                    .entity
                    .bedrock_flags
                    .load(Ordering::Relaxed),
            ),
        );
        metadata.set(
            entity_data_key::FLAGS_TWO,
            MetadataValue::Int64(
                player
                    .living_entity
                    .entity
                    .bedrock_flags_two
                    .load(Ordering::Relaxed),
            ),
        );

        let packet = CSetActorData {
            target_runtime_id: VarULong(player.get_entity().entity_id as u64),
            actor_data: metadata,
            synced_properties: PropertySyncData {
                int_entries_list: std::collections::HashMap::new(),
                float_entries_list: std::collections::HashMap::new(),
            },
            tick: VarULong(0),
        };

        if let puffkin_core::net::ClientPlatform::Bedrock(client) = player.client.as_ref() {
            in_active_context(accessor, client.send_packet(&packet)).await?;
        }

        Ok(())
    }

    async fn send_packet(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<puffkin::plugin::player::BedrockPlayer>,
        packet: puffkin::plugin::bedrock_packets::ClientboundPacket,
    ) -> wasmtime::Result<()> {
        let player = accessor.get_res(&player)?.clone();

        if let Some(bytes) = crate::generated_packets::serialize_bedrock_packet(&packet) {
            in_active_context(accessor, player.client.send_packet_now_data(bytes)).await?;
        } else {
            accessor.with(|mut host| host.get().warn_about_lost_packet(&packet));
        }
        Ok(())
    }

    async fn open_form(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<puffkin::plugin::player::BedrockPlayer>,
        form: Form,
    ) -> wasmtime::Result<u32> {
        let player = accessor.get_res(&player)?.clone();

        if let puffkin_core::net::ClientPlatform::Bedrock(client) = player.client.as_ref() {
            let form_id = client.next_form_id.fetch_add(1, Ordering::Relaxed);

            let locale_str = player.config.load().locale.clone();
            let locale = Locale::from_str(&locale_str).unwrap_or(Locale::EnUs);

            let form_json = match form {
                Form::Simple(simple) => {
                    accessor.with(|mut host| host.get().serialize_simple_form(simple, locale))
                }
                Form::Modal(modal) => {
                    accessor.with(|mut host| host.get().serialize_modal_form(modal, locale))
                }
                Form::Custom(custom) => {
                    accessor.with(|mut host| host.get().serialize_custom_form(custom, locale))
                }
            };

            let packet = CModalFormRequest {
                form_id: puffkin_protocol::codec::var_uint::VarUInt(form_id),
                form_ui_json: form_json.to_string(),
            };
            in_active_context(accessor, client.send_packet(&packet)).await?;

            Ok(form_id)
        } else {
            Ok(0)
        }
    }

    async fn send_resource_packs_info(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<puffkin::plugin::player::BedrockPlayer>,
        info: puffkin::plugin::player::BedrockResourcePacksInfo,
    ) -> wasmtime::Result<()> {
        let player = accessor.get_res(&player)?.clone();

        if let puffkin_core::net::ClientPlatform::Bedrock(client) = player.client.as_ref() {
            let entries = info
                .packs
                .into_iter()
                .map(
                    |p| puffkin_protocol::bedrock::client::resource_packs_info::PackInfoData {
                        pack_id_version: PackIdVersion::new(Uuid::from_wit(&p.id), p.version),
                        pack_size: p.size,
                        cdn_url: p.download_url,
                        content_key: p.content_key.unwrap_or_default(),
                        subpack_name: p.sub_pack_name.unwrap_or_default(),
                        content_identity: p.content_id.unwrap_or_default(),
                        has_scripts: p.has_scripts,
                        is_addon_pack: p.addon_pack,
                        is_ray_tracing_capable: p.rtx_enabled,
                    },
                )
                .collect();

            let world_template_id = info
                .world_template_id
                .map_or_else(uuid::Uuid::nil, |id| Uuid::from_wit(&id));

            let packs_info =
                puffkin_protocol::bedrock::client::resource_packs_info::CResourcePacksInfo {
                    resource_pack_required: info.required,
                    has_addon_packs: info.has_addon_packs,
                    has_scripts: info.has_scripts,
                    force_disable_vibrant_visuals: info.is_vibrant_visuals_force_disabled,
                    world_template_id_and_version: PackIdVersion::new(
                        world_template_id,
                        info.world_template_version.unwrap_or_default(),
                    ),
                    resource_packs: entries,
                };

            in_active_context(accessor, client.send_packet(&packs_info)).await?;
        }
        Ok(())
    }
    async fn kick(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<puffkin::plugin::player::BedrockPlayer>,
        options: puffkin::plugin::player::BedrockKickOptions,
    ) -> wasmtime::Result<()> {
        let player = accessor.with(|mut host| -> wasmtime::Result<_> {
            let state = host.get();
            let player = state.get(&player)?.clone();
            Ok(player)
        })?;

        let disconnect_reason = from_wasm_bedrock_disconnect_reason(options.reason);
        if options.log_to_console {
            tracing::info!(
                "Kicking Bedrock player {} ({}) [Reason: {:?}]: {}",
                player.gameprofile.name,
                player.gameprofile.id,
                disconnect_reason,
                options.message
            );
        }

        let operation = async move {
            if let Some(server) = player.world().server.upgrade()
                && let Some(player_arc) = player.world().get_player_by_uuid(player.gameprofile.id)
            {
                let mut event =
                    puffkin_core::plugin::api::events::player::player_kick::PlayerKickEvent::new(
                        player_arc,
                        options.message.clone(),
                    );
                event = server.plugin_manager.fire(&server, event).await;
                if event.cancelled {
                    return Ok(());
                }
            }

            let send_packet = options.teardown_policy
                != puffkin::plugin::player::SocketTeardownPolicy::DropConnection;
            if let puffkin_core::net::ClientPlatform::Bedrock(bedrock) = player.client.as_ref() {
                bedrock
                    .kick_explicit(
                        disconnect_reason,
                        options.message,
                        options.skip_message,
                        options.filtered_message,
                        send_packet,
                    )
                    .await;
            }

            Ok(())
        };

        in_active_context(accessor, operation).await?
    }
}
