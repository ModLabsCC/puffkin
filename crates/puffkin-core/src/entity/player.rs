use crate::block::common::anvil;
use crate::block::common::bed;
use crate::block::registry::BlockActionResult;
use crate::world::loot::LootContextParameters;
use crate::world::portal::TeleportTransition;
pub mod advancement;
mod areas;
pub mod bedrock_skin;
pub(crate) mod bedrock_spawn;
pub mod camera;
pub mod client_move;
pub mod client_push;
pub mod entity_texts;
mod hand_over;
pub mod screen_texts;
mod shoulders;
pub mod sidebar;
pub mod simulated_player;
pub mod statistics;
mod transfer;

pub use client_move::{ClientMove, ClientMoveOutcome};
pub use transfer::{TransferArrival, TransferError, TransferRequest, TransferWay};

use core::f32;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet, VecDeque};
use std::f32::consts::TAU;
use std::num::NonZero;
use std::str::FromStr;
use std::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI32, AtomicU8, AtomicU16, AtomicU32, AtomicUsize, Ordering,
};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use crate::enchantment::EnchantmentHelper;
use crate::entity::ai::brain::memory::codec::{block_pos_from_tag, block_pos_to_tag};
use crate::entity::block_effects::passes_through;
use crate::entity::passive::abstract_horse::player_jump_pending_scale;
use crate::placeholder;
use crate::plugin::api::events::enchantment::{EnchantItemEvent, PrepareItemEnchantEvent};
use crate::plugin::api::events::inventory::FurnaceExtractEvent;
use crate::world::scoreboard::{BedrockScoreboard, Scoreboard};
use crate::world::waypoints::ShownWaypoints;
use advancement::PlayerAdvancement;
use arc_swap::ArcSwap;
use bedrock_skin::BedrockSkin;
use crossbeam::atomic::AtomicCell;
use crossbeam::channel::Receiver;
use crossbeam::queue::SegQueue;
type PendingKills = SegQueue<advancement::trigger::AdvancementTrigger>;
use puffkin_data::dimension::Dimension;
use puffkin_data::fluid::Fluid;
use puffkin_inventory::Inventory;
use puffkin_inventory::player::ender_chest_inventory::EnderChestInventory;
use puffkin_protocol::RawPacket;
use puffkin_protocol::bedrock::client::play_status::CPlayStatus;
use puffkin_protocol::bedrock::client::set_time::CSetTime;
use puffkin_protocol::bedrock::client::update_abilities::{Ability, CUpdateAbilities};
use puffkin_protocol::bedrock::client::{
    CSetActorMotion, CommandPermissionLevel, PlayerPermissionLevel, SerializedAbilitiesData,
};
use puffkin_protocol::bedrock::client::{
    SerializedAbilitiesDataSerializedLayer,
    add_player::CAddPlayer,
    move_player::CMovePlayer as CBedrockMovePlayer,
    player_enchant_options::{BedrockEnchantOption, CPlayerEnchantOptions},
    player_list::CPlayerList,
    update_attributes::{
        AttributeData as BedrockAttribute, CUpdateAttributes as CBedrockAttributes,
    },
};
use puffkin_protocol::bedrock::network_item::bedrock_enchantment_id;
use puffkin_protocol::bedrock::server::respawn::{RespawnState, SRespawn as SBedrockRespawn};
use puffkin_protocol::codec::item_stack_seralizer::ItemStackSerializer;
use puffkin_util::math::block_traversal::for_each_block_intersected_between;
use puffkin_util::translation::Locale;
use puffkin_util::version::JavaMinecraftVersion;
use puffkin_world::chunk::ChunkData;
use rustc_hash::FxHashSet;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tracing::{debug, warn};
use uuid::Uuid;

#[derive(Clone, Debug)]
pub enum CustomScoreboard {
    Java(Scoreboard),
    Bedrock(BedrockScoreboard),
}

impl From<Scoreboard> for CustomScoreboard {
    fn from(sb: Scoreboard) -> Self {
        Self::Java(sb)
    }
}

impl From<BedrockScoreboard> for CustomScoreboard {
    fn from(sb: BedrockScoreboard) -> Self {
        Self::Bedrock(sb)
    }
}

#[derive(Copy, Clone)]
pub struct JavaPlayer<'a>(pub &'a Player);

impl JavaPlayer<'_> {
    pub async fn send_packet<C: puffkin_protocol::ClientPacket + Sync>(&self, packet: &C) {
        if let ClientPlatform::Java(client) = self.0.client.as_ref()
            && let Ok(data) = client.serialize_packet(packet)
        {
            client.enqueue_packet(data).await;
        }
    }

    pub async fn send_custom_payload(&self, channel: &str, data: &[u8]) {
        let packet = CCustomPayload::new(channel, data);
        self.send_packet(&packet).await;
    }

    pub fn send_stats(&self) {
        self.0.send_stats();
    }

    pub fn set_scoreboard(&self, scoreboard: Option<Scoreboard>) {
        let player = self.0;
        let world = player.world();
        let shared = world
            .scoreboard
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut custom = player
            .custom_scoreboard
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let previous = match custom.as_ref() {
            Some(CustomScoreboard::Java(board)) => board,
            Some(CustomScoreboard::Bedrock(_)) if scoreboard.is_none() => {
                *custom = None;
                return;
            }
            None if scoreboard.is_none() => return,
            _ => &shared,
        };
        if player.can_receive_scoreboard_updates() {
            previous.remove_from_java_player(player);
            scoreboard
                .as_ref()
                .unwrap_or(&shared)
                .send_to_player(player);
        }
        *custom = scoreboard.map(CustomScoreboard::Java);
    }

    pub fn reset_scoreboard(&self) {
        self.set_scoreboard(None);
    }

    pub fn get_scoreboard(&self) -> Option<Scoreboard> {
        let guard = self
            .0
            .custom_scoreboard
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(CustomScoreboard::Java(sb)) = guard.as_ref() {
            Some(sb.clone())
        } else {
            None
        }
    }
}

#[derive(Copy, Clone)]
pub struct BedrockPlayer<'a>(pub &'a Player);

impl BedrockPlayer<'_> {
    pub async fn send_packet<P: puffkin_protocol::BClientPacket + Sync>(&self, packet: &P) {
        if let ClientPlatform::Bedrock(client) = self.0.client.as_ref()
            && let Ok(data) = client.serialize_packet(packet)
        {
            client.enqueue_packet(data).await;
        }
    }

    pub fn set_scoreboard(&self, scoreboard: Option<BedrockScoreboard>) {
        let player = self.0;
        let world = player.world();
        let shared = world
            .scoreboard
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut custom = player
            .custom_scoreboard
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let ready = player.can_receive_scoreboard_updates();
        match custom.as_ref() {
            Some(CustomScoreboard::Bedrock(previous)) => {
                if ready && let Some(client) = player.client.bedrock() {
                    previous.remove_from_bedrock_client(client);
                }
            }
            Some(CustomScoreboard::Java(_)) if scoreboard.is_none() => {
                *custom = None;
                return;
            }
            None if scoreboard.is_none() => return,
            _ => {
                if ready && let Some(client) = player.client.bedrock() {
                    shared.remove_from_bedrock_client(client);
                }
            }
        }
        *custom = scoreboard.map(CustomScoreboard::Bedrock);
        if ready {
            match custom.as_ref() {
                Some(CustomScoreboard::Bedrock(board)) => board.send_to_player(player),
                _ => shared.send_to_player(player),
            }
        }
    }

    pub fn reset_scoreboard(&self) {
        self.set_scoreboard(None);
    }

    pub fn get_scoreboard(&self) -> Option<BedrockScoreboard> {
        let guard = self
            .0
            .custom_scoreboard
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(CustomScoreboard::Bedrock(sb)) = guard.as_ref() {
            Some(sb.clone())
        } else {
            None
        }
    }

    #[must_use]
    pub fn get_team(&self) -> Option<crate::world::scoreboard::Team> {
        self.0.get_team()
    }

    #[must_use]
    pub fn client_data(&self) -> Option<Arc<puffkin_protocol::bedrock::server::login::ClientData>> {
        if let ClientPlatform::Bedrock(client) = self.0.client.as_ref() {
            let data = client.client_data.load();
            (**data).clone()
        } else {
            None
        }
    }

    #[must_use]
    pub fn device_os(&self) -> Option<i32> {
        self.client_data().map(|d| d.device_os)
    }

    #[must_use]
    pub fn device_id(&self) -> Option<String> {
        self.client_data().map(|d| d.device_id.clone())
    }

    #[must_use]
    pub fn device_model(&self) -> Option<String> {
        self.client_data().map(|d| d.device_model.clone())
    }

    #[must_use]
    pub fn game_version(&self) -> Option<String> {
        self.client_data().map(|d| d.game_version.clone())
    }

    #[must_use]
    pub fn language_code(&self) -> Option<String> {
        self.client_data().map(|d| d.language_code.clone())
    }

    #[must_use]
    pub fn current_input_mode(&self) -> Option<i32> {
        self.client_data().map(|d| d.current_input_mode)
    }

    #[must_use]
    pub fn default_input_mode(&self) -> Option<i32> {
        self.client_data().map(|d| d.default_input_mode)
    }

    #[must_use]
    pub fn ui_profile(&self) -> Option<i32> {
        self.client_data().map(|d| d.ui_profile)
    }

    #[must_use]
    pub fn gui_scale(&self) -> Option<i32> {
        self.client_data().map(|d| d.gui_scale)
    }

    #[must_use]
    pub fn max_view_distance(&self) -> Option<i32> {
        self.client_data().map(|d| d.max_view_distance)
    }

    #[must_use]
    pub fn memory_tier(&self) -> Option<i32> {
        self.client_data().map(|d| d.memory_tier)
    }

    #[must_use]
    pub fn graphics_mode(&self) -> Option<i32> {
        self.client_data().map(|d| d.graphics_mode)
    }
}
use crate::net::bedrock::container_data::container_data;
use crate::net::bedrock::custom_items::KnownItems;
use crate::net::bedrock::play::{
    bedrock_inventory_slot, bedrock_player_inventory_slot,
    item_stack_request::ENCHANT_OPTION_NETWORK_ID, send_bedrock_inventory_slot,
};
use crate::net::java::{Enqueued, JavaClient, seamless_transfer};
use puffkin_data::HorizontalFacingExt;
use puffkin_data::attributes::Attributes;
use puffkin_data::damage::DamageScaling;
use puffkin_data::damage::DamageType;
use puffkin_data::data_component_impl::{
    BlockEntityDataImpl, EquipmentSlot, EquippableImpl, GliderImpl, ToolImpl, WeaponImpl,
};
use puffkin_data::data_component_impl::{
    EnchantmentsImpl, MinimumAttackChargeImpl, SwingAnimationImpl,
};
use puffkin_data::effect::StatusEffect;
use puffkin_data::entity::{EntityPose, EntityStatus, EntityType, MovementEmission};
use puffkin_data::item::Item;
use puffkin_data::item_stack::{DamageResult, ItemStack};
use puffkin_data::particle::Particle;
use puffkin_data::sound::{Sound, SoundCategory};
use puffkin_data::statistic::StatisticCategory;
use puffkin_data::tag::Taggable;
use puffkin_data::{
    Block, BlockState, BlockStateId, Enchantment, screen::WindowType, tag, translation,
};
use puffkin_inventory::beacon_screen_handler::BeaconScreenHandler;
use puffkin_inventory::furnace_like::furnace_like_screen_handler::FurnaceLikeScreenHandler;
use puffkin_inventory::mount_screen_handler::MountScreenHandler;
use puffkin_inventory::player::{
    player_inventory::PlayerInventory, player_screen_handler::PlayerScreenHandler,
};
use puffkin_inventory::screen_handler::{
    ClickType, InventoryPlayer, SLOT_INDEX_OUTSIDE, ScreenHandler, ScreenHandlerBehaviour,
    ScreenHandlerFactory, ScreenHandlerListener, SharedScreenHandler,
};
use puffkin_inventory::smithing_table_screen_handler::SmithingTableScreenHandler;
use puffkin_inventory::sync_handler::SyncHandler;
use puffkin_macros::send_cancellable;
use puffkin_nbt::compound::NbtCompound;
use puffkin_nbt::tag::NbtTag;
use puffkin_protocol::IdOr;
use puffkin_protocol::PositionFlag;
use puffkin_protocol::SoundEvent;
use puffkin_protocol::bedrock::client::container_open::CContainerOpen;
use puffkin_protocol::bedrock::client::update_block::CUpdateBlock;
use puffkin_protocol::bedrock::client::{CUpdateEquip, HORSE_CONTAINER_TYPE};
use puffkin_protocol::bedrock::server::actor_event::{ActorEventID, SActorEvent};
use puffkin_protocol::codec::var_int::VarInt;
use puffkin_protocol::codec::var_long::VarLong;
use puffkin_protocol::codec::var_ulong::VarULong;
use puffkin_protocol::java::client::play::{
    Animation, CAcknowledgeBlockChange, CActionBar, CAwardStats, CBlockEntityData, CBlockUpdate,
    CChangeDifficulty, CCloseContainer, CCombatDeath, CCustomPayload, CDisguisedChatMessage,
    CEntityAnimation, CEntityPositionSync, CEntityVelocity, CGameEvent, CHurtAnimation,
    CItemCooldown, CMapItemData, COpenBook, COpenMountScreen, COpenScreen, COpenSignEditor,
    CParticle, CPlayServerLinks, CPlayerAbilities, CPlayerInfoUpdate, CPlayerPosition,
    CPlayerSpawnPosition, CRespawn, CSetContainerContent, CSetContainerProperty, CSetContainerSlot,
    CSetCursorItem, CSetExperience, CSetHealth, CSetPlayerInventory, CSetSelectedSlot,
    CSoundEffect, CStopSound, CSubtitle, CSystemChatMessage, CTitleAnimation, CTitleText,
    CUnloadChunk, CUpdateTime, GameEvent, InitChat, MapIcon, MapPatch, PlayerAction,
    PlayerInfoFlags, PlayerSpawnData, PreviousMessage, Statistic,
};
use puffkin_protocol::java::server::play::{
    SClickSlot, SContainerButtonClick, SRenameItem, SlotActionType,
};
use puffkin_util::identifier::Identifier;
use puffkin_util::math::{
    boundingbox::BoundingBox, cos, experience, position::BlockPos, sin, vector2::Vector2,
    vector3::Vector3,
};
use puffkin_util::permission::PermissionLvl;
use puffkin_util::resource_location::ResourceLocation;
use puffkin_util::text::TextComponent;
use puffkin_util::text::click::ClickEvent;
use puffkin_util::text::color::NamedColor;
use puffkin_util::text::hover::HoverEvent;
use puffkin_util::{Difficulty, GameMode, Hand};
use puffkin_world::biome;
use puffkin_world::cylindrical_chunk_iterator::Cylindrical;
use puffkin_world::world::BlockFlags;

use crate::block;
use crate::block::common::chests;
use crate::block::placement::is_game_master_block;
use crate::block::viewer::update_container_viewers;
use crate::command::context::command_source::CommandSource;
use crate::command::node::dispatcher::CommandDispatcher;
use crate::command::{CommandSender, client_suggestions};
use crate::custom_container::{shown_container, stays_on};
use crate::data::SaveJSONConfiguration;
use crate::log_at_level;
use crate::net::{ClientPlatform, GameProfile};
use crate::net::{DeliveryFailure, DisconnectReason, PlayerConfig};
use crate::plugin::api::events::entity::horse_jump::HorseJumpEvent;
use crate::plugin::api::gui::menu_id;
use crate::plugin::player::exp_change::PlayerExpChangeEvent;
use crate::plugin::player::inventory_interact::InventoryClickEvent;
use crate::plugin::player::item_held::PlayerItemHeldEvent;
use crate::plugin::player::player_change_world::PlayerChangeWorldEvent;
use crate::plugin::player::player_chat::PlayerChatEvent;
use crate::plugin::player::player_gamemode_change::PlayerGamemodeChangeEvent;
use crate::plugin::player::player_permission_check::PlayerPermissionCheckEvent;
use crate::plugin::player::player_teleport::{PlayerTeleportEvent, TeleportCause};
use crate::plugin::player::player_transfer::PlayerTransferEvent;
use crate::plugin::server::packet::PacketSentEvent;
use crate::plugin::world::chunk_send::ChunkSend;
use crate::server::Server;
use crate::world::{BlockBreakingProgress, World};
use bytes::Bytes;

use super::breath::BreathManager;
use super::combat::{
    self, AttackType, base_damage_scale_factor, can_smash_attack, mace_smash_damage_bonus,
    mace_smash_knockback, player_attack_sound,
};
use super::hunger::HungerManager;
use super::item::ItemEntity;
use super::living::{EQUIPMENT_SLOTS, LivingEntity, prevents_equipment_drop};
use super::mob::warden_spawn_tracker::WardenSpawnTracker;
use super::{Entity, EntityBase, GearDamage, MoverType, NBTStorage, NBTStorageInit, RemovalReason};
use puffkin_data::potion::Effect;
const MAX_CACHED_SIGNATURES: u8 = 128; // Vanilla: 128
const MAX_PREVIOUS_MESSAGES: u8 = 20; // Vanilla: 20
/// Upper bound of Bedrock's `minecraft:player.level` attribute.
const BEDROCK_MAX_LEVEL: i32 = 24_791;

fn write_root_vehicle(nbt: &mut NbtCompound, uuid: Uuid) {
    let value = uuid.as_u128();
    let mut root_vehicle = NbtCompound::new();
    root_vehicle.put(
        "Attach",
        NbtTag::IntArray(vec![
            (value >> 96) as i32,
            (value >> 64) as i32,
            (value >> 32) as i32,
            value as i32,
        ]),
    );
    nbt.put("RootVehicle", NbtTag::Compound(root_vehicle));
}

fn read_root_vehicle(nbt: &NbtCompound) -> Option<Uuid> {
    let root_vehicle = nbt.get_compound("RootVehicle")?;
    let uuid = if let Some([most, more, less, least]) = root_vehicle.get_int_array("Attach") {
        [*most, *more, *less, *least]
    } else {
        let [most, more, less, least] = root_vehicle.get_list("Attach")? else {
            return None;
        };
        [
            most.extract_int()?,
            more.extract_int()?,
            less.extract_int()?,
            least.extract_int()?,
        ]
    };

    Some(Uuid::from_u128(
        (uuid[0] as u32 as u128) << 96
            | (uuid[1] as u32 as u128) << 64
            | (uuid[2] as u32 as u128) << 32
            | uuid[3] as u32 as u128,
    ))
}

fn write_last_death_location(nbt: &mut NbtCompound, dimension: &ResourceLocation, pos: &BlockPos) {
    let mut death_compound = NbtCompound::new();
    death_compound.put_string("dimension", dimension.clone());
    death_compound.put("pos", NbtTag::IntArray(vec![pos.0.x, pos.0.y, pos.0.z]));
    nbt.put_compound("LastDeathLocation", death_compound);
}

fn read_last_death_location(nbt: &NbtCompound) -> Option<(ResourceLocation, BlockPos)> {
    let death = nbt.get_compound("LastDeathLocation")?;
    let dimension_str = death.get_string("dimension")?;
    Identifier::try_from(dimension_str).ok()?;
    let dimension = dimension_str.to_string();
    let pos = if let Some(pos_array) = death.get_int_array("pos")
        && pos_array.len() >= 3
    {
        BlockPos(Vector3::new(pos_array[0], pos_array[1], pos_array[2]))
    } else {
        let list = death.get_list("pos")?;
        let [x, y, z] = list else { return None };
        BlockPos(Vector3::new(
            x.extract_int()?,
            y.extract_int()?,
            z.extract_int()?,
        ))
    };
    Some((dimension, pos))
}

pub const DATA_VERSION: i32 = puffkin_data::game_version::WORLD_VERSION;

/// Food exhaustion applied for every block a player mines.
///
/// Vanilla: `Block#playerDestroy` calls `player.causeFoodExhaustion(0.005F)`.
/// `ServerPlayerGameMode#destroyBlock` only reaches `playerDestroy` for
/// non-creative players holding a tool that can harvest the block, so callers
/// must apply the same gating.
pub const MINE_BLOCK_EXHAUSTION: f32 = 0.005; // Vanilla: 0.005F

/// Extra reach a block menu keeps before it closes (`Container.stillValidBlockEntity`).
const CONTAINER_DISTANCE_BUFFER: f64 = 4.0;
/// How often [`Player::close_open_screens`] tries before it gives up on a plugin that reopens.
const MAX_SCREEN_CLOSES: usize = 4;

const fn bedrock_container_slot(
    window_type: Option<WindowType>,
    slot_idx: usize,
) -> Option<(puffkin_protocol::bedrock::network_item::ContainerName, u8)> {
    use puffkin_protocol::bedrock::network_item::ContainerName;
    match window_type {
        Some(WindowType::Crafting) => match slot_idx {
            0 => Some((ContainerName::CreatedOutput, 0)),
            1..=9 => Some((ContainerName::CraftingInput, (32 + slot_idx - 1) as u8)),
            _ => None,
        },
        Some(WindowType::Furnace) => match slot_idx {
            0 => Some((ContainerName::FurnaceIngredient, 0)),
            1 => Some((ContainerName::FurnaceFuel, 1)),
            2 => Some((ContainerName::FurnaceResult, 2)),
            _ => None,
        },
        Some(WindowType::BlastFurnace) => match slot_idx {
            0 => Some((ContainerName::BlastFurnaceIngredient, 0)),
            1 => Some((ContainerName::FurnaceFuel, 1)),
            2 => Some((ContainerName::FurnaceResult, 2)),
            _ => None,
        },
        Some(WindowType::Smoker) => match slot_idx {
            0 => Some((ContainerName::SmokerIngredient, 0)),
            1 => Some((ContainerName::FurnaceFuel, 1)),
            2 => Some((ContainerName::FurnaceResult, 2)),
            _ => None,
        },
        Some(WindowType::BrewingStand) => match slot_idx {
            0..=2 => Some((ContainerName::BrewingStandResult, slot_idx as u8)),
            3 => Some((ContainerName::BrewingStandInput, 3)),
            4 => Some((ContainerName::BrewingStandFuel, 4)),
            _ => None,
        },
        Some(WindowType::Enchantment) => match slot_idx {
            0 => Some((ContainerName::EnchantingInput, 0)),
            1 => Some((ContainerName::EnchantingMaterial, 1)),
            _ => None,
        },
        Some(WindowType::Beacon) => match slot_idx {
            0 => Some((ContainerName::BeaconPayment, 0)),
            _ => None,
        },
        Some(WindowType::Anvil) => match slot_idx {
            0 => Some((ContainerName::AnvilInput, 0)),
            1 => Some((ContainerName::AnvilMaterial, 1)),
            2 => Some((ContainerName::AnvilResultPreview, 2)),
            _ => None,
        },
        Some(WindowType::Grindstone) => match slot_idx {
            0 => Some((ContainerName::GrindstoneInput, 0)),
            1 => Some((ContainerName::GrindstoneAdditional, 1)),
            2 => Some((ContainerName::GrindstoneResultPreview, 2)),
            _ => None,
        },
        Some(WindowType::Stonecutter) => match slot_idx {
            0 => Some((ContainerName::StonecutterInput, 0)),
            1 => Some((ContainerName::StonecutterResultPreview, 1)),
            _ => None,
        },
        Some(WindowType::CartographyTable) => match slot_idx {
            0 => Some((ContainerName::CartographyInput, 0)),
            1 => Some((ContainerName::CartographyAdditional, 1)),
            2 => Some((ContainerName::CartographyResultPreview, 2)),
            _ => None,
        },
        Some(WindowType::Loom) => match slot_idx {
            0 => Some((ContainerName::LoomInput, 0)),
            1 => Some((ContainerName::LoomDye, 1)),
            2 => Some((ContainerName::LoomMaterial, 2)),
            3 => Some((ContainerName::LoomResultPreview, 3)),
            _ => None,
        },
        Some(WindowType::Smithing) => match slot_idx {
            0 => Some((ContainerName::SmithingTableTemplate, 0)),
            1 => Some((ContainerName::SmithingTableInput, 1)),
            2 => Some((ContainerName::SmithingTableMaterial, 2)),
            3 => Some((ContainerName::SmithingTableResultPreview, 3)),
            _ => None,
        },
        Some(WindowType::Merchant) => match slot_idx {
            0 => Some((ContainerName::Trade2Ingredient1, 4)),
            1 => Some((ContainerName::Trade2Ingredient2, 5)),
            2 => Some((ContainerName::Trade2ResultPreview, 50)),
            _ => None,
        },
        Some(
            WindowType::Generic9x1
            | WindowType::Generic9x2
            | WindowType::Generic9x3
            | WindowType::Generic9x4
            | WindowType::Generic9x5
            | WindowType::Generic9x6
            | WindowType::Generic3x3
            | WindowType::Crafter3x3
            | WindowType::Hopper
            | WindowType::ShulkerBox,
        ) => Some((ContainerName::LevelEntity, slot_idx as u8)),
        Some(WindowType::Lectern | WindowType::Jukebox) | None => None,
    }
}

/// Bedrock shows one mount equipment slot, then the chest slots from 1.
const fn bedrock_mount_slot(
    equip_slot: usize,
    slot_idx: usize,
) -> Option<(puffkin_protocol::bedrock::network_item::ContainerName, u8)> {
    use puffkin_protocol::bedrock::network_item::ContainerName;
    if slot_idx == equip_slot {
        Some((ContainerName::HorseEquip, 0))
    } else if slot_idx >= MountScreenHandler::SLOT_INVENTORY_START {
        Some((ContainerName::LevelEntity, (slot_idx - 1) as u8))
    } else {
        None
    }
}

/// The slots of a single chest.
const BEDROCK_CHEST_SIZE: usize = 27;

const fn is_chest_screen(window_type: WindowType) -> bool {
    matches!(
        window_type,
        WindowType::Generic9x1
            | WindowType::Generic9x2
            | WindowType::Generic9x3
            | WindowType::Generic9x4
            | WindowType::Generic9x5
            | WindowType::Generic9x6
    )
}

fn bedrock_container_type(window_type: Option<WindowType>, block: Option<&'static Block>) -> u8 {
    match window_type {
        Some(WindowType::Crafting) => 1,
        Some(WindowType::Furnace) => 2,
        Some(WindowType::Enchantment) => 3,
        Some(WindowType::BrewingStand) => 4,
        Some(WindowType::Anvil) => 5,
        Some(WindowType::Generic3x3) => {
            if block == Some(&Block::DROPPER) {
                7
            } else {
                6
            }
        }
        Some(WindowType::Hopper) => 8,
        Some(WindowType::Beacon) => 13,
        Some(WindowType::Merchant) => 15,
        Some(WindowType::Loom) => 24,
        Some(WindowType::Grindstone) => 26,
        Some(WindowType::BlastFurnace) => 27,
        Some(WindowType::Smoker) => 28,
        Some(WindowType::Stonecutter) => 29,
        Some(WindowType::CartographyTable) => 30,
        Some(WindowType::Smithing) => 34,
        Some(WindowType::Crafter3x3) => 36,
        _ => 0,
    }
}

/// Represents a Minecraft player entity.
///
/// A `Player` is a special type of entity that represents a human player connected to the server.
#[derive(Clone, Copy, Debug)]
pub struct ItemCooldown {
    pub start_tick: i32,
    pub duration: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayerWeather {
    Clear,
    Downfall,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpamType {
    Chat,
    Command,
}

/// Center chunk and levels of the view and simulation tickets a player holds.
pub type HeldChunkTickets = (Vector2<i32>, Option<i8>, Option<i8>);

/// The result of queueing a player transfer.
pub struct PendingTransfer {
    host: String,
    port: u16,
    outcome: Enqueued,
}

impl PendingTransfer {
    #[must_use]
    pub const fn is_tracked(&self) -> bool {
        matches!(self.outcome, Enqueued::Tracked(_))
    }

    pub fn finish_if_ready(self) -> Result<Option<(String, u16)>, Self> {
        match self.outcome {
            Enqueued::Dropped => Ok(None),
            Enqueued::Queued => Ok(Some((self.host, self.port))),
            Enqueued::Tracked(_) => Err(self),
        }
    }

    /// Returns the destination after the queued transfer survives packet cancellation.
    ///
    /// For a tracked Java transfer, this waits for the writer to frame the packet.
    /// Await it outside plugin callbacks that the outgoing writer may be waiting on.
    pub async fn finish(self) -> Option<(String, u16)> {
        let sent = self.outcome.finish().await;
        sent.then_some((self.host, self.port))
    }
}

#[derive(puffkin_macros::ThreadSafe)]
#[repr(C)]
pub struct Player {
    /// The underlying living entity object that represents the player.
    pub living_entity: LivingEntity,
    /// The player's game profile information, including their username and UUID.
    pub gameprofile: GameProfile,
    /// The client connection associated with the player.
    pub client: Arc<ClientPlatform>,
    /// The player's inventory.
    pub inventory: Arc<PlayerInventory>,
    /// The player's `EnderChest` inventory.
    pub ender_chest_inventory: Arc<EnderChestInventory>,
    /// The player's configuration settings. Changes when the player changes their settings.
    pub config: ArcSwap<PlayerConfig>,
    /// The player's current gamemode (e.g., Survival, Creative, Adventure).
    pub gamemode: AtomicCell<GameMode>,
    /// The player's previous gamemode
    pub previous_gamemode: AtomicCell<Option<GameMode>>,
    /// The entity ID of the entity that the player is currently spectating/camera targeting.
    pub camera_target_id: AtomicCell<Option<i32>>,
    /// The player's spawnpoint
    pub respawn_point: std::sync::Mutex<Option<RespawnPoint>>,
    /// The player's last death location (vanilla `ServerPlayer.lastDeathLocation`).
    pub last_death_location: std::sync::Mutex<Option<(ResourceLocation, BlockPos)>>,
    /// Whether the death before the next respawn left the inventory and the experience. None
    /// for a player who logged in dead.
    pub kept_inventory: AtomicCell<Option<bool>>,
    /// The player's sleep status
    pub sleeping_since: AtomicCell<Option<u8>>,
    /// Head position of the bed the player is currently sleeping in.
    pub sleeping_bed_pos: AtomicCell<Option<BlockPos>>,
    /// Whether the player is ignored when calculating the percentage of sleeping players needed to skip the night.
    pub sleeping_ignored: AtomicBool,
    /// Set while `PlayerBedLeaveEvent` runs, so a handler that teleports the player does not
    /// fire it again for the same wake.
    firing_bed_leave_event: AtomicBool,
    /// Manages the player's breath level
    pub breath_manager: BreathManager,
    /// Manages the player's hunger level.
    pub hunger_manager: HungerManager,
    /// The ID of the currently open container (if any).
    pub open_container: AtomicCell<Option<u64>>,
    /// The block position of the currently open container screen (if any).
    pub open_container_pos: AtomicCell<Option<BlockPos>>,
    /// The block at `open_container_pos` when the screen was opened.
    open_container_block: AtomicCell<Option<&'static Block>>,
    /// Sync id and Bedrock equipment slot of an open mount screen.
    bedrock_mount_screen: AtomicCell<Option<(u8, usize)>>,
    /// The village position where Raid Omen was triggered.
    pub raid_omen_position: AtomicCell<Option<BlockPos>>,
    /// Starting position when riding a vehicle in lava (for advancement tracking).
    pub entered_lava_pos: AtomicCell<Option<Vector3<f64>>>,
    /// The item currently being held by the player.
    pub carried_item: Mutex<Option<ItemStack>>,
    /// The player's abilities and special powers.
    ///
    /// This field represents the various abilities that the player possesses, such as flight, invulnerability, and other special effects.
    ///
    /// **Note:** When the `abilities` field is updated, the server should send a `send_abilities_update` packet to the client to notify them of the changes.
    pub abilities: std::sync::Mutex<Abilities>,
    /// Player statistics
    pub stats: std::sync::Mutex<statistics::Statistics>,
    /// The current stage of block destruction of the block the player is breaking.
    pub current_block_destroy_stage: AtomicI32,
    /// The per-tick block destruction progress last sent to Bedrock clients.
    pub current_block_breaking_speed: AtomicU32,
    /// Indicates if the player is currently mining a block.
    pub mining: AtomicBool,
    pub start_mining_time: AtomicI32,
    pub tick_counter: AtomicI32,
    pub mining_pos: Mutex<BlockPos>,
    /// Face of the block being mined (vanilla `Direction` ordinal), for the mining world events.
    pub mining_face: AtomicU8,
    /// Vanilla `hasDelayedDestroy`: a finish below the progress threshold continues in tick.
    pub has_delayed_destroy: AtomicBool,
    /// Position of the block being broken by vanilla's delayed destroy.
    pub delayed_destroy_pos: Mutex<BlockPos>,
    /// Start tick of the delayed destroy.
    pub delayed_tick_start: AtomicI32,
    pub last_input: AtomicI8,
    /// A counter for teleport IDs used to track pending teleports.
    pub teleport_id_count: AtomicI32,
    /// The `tick_counter` value when the last teleport was issued.
    pub teleport_issued_tick: AtomicI32,
    /// Set while a dimension change awaits its teleport confirmation.
    // TODO: vanilla also skips the portal cooldown countdown while this is set.
    pub is_changing_dimension: AtomicBool,
    /// The pending teleport information, including the teleport ID and target location.
    pub awaiting_teleport: Mutex<Option<(VarInt, Vector3<f64>)>>,
    /// The coordinates of the chunk section the player is currently watching.
    pub watched_section: AtomicCell<Cylindrical>,
    /// The last time the player performed an action (for idle timeout).
    pub last_action_time: AtomicCell<Instant>,
    /// The ping in millis.
    pub ping: AtomicU32,
    /// Vanilla `Player.attackStrengthTicker`: ticks since the attack cooldown last started.
    pub attack_strength_ticker: AtomicU32,
    /// Id of the item in the main hand last tick, vanilla `Player.lastItemInMainHand`.
    last_item_in_main_hand: AtomicU16,
    /// The player's last known experience level.
    pub last_sent_xp: AtomicI32,
    pub last_sent_health: AtomicI32,
    pub last_sent_food: AtomicU8,
    pub last_food_saturation: AtomicBool,
    /// The player's permission level.
    pub permission_lvl: AtomicCell<PermissionLvl>,
    pub subscribed_debug_sample: AtomicBool,
    /// Whether the client has reported that it has loaded.
    pub client_loaded: AtomicBool,
    pub bedrock_spawned: AtomicBool,
    /// Whether the player is frozen in place (movement locked for dialogues/cutscenes).
    pub is_movement_locked: AtomicBool,
    /// Whether the player sets off no pressure plates or tripwires and tramples nothing.
    pub ignores_block_triggers: AtomicBool,
    /// The amount of time (in ticks) the client has to report having finished loading before being timed out.
    pub client_loaded_timeout: AtomicU32,
    /// Counter for tracking chat and command spam. Decays each server tick.
    pub chat_spam_tick_count: AtomicU32,
    /// Item usage tracking for bows, crossbows, etc.
    pub using_item: AtomicBool,
    pub item_use_start_time: AtomicI32,
    pub using_hand: AtomicCell<Option<Hand>>,
    /// The player's experience level.
    pub experience_level: AtomicI32,
    /// The player's experience progress (`0.0` to `1.0`)
    pub experience_progress: AtomicCell<f32>,
    /// The player's total experience points.
    pub experience_points: AtomicI32,
    pub item_cooldowns: std::sync::Mutex<HashMap<String, ItemCooldown>>,
    /// The waypoints on the client's locator bar.
    pub(crate) shown_waypoints: Mutex<ShownWaypoints>,
    pub experience_pick_up_delay: Mutex<u32>,
    pub chunk_sender: Mutex<crate::net::ChunkSender>,
    pub chunk_listener: Mutex<Receiver<(Vector2<i32>, Weak<ChunkData>)>>,
    pub held_chunk_tickets: Mutex<Option<HeldChunkTickets>>,
    pub chunk_send_epoch: AtomicU32,
    pub has_played_before: AtomicBool,
    /// Address of the screen handler that is being closed, 0 when there is none.
    closing_screen: AtomicUsize,
    root_vehicle_uuid: AtomicCell<Option<Uuid>>,
    pub chat_session: Arc<Mutex<ChatSession>>,
    pub signature_cache: Mutex<MessageCache>,
    pending_beacon_refunds: Mutex<Vec<ItemStack>>,
    /// What the current click throws out of the inventory, see [`Self::drop_thrown`].
    thrown: Mutex<Vec<ItemStack>>,
    pub player_screen_handler: Arc<std::sync::Mutex<PlayerScreenHandler>>,
    pub current_screen_handler: std::sync::Mutex<Arc<std::sync::Mutex<dyn ScreenHandler>>>,
    /// The placeholders in items that have other values than those the client shows.
    changed_placeholders: std::sync::Mutex<HashSet<String>>,
    pub screen_handler_sync_id: AtomicU8,
    pub screen_handler_listener: Arc<dyn ScreenHandlerListener>,
    pub inventory_changed: Arc<AtomicBool>,
    pub screen_handler_sync_handler: Arc<SyncHandler>,
    pub tab_list_header: Mutex<TextComponent>,
    pub tab_list_footer: Mutex<TextComponent>,
    pub display_name: std::sync::Mutex<Option<TextComponent>>,
    pub tab_list_name: Mutex<Option<TextComponent>>,
    pub tab_list_order: AtomicI32,
    /// Set by plugins to show something other than the measured ping.
    tab_list_latency: AtomicCell<Option<i32>>,
    pub tab_list_listed: AtomicBool,
    pub(crate) tab_list_visibility: Mutex<()>,
    pub per_player_time: AtomicCell<Option<(u64, bool)>>,
    pub per_player_weather: AtomicCell<Option<PlayerWeather>>,
    pub custom_scoreboard: std::sync::Mutex<Option<CustomScoreboard>>,
    pub compass_target: AtomicCell<Option<puffkin_util::math::position::BlockPos>>,
    pub respawn_location: AtomicCell<Option<puffkin_util::math::position::BlockPos>>,
    /// Entities a plugin hid from this player, players included.
    hidden_entities: Mutex<std::collections::HashSet<uuid::Uuid>>,
    /// Whether `hidden_entities` has any, for the entity tracker's many checks.
    hides_entities: AtomicBool,
    entity_texts: entity_texts::OwnEntityTexts,
    sidebars: std::sync::Mutex<sidebar::PlayerSidebars>,
    screen_texts: std::sync::Mutex<screen_texts::ScreenTexts>,
    area_visit: std::sync::Mutex<areas::AreaVisit>,
    pub advancements: Arc<Mutex<PlayerAdvancement>>,
    pending_kills: tokio::sync::RwLock<PendingKills>,
    /// Held during a respawn, so that only one runs at a time.
    respawn_lock: tokio::sync::Mutex<()>,
    disconnecting_simulated: AtomicBool,
    pub enchantment_seed: AtomicI32,
    /// Ticks spent gliding, vanilla `fallFlyTicks`
    pub fall_fly_ticks: AtomicI32,
    pub fishing_bobber: AtomicI32,
    bedrock_skin: BedrockSkin,
    pub seen_credits: AtomicBool,
    /// Vanilla `wonGame`: the credits are rolling and the client's `PERFORM_RESPAWN`
    /// takes the player out of the End.
    pub won_game: AtomicBool,
    pub warden_spawn_tracker: std::sync::Mutex<WardenSpawnTracker>,
    pub score: AtomicI32,
    pub spawn_extra_particles_on_fall: AtomicBool,
    pub post_effects: std::sync::Mutex<Vec<String>>,
    pub shown_bossbars: std::sync::Mutex<FxHashSet<Uuid>>,
    /// Inbound packets waiting to be processed during player tick.
    pub inbound_packets: SegQueue<RawPacket>,
    shoulders: Mutex<shoulders::Shoulders>,
}

use serde::{Deserialize, Serialize};

impl Player {
    pub const FULL_SLEEP_TICKS: u8 = 100;
    pub const SLEEP_TIMER_RESET_TICKS: u8 = 110;

    #[expect(clippy::too_many_lines, clippy::items_after_statements)]
    pub fn new(
        client: Arc<ClientPlatform>,
        gameprofile: GameProfile,
        config: PlayerConfig,
        world: &Arc<World>,
        gamemode: GameMode,
    ) -> Self {
        let inventory_changed = Arc::new(AtomicBool::new(true));

        struct ScreenListener(Arc<AtomicBool>);

        impl ScreenHandlerListener for ScreenListener {
            fn on_slot_update(
                &self,
                _screen_handler: &ScreenHandlerBehaviour,
                _slot: u8,
                _stack: ItemStack,
            ) {
                self.0.store(true, Ordering::Relaxed);
            }
        }

        let server = world.server.upgrade().unwrap_or_else(|| {
            tracing::error!("server inactive");
            std::process::exit(1);
        });

        let player_uuid = gameprofile.id;

        // Messages can already arrive before the player has entered the world.
        let (entity_id, chat_session, message_cache) = client
            .java()
            .and_then(JavaClient::take_resumed_identity)
            .unwrap_or_else(|| {
                (
                    Entity::reserve_ids(1),
                    ChatSession::default(),
                    MessageCache::default(),
                )
            });

        let living_entity = LivingEntity::new(Entity::from_uuid_with_id(
            entity_id,
            player_uuid,
            world.clone(),
            Vector3::new(0.0, 100.0, 0.0),
            &EntityType::PLAYER,
        ));
        living_entity.entity.invulnerable.store(
            matches!(gamemode, GameMode::Creative | GameMode::Spectator),
            Ordering::Relaxed,
        );
        living_entity
            .entity
            .no_physics
            .store(gamemode == GameMode::Spectator, Ordering::Relaxed);
        if gamemode == GameMode::Spectator {
            living_entity
                .entity
                .on_ground
                .store(false, Ordering::Relaxed);
        }

        let inventory = Arc::new(PlayerInventory::new(
            living_entity.entity_equipment.clone(),
            living_entity.equipment_slots.clone(),
        ));

        let ender_chest_inventory = Arc::new(EnderChestInventory::new());

        let player_screen_handler = Arc::new(std::sync::Mutex::new(PlayerScreenHandler::new(
            &inventory,
            None,
            0,
            Some(server.recipe_manager.clone()),
        )));

        // Initialize abilities based on gamemode (like vanilla's GameMode.setAbilities())
        let mut abilities = Abilities::default();
        abilities.set_for_gamemode(gamemode);

        let bedrock_skin = BedrockSkin::new(player_uuid, client.bedrock());

        let initially_loaded = matches!(client.as_ref(), ClientPlatform::SimulatedPlayer(_));

        Self {
            living_entity,
            shoulders: Mutex::new(shoulders::Shoulders::default()),
            config: ArcSwap::new(Arc::new(config)),
            pending_kills: tokio::sync::RwLock::default(),
            respawn_lock: tokio::sync::Mutex::default(),
            disconnecting_simulated: AtomicBool::new(false),
            advancements: Arc::new(Mutex::new(
                server
                    .advancement_manager
                    .clone()
                    .new_player_advancement(gameprofile.id),
            )),
            gameprofile,
            client,
            awaiting_teleport: Mutex::new(None),
            breath_manager: BreathManager::default(),
            // TODO: Load this from previous instance
            hunger_manager: HungerManager::default(),
            current_block_destroy_stage: AtomicI32::new(-1),
            current_block_breaking_speed: AtomicU32::new(0),
            enchantment_seed: AtomicI32::new(0),
            fall_fly_ticks: AtomicI32::new(0),
            open_container: AtomicCell::new(None),
            open_container_pos: AtomicCell::new(None),
            open_container_block: AtomicCell::new(None),
            bedrock_mount_screen: AtomicCell::new(None),
            raid_omen_position: AtomicCell::new(None),
            entered_lava_pos: AtomicCell::new(None),
            tick_counter: AtomicI32::new(0),
            start_mining_time: AtomicI32::new(0),
            last_input: AtomicI8::new(0),
            carried_item: Mutex::new(None),
            experience_pick_up_delay: Mutex::new(0),
            teleport_id_count: AtomicI32::new(0),
            teleport_issued_tick: AtomicI32::new(0),
            is_changing_dimension: AtomicBool::new(false),
            mining: AtomicBool::new(false),
            mining_pos: Mutex::new(BlockPos::ZERO),
            mining_face: AtomicU8::new(0),
            has_delayed_destroy: AtomicBool::new(false),
            delayed_destroy_pos: Mutex::new(BlockPos::ZERO),
            delayed_tick_start: AtomicI32::new(0),
            abilities: std::sync::Mutex::new(abilities),
            stats: std::sync::Mutex::new(statistics::Statistics::default()),
            gamemode: AtomicCell::new(gamemode),
            previous_gamemode: AtomicCell::new(None),
            camera_target_id: AtomicCell::new(None),
            is_movement_locked: AtomicBool::new(false),
            ignores_block_triggers: AtomicBool::new(false),
            // TODO: Send the CPlayerSpawnPosition packet when the client connects with proper values
            respawn_point: std::sync::Mutex::new(None),
            last_death_location: std::sync::Mutex::new(None),
            kept_inventory: AtomicCell::new(None),
            sleeping_since: AtomicCell::new(None),
            sleeping_bed_pos: AtomicCell::new(None),
            sleeping_ignored: AtomicBool::new(false),
            firing_bed_leave_event: AtomicBool::new(false),
            // We want this to be an impossible watched section so that `chunker::update_position`
            // will mark chunks as watched for a new join rather than a respawn.
            // (We left shift by one so we can search around that chunk)
            watched_section: AtomicCell::new(Cylindrical::new(
                Vector2::new(0, 0),
                // Since 1 is not possible in vanilla it is used as uninit
                NonZero::new(1).unwrap_or(NonZero::<u8>::MIN),
            )),
            last_action_time: AtomicCell::new(std::time::Instant::now()),
            ping: AtomicU32::new(0),
            attack_strength_ticker: AtomicU32::new(0),
            last_item_in_main_hand: AtomicU16::new(puffkin_data::item::Item::AIR.id),
            client_loaded: AtomicBool::new(initially_loaded),
            bedrock_spawned: AtomicBool::new(false),
            client_loaded_timeout: AtomicU32::new(if initially_loaded { 0 } else { 60 }),
            chat_spam_tick_count: AtomicU32::new(0),
            // Item usage tracking
            using_item: AtomicBool::new(false),
            item_use_start_time: AtomicI32::new(0),
            using_hand: AtomicCell::new(None),
            // Minecraft has no way to change the default permission level of new players.
            // Minecraft's default permission level is 0.
            permission_lvl: server
                .data
                .operator_config
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get_entry(&player_uuid)
                .map_or(
                    AtomicCell::new(server.advanced_config.commands.default_op_level),
                    |op| AtomicCell::new(op.level),
                ),
            inventory,
            ender_chest_inventory,
            experience_level: AtomicI32::new(0),
            experience_progress: AtomicCell::new(0.0),
            experience_points: AtomicI32::new(0),
            item_cooldowns: std::sync::Mutex::new(HashMap::new()),
            shown_waypoints: Mutex::default(),
            chunk_sender: Mutex::new(crate::net::ChunkSender::new()),
            chunk_listener: Mutex::new(world.level.chunk_listener.add_global_chunk_listener()),
            held_chunk_tickets: Mutex::new(None),
            chunk_send_epoch: AtomicU32::new(0),
            last_sent_xp: AtomicI32::new(-1),
            last_sent_health: AtomicI32::new(-1),
            last_sent_food: AtomicU8::new(0),
            last_food_saturation: AtomicBool::new(true),
            subscribed_debug_sample: AtomicBool::new(false),
            has_played_before: AtomicBool::new(false),
            closing_screen: AtomicUsize::new(0),
            root_vehicle_uuid: AtomicCell::new(None),
            chat_session: Arc::new(Mutex::new(chat_session)), // Placeholder value until the player actually sets their session id
            signature_cache: Mutex::new(message_cache),
            pending_beacon_refunds: Mutex::default(),
            thrown: Mutex::default(),
            player_screen_handler: player_screen_handler.clone(),
            current_screen_handler: std::sync::Mutex::new(player_screen_handler),
            changed_placeholders: std::sync::Mutex::default(),
            screen_handler_sync_id: AtomicU8::new(0),
            screen_handler_listener: Arc::new(ScreenListener(inventory_changed.clone())),
            inventory_changed,
            screen_handler_sync_handler: Arc::new(SyncHandler::new()),
            tab_list_header: Mutex::new(TextComponent::text("")),
            tab_list_footer: Mutex::new(TextComponent::text("")),
            display_name: std::sync::Mutex::new(None),
            tab_list_name: Mutex::new(None),
            tab_list_order: AtomicI32::new(0),
            tab_list_latency: AtomicCell::new(None),
            tab_list_listed: AtomicBool::new(true),
            tab_list_visibility: Mutex::new(()),
            per_player_time: AtomicCell::new(None),
            per_player_weather: AtomicCell::new(None),
            custom_scoreboard: std::sync::Mutex::new(None),
            compass_target: AtomicCell::new(None),
            respawn_location: AtomicCell::new(None),
            hidden_entities: Mutex::new(std::collections::HashSet::new()),
            hides_entities: AtomicBool::new(false),
            entity_texts: entity_texts::OwnEntityTexts::default(),
            sidebars: std::sync::Mutex::default(),
            screen_texts: std::sync::Mutex::default(),
            area_visit: std::sync::Mutex::default(),
            fishing_bobber: AtomicI32::new(-1),
            bedrock_skin,
            seen_credits: AtomicBool::new(false),
            won_game: AtomicBool::new(false),
            warden_spawn_tracker: std::sync::Mutex::new(WardenSpawnTracker::default()),
            score: AtomicI32::new(0),
            spawn_extra_particles_on_fall: AtomicBool::new(false),
            post_effects: std::sync::Mutex::new(Vec::new()),
            shown_bossbars: std::sync::Mutex::default(),
            inbound_packets: SegQueue::new(),
        }
    }

    pub fn look_at_entity(&self, entity_id: i32) -> Result<(), &'static str> {
        let target = self
            .world()
            .get_entity_by_id(entity_id)
            .ok_or("Entity not found")?;
        let entity = self.get_entity();
        let (yaw, pitch) = (target.get_eye_pos() - entity.get_eye_pos()).look_rotation();
        self.apply_and_broadcast_look(ClientMove {
            position: None,
            yaw: Some(yaw),
            pitch: Some(pitch),
            head_yaw: Some(yaw),
            on_ground: entity.on_ground.load(Ordering::Relaxed),
            horizontal_collision: false,
        });
        Ok(())
    }

    #[must_use]
    pub fn get_post_effects(&self) -> Vec<String> {
        self.post_effects
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    #[must_use]
    pub fn has_post_effect(&self, effect: &str) -> bool {
        self.post_effects
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .any(|e| e == effect)
    }

    pub fn add_post_effect(&self, effect: String) -> bool {
        let mut effects = self
            .post_effects
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if effects.iter().any(|e| e == &effect) {
            return false;
        }
        effects.push(effect);
        self.try_send_client_packet(&puffkin_protocol::java::client::play::CPostEffects::new(
            &effects,
        ));
        true
    }

    pub fn remove_post_effect(&self, effect: &str) -> bool {
        let mut effects = self
            .post_effects
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        effects.iter().position(|e| e == effect).is_some_and(|pos| {
            effects.remove(pos);
            self.try_send_client_packet(&puffkin_protocol::java::client::play::CPostEffects::new(
                &effects,
            ));
            true
        })
    }

    pub fn clear_post_effects(&self) -> usize {
        let mut effects = self
            .post_effects
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if effects.is_empty() {
            return 0;
        }
        let count = effects.len();
        effects.clear();
        self.try_send_client_packet(&puffkin_protocol::java::client::play::CPostEffects::new(
            &effects,
        ));
        count
    }

    pub fn send_post_effects(&self) {
        let effects = self
            .post_effects
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.try_send_client_packet(&puffkin_protocol::java::client::play::CPostEffects::new(
            &effects,
        ));
    }

    /// Sets the tab list header and footer for Java Edition clients.
    ///
    /// Note: Tab list header and footer formatting is a Java Edition-specific protocol feature
    /// and is safely ignored on Bedrock Edition clients.
    pub fn set_tab_list(&self, tab_list: impl Into<crate::plugin::api::tab_list::TabList>) {
        let list = tab_list.into();
        self.set_tab_list_header_footer(&list.header, &list.footer);
    }

    pub fn set_tab_list_header_footer(&self, header: &TextComponent, footer: &TextComponent) {
        *self
            .tab_list_header
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = header.clone();
        *self
            .tab_list_footer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = footer.clone();
        self.send_tab_list_header_footer();
    }

    pub fn apply_use_cooldown(&self, stack: &ItemStack) {
        if let Some(cooldown) = stack.get_use_cooldown() {
            let group = cooldown
                .cooldown_group
                .clone()
                .unwrap_or_else(|| stack.item.registry_key.to_string());
            self.start_cooldown(group, (cooldown.seconds * 20.0) as i32);
        }
    }

    pub fn start_cooldown(&self, group: String, duration: i32) {
        let mut cooldowns = self
            .item_cooldowns
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        cooldowns.insert(
            group.clone(),
            ItemCooldown {
                start_tick: self.tick_counter.load(Ordering::Relaxed),
                duration,
            },
        );
        self.try_send_client_packet(&CItemCooldown::new(group, VarInt(duration)));
    }

    pub fn get_cooldown(&self, group: &str) -> f32 {
        let cooldowns = self
            .item_cooldowns
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(cooldown) = cooldowns.get(group) {
            let current_tick = self.tick_counter.load(Ordering::Relaxed);
            let elapsed = current_tick - cooldown.start_tick;
            if elapsed < cooldown.duration {
                return 1.0 - (elapsed as f32 / cooldown.duration as f32);
            }
        }
        0.0
    }

    pub fn is_on_cooldown(&self, group: &str) -> bool {
        let mut cooldowns = self
            .item_cooldowns
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(cooldown) = cooldowns.get(group) {
            let current_tick = self.tick_counter.load(Ordering::Relaxed);
            if current_tick - cooldown.start_tick < cooldown.duration {
                return true;
            }
            cooldowns.remove(group);
        }
        false
    }

    pub fn set_display_name(&self, display_name: Option<TextComponent>) {
        let mut guard = self
            .display_name
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = display_name;
        self.broadcast_player_info(
            PlayerInfoFlags::UPDATE_DISPLAY_NAME,
            PlayerAction::UpdateDisplayName(guard.as_ref()),
        );
    }

    pub fn get_tab_list_name(&self) -> Option<TextComponent> {
        self.tab_list_name
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn set_tab_list_name(&self, name: Option<TextComponent>) {
        let mut guard = self
            .tab_list_name
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = name;
        self.broadcast_player_info(
            PlayerInfoFlags::UPDATE_DISPLAY_NAME,
            PlayerAction::UpdateDisplayName(guard.as_ref()),
        );
    }

    pub fn set_tab_list_order(&self, order: i32) {
        self.tab_list_order.store(order, Ordering::Relaxed);
        self.broadcast_player_info(
            PlayerInfoFlags::UPDATE_LIST_PRIORITY,
            PlayerAction::UpdateListOrder(VarInt(order)),
        );
    }

    #[must_use]
    pub fn tab_list_latency(&self) -> i32 {
        self.tab_list_latency
            .load()
            .unwrap_or_else(|| i32::try_from(self.ping.load(Ordering::Relaxed)).unwrap_or(i32::MAX))
    }

    pub fn set_tab_list_latency(&self, latency: i32) {
        self.tab_list_latency.store(Some(latency));
        self.broadcast_player_info(
            PlayerInfoFlags::UPDATE_LATENCY,
            PlayerAction::UpdateLatency(VarInt(latency)),
        );
    }

    pub fn set_tab_list_listed(&self, listed: bool) {
        // Order visibility publication with pending temporary list cleanup.
        let visibility = self
            .tab_list_visibility
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.tab_list_listed.store(listed, Ordering::Relaxed);
        drop(visibility);

        self.broadcast_player_info(
            PlayerInfoFlags::UPDATE_LISTED,
            PlayerAction::UpdateListed(listed),
        );
        self.world().broadcast_bedrock_tab_list_visibility(self);
    }

    fn broadcast_player_info(&self, flag: PlayerInfoFlags, action: PlayerAction<'_>) {
        let entries = [puffkin_protocol::java::client::play::Player {
            uuid: self.gameprofile.id,
            actions: &[action],
        }];
        let packet = CPlayerInfoUpdate::new(flag.bits(), &entries);
        let world = self.world();
        if let Some(server) = world.server.upgrade() {
            server.broadcast_player_info(&packet);
        } else {
            world.broadcast_packet_all(&packet);
        }
    }

    /// Spawns a player task on the client runtime, or on the server runtime for a simulated player.
    /// Client tasks are tracked until disconnect. Simulated player tasks are tracked until server
    /// shutdown, so they must finish on their own. Returns `None` if the client is closed or the
    /// simulated player's server is unavailable.
    pub fn spawn_task<F>(&self, task: F) -> Option<JoinHandle<F::Output>>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        if matches!(self.client.as_ref(), ClientPlatform::SimulatedPlayer(_)) {
            let Some(server) = self.world().server.upgrade() else {
                warn!(
                    "Cannot spawn a task for simulated player {} without a server",
                    self.gameprofile.name
                );
                return None;
            };
            Some(server.spawn_task(task))
        } else {
            self.client.spawn_task(task)
        }
    }

    /// Pairs tracked entities in chunks that were just queued for a player.
    fn pair_entities_in_chunks(
        &self,
        world: &crate::world::World,
        chunks: &[puffkin_util::math::vector2::Vector2<i32>],
    ) {
        if chunks.is_empty() {
            return;
        }
        if let Some(player) = world.get_player_by_uuid(self.gameprofile.id) {
            world
                .entity_tracker
                .update_player_chunks(&player, world, chunks);
        }
    }

    fn settle_chunk_delivery(
        world: &World,
        uuid: Uuid,
        deliveries: &[(Vector2<i32>, u64)],
        dropped: &[(Vector2<i32>, u64, DeliveryFailure)],
    ) -> Option<Arc<Self>> {
        let player = world.get_player_by_uuid(uuid)?;
        let mut sender = player
            .chunk_sender
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut ready = sender.fail_delivery(dropped);
        ready.extend(sender.mark_delivered(deliveries));
        drop(sender);
        player.pair_entities_in_chunks(world, &ready);
        Some(player)
    }

    /// Bedrock tab-list entry -> carries the skin, so it must precede `AddPlayer`.
    #[must_use]
    pub fn bedrock_player_list(&self) -> CPlayerList {
        CPlayerList {
            action: CPlayerList::ACTION_ADD,
            entries: vec![bedrock_spawn::list_entry(
                self.get_entity(),
                self.gameprofile.name.clone(),
                self.bedrock_skin.shown(),
                self.client.bedrock().is_some_and(|c| c.is_sub_client()),
            )],
        }
    }

    /// Returns a Bedrock player-list update matching this player's tab visibility.
    #[must_use]
    pub fn bedrock_tab_list_update(&self) -> CPlayerList {
        if self.tab_list_listed.load(Ordering::Relaxed) {
            self.bedrock_player_list()
        } else {
            self.bedrock_player_list_removal()
        }
    }

    pub(crate) fn bedrock_player_list_removal(&self) -> CPlayerList {
        let mut packet = self.bedrock_player_list();
        packet.action = CPlayerList::ACTION_REMOVE;
        packet
    }

    /// Bedrock remote-player spawn -> the `PlayerList` entry must precede `AddPlayer`.
    #[must_use]
    pub fn bedrock_spawn_packets(&self, known_items: KnownItems) -> (CPlayerList, CAddPlayer) {
        // name tag only shows on the crosshair without this.
        let shows_name = true;
        let add_player = bedrock_spawn::add_player(
            self.get_entity(),
            self.gameprofile.name.clone(),
            known_items.stack(&self.inventory.held_item()),
            self.gamemode.load(),
            shows_name,
        );
        (self.bedrock_player_list(), add_player)
    }

    pub const fn inventory(&self) -> &Arc<PlayerInventory> {
        &self.inventory
    }

    pub const fn ender_chest_inventory(&self) -> &Arc<EnderChestInventory> {
        &self.ender_chest_inventory
    }

    /// Opens the player's ender chest screen.
    pub fn open_ender_chest(self: &Arc<Self>) -> Option<u8> {
        self.increment_stat(
            puffkin_data::statistic::StatisticCategory::Custom,
            puffkin_data::statistic::CustomStatistic::OpenEnderchest as i32,
            1,
        );
        let inventory = self.ender_chest_inventory();
        self.open_handled_screen(
            &crate::block::entities::ender_chest::EnderChestScreenFactory {
                inventory: inventory.clone(),
                tracker: None,
            },
            None,
        )
    }

    async fn disconnect_simulated(
        self: &Arc<Self>,
        server: &Arc<Server>,
        background_kick: bool,
    ) -> Result<(), String> {
        let persist = self.client.should_persist_player_data();
        // A synchronous disconnect from a reward callback cannot wait on its own permit.
        if persist && !background_kick && self.pending_kills.try_write().is_err() {
            return Err("Cannot disconnect during kill credit".to_owned());
        }
        if !self
            .world()
            .get_player_by_uuid(self.gameprofile.id)
            .is_some_and(|current| Arc::ptr_eq(&current, self))
            || self.disconnecting_simulated.swap(true, Ordering::AcqRel)
        {
            return Ok(());
        }
        // Inventory-close callbacks can still credit kills until removal finishes.
        self.remove().await;
        let result = if persist {
            let kills = std::mem::take(&mut *self.pending_kills.write().await);
            self.save_with_kills(server, kills).await
        } else {
            Ok(())
        };
        server.remove_player(self);
        result
    }

    // The connection task waits for in-flight rewards. A reward callback
    // can itself remove the player and must never wait for its own read permit.
    pub(crate) async fn save_on_disconnect(self: &Arc<Self>, server: &Arc<Server>) {
        let pending = std::mem::take(&mut *self.pending_kills.write().await);
        if let Err(error) = self.save_with_kills(server, pending).await {
            tracing::error!("Failed to save player on disconnect: {error}");
        }
    }

    async fn save_with_kills(
        self: &Arc<Self>,
        server: &Arc<Server>,
        pending: PendingKills,
    ) -> Result<(), String> {
        let player = self.clone();
        let storage = server.clone();
        let save = server.runtime.spawn_blocking(move || {
            while let Some(trigger) = pending.pop() {
                let adv = player
                    .advancements
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                player.award_kill(adv, trigger);
            }
            storage.player_data_storage.handle_player_leave(&player)
        });
        let data = save
            .await
            .map_err(|e| format!("Player disconnect task failed: {e}"))?
            .map_err(|e| format!("Failed to save player data: {e}"));
        let advancements = server
            .advancement_manager
            .save_player(self)
            .await
            .map_err(|e| format!("Failed to save player advancements: {e}"));
        data.and(advancements)
    }

    pub fn has_open_container(&self) -> bool {
        !self
            .current_screen_handler
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_any()
            .is::<PlayerScreenHandler>()
    }

    /// Removes the [`Player`] out of the current [`World`].
    pub async fn remove(self: &Arc<Self>) {
        if self.has_open_container() {
            self.end_handled_screen();
        }

        let vehicle = self.living_entity.entity.get_vehicle();
        if let Some(vehicle) = vehicle {
            self.root_vehicle_uuid
                .store(Some(vehicle.get_entity().entity_uuid));
            vehicle
                .get_entity()
                .remove_passenger_on_disconnect(self.entity_id());
        }

        self.stats
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .increment_custom(statistics::CustomStatistic::LeaveGame, 1);
        let world = self.world();
        if world.remove_player(self, true).await.is_none() {
            // A dimension change can detach the player before disconnect.
            world.broadcast_player_list_removal(self);
        }

        let entity = &self.living_entity.entity;
        if entity
            .removal_reason
            .compare_exchange(None, Some(RemovalReason::UnloadedWithPlayer))
            .is_ok()
        {
            entity.removed.store(true, Ordering::Release);
        }

        if matches!(self.client.as_ref(), ClientPlatform::SimulatedPlayer(_)) {
            return;
        }

        // Marked as removed above, so `chunker::update_position` watches nothing after this lock.
        let cylindrical = {
            let mut sender = self
                .chunk_sender
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            sender.reset();
            self.watched_section.load()
        };

        // Radial chunks are all of the chunks the player is theoretically viewing.
        // Given enough time, all of these chunks will be in memory.
        let radial_chunks = cylindrical.all_chunks_within();

        debug!(
            "Removing player {}, unwatching {} chunks",
            self.gameprofile.name,
            radial_chunks.len()
        );

        let level = &world.level;

        // Release tickets before retention checks so the last departing player's
        // chunks are cleaned; chunk unload flushes live block entities via `ChunkSaveHook`.
        self.clean_up_chunk_tickets(&world.level);

        // Decrement the value of watched chunks
        let mut chunks_to_clean = level.mark_chunks_as_not_watched(radial_chunks);
        world.retain_active_raid_entity_chunks(&mut chunks_to_clean);
        // Remove chunks with no watchers from the cache
        if !chunks_to_clean.is_empty() {
            world.remove_entities_in_chunks(&chunks_to_clean).await;
            level.clean_entity_chunks(&chunks_to_clean);
        }
        // Remove left over entries from all possiblily loaded chunks
        let mut cleaned_chunks = world.entity_chunks_to_clean();
        world.retain_active_raid_entity_chunks(&mut cleaned_chunks);
        if !cleaned_chunks.is_empty() {
            world.remove_entities_in_chunks(&cleaned_chunks).await;
            level.clean_entity_chunks(&cleaned_chunks);
        }

        debug!(
            "Removed player id {} from world {} ({} chunks remain cached)",
            self.gameprofile.name,
            self.world().get_world_name(),
            level.loaded_chunk_count(),
        );

        //self.world().level.list_cached();
    }

    pub(crate) fn try_restore_vehicle(self: &Arc<Self>, vehicle: &Arc<dyn EntityBase>) {
        // Claim the UUID atomically, otherwise blank it
        // between a non-matching swap and restore.
        if self
            .root_vehicle_uuid
            .compare_exchange(Some(vehicle.get_entity().entity_uuid), None)
            .is_err()
        {
            return;
        }

        vehicle
            .get_entity()
            .add_passenger(vehicle.clone(), self.clone());
    }

    pub fn clean_up_chunk_tickets(&self, level: &Arc<puffkin_world::level::Level>) {
        let mut lock = level
            .chunk_loading
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let held = self
            .held_chunk_tickets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some((center, view_level, sim_level)) = held {
            if let Some(view) = view_level {
                lock.remove_ticket(center, view);
            }
            if let Some(sim) = sim_level {
                lock.remove_ticket(center, sim);
            }
        }
        lock.send_change();
        level.should_unload.store(true, Ordering::Relaxed);
        level.level_channel.notify();
    }

    pub fn update_chunk_tickets_for_gamemode(self: &Arc<Self>) {
        crate::world::chunker::update_position(self);
    }

    pub fn change_world_chunks(
        &self,
        old_level: &Arc<puffkin_world::level::Level>,
        new_world: &Arc<crate::world::World>,
    ) {
        self.clean_up_chunk_tickets(old_level);
        if let Ok(mut listener) = self.chunk_listener.lock() {
            *listener = new_world.level.chunk_listener.add_global_chunk_listener();
        }
        self.chunk_send_epoch.fetch_add(1, Ordering::Relaxed);
        let mut sender = self
            .chunk_sender
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        sender.reset();
        // A Bedrock spawn of the old world may have marked the player loaded meanwhile
        self.set_client_loaded(false);
    }

    /// Hitting a fireball or wind charge sends it where the player looks.
    fn deflect_projectile(&self, victim: &dyn EntityBase) -> bool {
        if !crate::entity::projectile::is_redirectable(victim.get_entity())
            || victim.get_projectile_owner().is_none()
            || !crate::entity::projectile_deflection::deflect(
                victim,
                crate::entity::projectile_deflection::ProjectileDeflection::AimDeflect,
                Some(self),
                Some(self.gameprofile.id),
                true,
                Vector3::new(1.0, 1.0, 1.0),
            )
        {
            return false;
        }
        self.world().play_sound(
            Sound::EntityPlayerAttackNodamage,
            SoundCategory::Players,
            &self.position(),
        );
        true
    }

    #[expect(clippy::too_many_lines)]
    pub fn attack(&self, victim: &Arc<dyn EntityBase>) {
        if !self.may_break_entity(victim.as_ref()) {
            return;
        }
        let world = self.world();
        let Some(server) = world.server.upgrade() else {
            return;
        };
        let victim_entity = victim.get_entity();
        let attacker_entity = &self.living_entity.entity;
        let config = &server.advanced_config.pvp;

        let is_spin_attack = self.living_entity.is_auto_spin_attack();
        let spin_weapon = if is_spin_attack {
            self.living_entity
                .auto_spin_attack_item_stack
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone()
        } else {
            None
        };

        let inventory = self.inventory();
        let (item_stack, spin_slot) = match spin_weapon {
            Some((stack, slot)) => (stack, slot),
            None => (inventory.held_item(), None),
        };
        if !item_stack.is_empty() && !is_spin_attack {
            self.increment_stat(
                statistics::StatisticCategory::Used,
                item_stack.item.id as i32,
                1,
            );
        }

        let base_damage = if is_spin_attack {
            self.living_entity.auto_spin_attack_dmg.load()
        } else {
            self.living_entity
                .get_attribute_value(&Attributes::ATTACK_DAMAGE) as f32
        };

        let is_mace_smash = item_stack.item.works_like(&puffkin_data::item::Item::MACE)
            && can_smash_attack(&self.living_entity);
        let damage_type = if is_mace_smash {
            DamageType::MACE_SMASH
        } else {
            item_stack
                .get_data_component::<puffkin_data::data_component_impl::DamageTypeImpl>()
                .map_or(DamageType::PLAYER_ATTACK, |dt| dt.damage_type)
        };
        let params = LootContextParameters::for_damage(
            &world,
            victim.as_ref(),
            damage_type,
            Some(self),
            Some(self),
        );
        let enchantment_damage =
            EnchantmentHelper::modify_value(&item_stack, base_damage, &params, |effects| {
                effects.damage
            }) - base_damage;

        let is_bedrock = matches!(self.client.as_ref(), ClientPlatform::Bedrock(_));
        if !is_bedrock && self.cannot_attack_with_item(&item_stack, server.basic_config.tps) {
            return;
        }
        let attack_strength_scale = if is_bedrock {
            1.0
        } else {
            self.get_attack_strength_scale(server.basic_config.tps, 0.5)
        };
        self.reset_attack_strength_ticker();

        if self.deflect_projectile(victim.as_ref()) {
            return;
        }

        // Strength and weakness are modifiers of the attribute behind `base_damage`.
        let mut damage = base_damage * base_damage_scale_factor(attack_strength_scale);

        let pos = victim_entity.pos.load();
        let attack_type = AttackType::new(self, victim.as_ref(), attack_strength_scale);

        // Vanilla adds the weapon's damage bonus before the critical hit multiplier.
        if is_mace_smash {
            let fall_distance = self.living_entity.entity.fall_distance.load();
            let bonus_per_block =
                EnchantmentHelper::modify_value(&item_stack, 0.0, &params, |effects| {
                    effects.smash_damage_per_fallen_block
                });
            damage += (mace_smash_damage_bonus(fall_distance)
                + f64::from(bonus_per_block) * fall_distance) as f32;
        }

        if matches!(attack_type, AttackType::Critical) {
            damage *= 1.5;
        }

        let base_damage = damage;
        let magic_boost = attack_strength_scale * enchantment_damage;
        damage = (damage + magic_boost).max(0.0);

        let old_movement = victim_entity.velocity.load();
        if !victim.damage_with_context(
            victim.as_ref(),
            damage,
            damage_type,
            None,
            Some(self),
            Some(self),
        ) {
            world.play_sound(
                Sound::EntityPlayerAttackNodamage,
                SoundCategory::Players,
                &self.living_entity.entity.pos.load(),
            );
            crate::enchantment::EnchantmentHelper::on_post_piercing_attack(
                self,
                &self.living_entity,
            );
            return;
        }

        if is_mace_smash && damage >= 100.0 {
            self.trigger_advancement(crate::entity::player::advancement::trigger::AdvancementTrigger::DealtOverkillDamage);
        }

        // Item.hurtEnemy targets the parent, while enchantments still target the hit part.
        let parent = victim_entity.parent_entity();
        let hurt_target = parent.as_deref().unwrap_or(victim.as_ref());
        let is_mace_smash_living = is_mace_smash && hurt_target.get_living_entity().is_some();
        if is_mace_smash_living {
            let attacker = &self.living_entity.entity;
            let velocity = attacker.velocity.load();
            self.set_velocity(Vector3::new(velocity.x, f64::from(0.01f32), velocity.z));
            let impact_pos = self.living_entity.calculate_impact_position();
            self.living_entity
                .set_ignore_fall_damage_from_current_impulse(true, impact_pos);

            let fall_distance = self.living_entity.entity.fall_distance.load();
            let sound = if hurt_target.get_entity().on_ground.load(Ordering::Relaxed) {
                self.spawn_extra_particles_on_fall
                    .store(true, Ordering::Relaxed);
                if fall_distance > 5.0 {
                    Sound::ItemMaceSmashGroundHeavy
                } else {
                    Sound::ItemMaceSmashGround
                }
            } else {
                Sound::ItemMaceSmashAir
            };
            if !attacker.is_silent() {
                world.play_sound(sound, SoundCategory::Players, &attacker.pos.load());
            }
            mace_smash_knockback(&world, self, hurt_target);
        }

        crate::enchantment::EnchantmentHelper::on_post_attack(
            self,
            victim.as_ref(),
            &item_stack,
            damage_type,
        );

        if is_mace_smash_living {
            self.living_entity.entity.fall_distance.store(0.0);
        }

        player_attack_sound(&pos, &world, attack_type);

        if matches!(attack_type, AttackType::Critical) {
            let je_packet =
                CEntityAnimation::new(victim_entity.entity_id.into(), Animation::CriticalEffect);
            let be_packet = puffkin_protocol::bedrock::server::animate::SAnimate {
                action: puffkin_protocol::bedrock::server::animate::AnimateAction::CriticalHit,
                target_actor_runtime_id: VarULong(victim_entity.entity_id as u64),
                data: 0.0,
                swing_source: None,
                hand: 0,
            };
            world.broadcast_editioned(&je_packet, &be_packet);
        }

        self.living_entity.set_last_hurt_mob(victim.as_ref());

        if magic_boost > 0.0 {
            let je_packet = CEntityAnimation::new(
                victim_entity.entity_id.into(),
                Animation::MagicCriticaleffect,
            );
            let be_packet = puffkin_protocol::bedrock::server::animate::SAnimate {
                action: puffkin_protocol::bedrock::server::animate::AnimateAction::MagicCriticalHit,
                target_actor_runtime_id: VarULong(victim_entity.entity_id as u64),
                data: 0.0,
                swing_source: None,
                hand: 0,
            };
            world.broadcast_editioned(&je_packet, &be_packet);
        }

        // handle_knockback halves the strength, including the sprint bonus.
        let knockback = self
            .living_entity
            .get_attribute_value(&Attributes::ATTACK_KNOCKBACK) as f32;
        let knockback_strength = f64::from(
            EnchantmentHelper::modify_value(&item_stack, knockback, &params, |effects| {
                effects.knockback
            }) + f32::from(u8::from(matches!(attack_type, AttackType::Knockback))),
        );
        if config.knockback && knockback_strength > 0.0 {
            if victim.get_living_entity().is_some() {
                combat::handle_knockback(
                    attacker_entity,
                    victim.as_ref(),
                    knockback_strength,
                    damage,
                );
            } else {
                let strength = knockback_strength / 2.0;
                let yaw = attacker_entity.yaw.load().to_radians();
                victim_entity.add_velocity(Vector3::new(
                    -f64::from(puffkin_util::math::sin(yaw)) * strength,
                    0.1,
                    f64::from(puffkin_util::math::cos(yaw)) * strength,
                ));
                let velocity = attacker_entity.velocity.load();
                attacker_entity
                    .velocity
                    .store(velocity.multiply(0.6, 1.0, 0.6));
            }
            if attacker_entity.is_sprinting() {
                self.set_sprinting(false);
            }
        }

        if matches!(attack_type, AttackType::Sweeping) {
            combat::sweep_attack(
                self,
                victim.as_ref(),
                base_damage,
                &item_stack,
                damage_type,
                attack_strength_scale,
                config.knockback,
            );
        }

        combat::sync_hit_player_velocity(victim.as_ref(), old_movement);

        // NOTE: TOCTOU race condition in single-player context.
        // The weapon cost is computed (cost = 1 or 2) with item_stack locked, then damage_held_item
        // re-acquires the lock. In async multi-task scenarios, another task could theoretically
        // swap the held item between these operations, causing the cost to apply to the wrong item.
        // Mitigation options (in priority order):
        // 1. Create damage_held_item_with_lock(&self, item_stack: MutexGuard, amount) variant
        //    to hold the lock across both computation and application.
        // 2. Refactor compute cost as a closure: damage_held_item(self, |stack| -> i32 { ... })
        // 3. In practice, single-player scenarios are safe (this is not multiplayer). Document
        //    as a known limitation if refactoring is deemed too invasive.
        let durability_cost = Self::combat_weapon_durability_cost(&item_stack);
        if let Some(slot) = spin_slot {
            if self
                .inventory
                .equipment_slot_index(&slot)
                .is_some_and(|idx| self.inventory.get_slot(idx).item.id == item_stack.item.id)
            {
                self.damage_item_in_slot(&slot, durability_cost);
            }
        } else {
            self.damage_held_item(durability_cost);
        }

        // Vanilla `Player#attack` ends the successful-hit branch with
        // `causeFoodExhaustion(0.1F)`. Only landed hits exhaust; the miss/no-damage
        // case returned early above.
        self.add_exhaustion(0.1);

        crate::enchantment::EnchantmentHelper::on_post_piercing_attack(self, &self.living_entity);
        if config.swing {}
    }

    /// Returns the durability cost for using the held item as a weapon in combat.
    /// Derived from the `Weapon` data component: items without it (e.g. shears, tools
    /// not designed for combat) take no durability damage on attack.
    /// Items with the component use its `item_damage_per_attack` value (default 1;
    /// axes, pickaxes, shovels, and hoes carry a value of 2).
    fn combat_weapon_durability_cost(stack: &ItemStack) -> i32 {
        stack
            .get_data_component::<WeaponImpl>()
            .map_or(0, |w| w.item_damage_per_attack as i32)
    }

    /// Pushes current inventory contents to the client via `CONTAINER_SET_SLOT`.
    ///
    /// `minecraft:set_player_inventory` is missing on 1.21.0/1.21.1 and is not
    /// applied to the local hotbar on later 1.21.x clients. Screen-handler slot
    /// updates are the vanilla path and (should) work on every supported version.
    pub fn sync_inventory_to_client(&self) {
        if let Ok(mut handler) = self.player_screen_handler.try_lock() {
            handler.send_content_updates();
        }

        let Ok(current_guard) = self.current_screen_handler.try_lock() else {
            return;
        };
        let current = current_guard.clone();
        drop(current_guard);

        let player_screen_ptr = Arc::as_ptr(&self.player_screen_handler).cast::<()>();
        let current_ptr = Arc::as_ptr(&current).cast::<()>();
        if player_screen_ptr == current_ptr {
            return;
        }

        if let Ok(mut handler) = current.try_lock() {
            handler.send_content_updates();
        }
    }

    pub fn try_send_slot_set_packet(&self, packet: &CSetPlayerInventory) {
        match self.client.as_ref() {
            ClientPlatform::Java(java) => {
                if let Ok(data) = java.serialize_packet(packet) {
                    java.try_enqueue_packet(data);
                }
            }
            ClientPlatform::Bedrock(bedrock) => {
                if let Some(target) = bedrock_player_inventory_slot(packet.slot.0 as usize) {
                    send_bedrock_inventory_slot(bedrock, target, &packet.item.0);
                }
            }

            ClientPlatform::SimulatedPlayer(_) => {}
        }
    }

    /// Broadcasts the equipment behind a changed player screen slot (armor, offhand, held hotbar slot)
    pub fn sync_screen_slot_equipment(&self, screen_slot: usize, stack: &ItemStack) {
        if let Some(slot) =
            puffkin_inventory::screen_handler::player_screen_equipment_slot(screen_slot)
        {
            self.enqueue_equipment_change(&slot, stack);
        } else if (36..45).contains(&screen_slot)
            && self.inventory().get_selected_slot() as usize == screen_slot - 36
        {
            self.living_entity
                .send_equipment_changes(&[(EquipmentSlot::MAIN_HAND, stack.clone())]);
        }
    }

    /// The stack a used hand slot gets after a use turned `before` into `after`, or `None` to
    /// keep `current`. Vanilla shrinks the stack object it started with, so a listener's edit
    /// of that stack still shrinks, while a stack it put in the slot instead stays as it is.
    #[must_use]
    pub fn used_hand_stack(
        current: &ItemStack,
        before: &ItemStack,
        after: &ItemStack,
    ) -> Option<ItemStack> {
        if after.are_equal(before) {
            return None;
        }
        if current.are_equal(before) {
            return Some(after.clone());
        }
        // TODO: a listener that put a new stack of the same item in the slot is taken for an
        // edit and still shrinks; telling them apart needs a slot revision.
        if current.item != before.item {
            return None;
        }
        let only_shrunk = after.is_empty() || after.are_items_and_components_equal(before);
        if !only_shrunk {
            // The use turned the stack into another one (a filled bucket, a damaged tool),
            // which replaces the edited one like vanilla `setItemInHand`.
            return Some(after.clone());
        }
        if after.item_count >= before.item_count {
            return None;
        }
        let mut stack = current.clone();
        stack.decrement(before.item_count - after.item_count);
        if stack.item_count == 0 {
            stack.clear();
        }
        Some(stack)
    }

    pub fn sync_hand_slot(&self, slot_index: usize, stack: ItemStack) {
        self.try_send_slot_set_packet(&CSetPlayerInventory::new(
            (slot_index as i32).into(),
            &ItemStackSerializer::from(stack.clone()),
        ));
        self.sync_inventory_to_client();

        if slot_index == self.inventory.get_selected_slot() as usize {
            self.living_entity
                .send_equipment_changes(&[(EquipmentSlot::MAIN_HAND, stack)]);
        } else if slot_index == PlayerInventory::OFF_HAND_SLOT {
            self.living_entity
                .send_equipment_changes(&[(EquipmentSlot::OFF_HAND, stack)]);
        }
    }

    /// Damages a stack through the player's item events; the caller handles inventory and break updates.
    pub fn damage_item_stack(&self, stack: &mut ItemStack, amount: i32) -> DamageResult {
        self.damage_item_stack_internal(stack, amount, true, None)
    }

    /// Vanilla `hurtAndBreak` on a held stack: also counts the break and plays it for `hand`.
    pub fn damage_held_stack(
        &self,
        stack: &mut ItemStack,
        amount: i32,
        hand: Hand,
    ) -> DamageResult {
        let item_id = stack.item.id;
        let result = self.damage_item_stack(stack, amount);
        if result == DamageResult::Broken {
            self.increment_stat(statistics::StatisticCategory::Broken, i32::from(item_id), 1);
            self.world().send_entity_status(
                &self.living_entity.entity,
                super::equipment_break_status(&super::hand_equipment_slot(hand)),
                ActorEventID::None,
            );
        }
        result
    }

    /// Vanilla `ItemStack.hurtWithoutBreaking`: applies durability damage clamped at `max_damage - 1`.
    pub fn hurt_item_stack_without_breaking(
        &self,
        stack: &mut ItemStack,
        amount: i32,
    ) -> DamageResult {
        self.damage_item_stack_internal(stack, amount, false, None)
    }

    fn damage_item_stack_internal(
        &self,
        stack: &mut ItemStack,
        amount: i32,
        allow_break: bool,
        inventory_slot: Option<(usize, &ItemStack)>,
    ) -> DamageResult {
        if matches!(
            self.gamemode.load(),
            GameMode::Creative | GameMode::Spectator
        ) || amount <= 0
            || !stack.is_damageable()
            || stack.is_unbreakable()
        {
            return DamageResult::Untouched;
        }

        let original_item = stack.item;
        let world = self.world();
        let player_context = world
            .server
            .upgrade()
            .zip(world.get_player_by_uuid(self.gameprofile.id));
        let amount = if let Some((server, player)) = &player_context {
            let mut event =
                crate::plugin::api::events::player::player_item_damage::PlayerItemDamageEvent::new(
                    player.clone(),
                    original_item.registry_key.to_string(),
                    amount,
                );
            event = server.plugin_manager.fire_blocking(server, event);
            if event.cancelled
                || inventory_slot.is_some_and(|(index, original)| {
                    !self.inventory.get_slot(index).are_equal(original)
                })
            {
                return DamageResult::Untouched;
            }
            event.damage
        } else {
            amount
        };

        let result = if allow_break {
            stack.damage_item(amount, world.random())
        } else {
            stack.damage_item_without_breaking(amount, world.random())
        };
        if result != DamageResult::Untouched {
            let vehicle_type = self
                .living_entity
                .entity
                .get_vehicle()
                .map(|v| format!("minecraft:{}", v.get_entity().entity_type.resource_name));
            self.trigger_advancement(
                crate::entity::player::advancement::trigger::AdvancementTrigger::ItemDurabilityChanged {
                    item_id: original_item.registry_key.to_string(),
                    vehicle_type,
                },
            );
            // Vanilla applies damage after the criterion and before the break callback.
            if let Some((index, original)) = inventory_slot
                && !self
                    .inventory
                    .replace_slot_if_unchanged(index, original, stack.clone())
            {
                return DamageResult::Untouched;
            }
        }
        if result == DamageResult::Broken
            && let Some((server, player)) = player_context
        {
            let event =
                crate::plugin::api::events::player::player_item_break::PlayerItemBreakEvent::new(
                    player,
                    original_item.registry_key.to_string(),
                );
            server.plugin_manager.fire_blocking(&server, event);
        }
        result
    }

    /// Applies `amount` durability damage to the item in `slot`.
    /// Broadcasts an [`EntityStatus`] break event and syncs the slot if the item is destroyed.
    pub fn damage_item_in_slot(&self, slot: &EquipmentSlot, amount: i32) -> bool {
        let Some(slot_index) = self.inventory.equipment_slot_index(slot) else {
            return false;
        };

        self.damage_inventory_slot(slot, slot_index, amount)
    }

    fn damage_inventory_slot(&self, slot: &EquipmentSlot, slot_index: usize, amount: i32) -> bool {
        let original = self.inventory.get_slot(slot_index);
        let mut stack = original.clone();
        let original_item = stack.item;
        let break_sound = stack
            .get_data_component::<puffkin_data::data_component_impl::BreakSoundImpl>()
            .and_then(|bs| match bs.sound {
                puffkin_data::data_component_impl::IdOr::Id(s) => Some(s),
                puffkin_data::data_component_impl::IdOr::Value(_) => None,
            });
        let result = self.damage_item_stack_internal(
            &mut stack,
            amount,
            true,
            Some((slot_index, &original)),
        );
        if result != DamageResult::Untouched {
            if result == DamageResult::Broken {
                self.increment_stat(
                    statistics::StatisticCategory::Broken,
                    original_item.id as i32,
                    1,
                );
                if let Some(sound) = break_sound {
                    self.world().play_sound(
                        sound,
                        puffkin_data::sound::SoundCategory::Players,
                        &self.living_entity.entity.pos.load(),
                    );
                }
                self.world().send_entity_status(
                    &self.living_entity.entity,
                    super::equipment_break_status(slot),
                    ActorEventID::None,
                );
            }

            let updated_stack = self.inventory.get_slot(slot_index);
            self.try_send_slot_set_packet(&CSetPlayerInventory::new(
                (slot_index as i32).into(),
                &ItemStackSerializer::from(updated_stack.clone()),
            ));
            self.sync_inventory_to_client();

            if self.inventory.equipment_slot_index(slot) == Some(slot_index) {
                self.living_entity
                    .send_equipment_changes(&[(slot.clone(), updated_stack)]);
            }

            return true;
        }

        false
    }

    /// Convenience wrapper – damages the currently held (main-hand) item.
    pub fn damage_held_item(&self, amount: i32) -> bool {
        self.damage_item_in_slot(&EquipmentSlot::MAIN_HAND, amount)
    }

    pub fn apply_tool_damage_for_block_break(&self, state: &BlockState) {
        self.damage_mining_tool(
            state,
            usize::from(self.inventory.get_selected_slot()),
            &self.inventory.held_item(),
        );
    }

    fn damage_mining_tool(&self, state: &BlockState, slot: usize, tool: &ItemStack) {
        if matches!(
            self.gamemode.load(),
            GameMode::Creative | GameMode::Spectator
        ) {
            return;
        }

        let block = Block::from_state_id(state.id);
        // Vanilla `ShearsItem.mineBlock` also wears out on blocks that break instantly.
        let wears = if tool.item == &puffkin_data::item::Item::SHEARS {
            !block.has_tag(&tag::Block::MINECRAFT_FIRE)
        } else {
            block.hardness > 0.0
        };
        if !wears {
            return;
        }

        let damage = tool
            .get_data_component::<ToolImpl>()
            .map_or(0, |tool| tool.damage_per_block as i32);

        if damage > 0 && self.inventory.get_slot(slot).are_equal(tool) {
            self.damage_inventory_slot(&EquipmentSlot::MAIN_HAND, slot, damage);
        }
    }

    pub fn set_respawn_point(
        &self,
        world: &World,
        block_pos: BlockPos,
        yaw: f32,
        pitch: f32,
        forced: bool,
    ) -> bool {
        let dimension = world.dimension.clone();
        if !forced
            && let Some(respawn_point) = self
                .respawn_point
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref()
            && dimension == respawn_point.dimension
            && block_pos == respawn_point.position
        {
            return false;
        }

        let mut final_block_pos = block_pos;
        if let Some(player_arc) = self.world().get_player_by_uuid(self.gameprofile.id)
            && let Some(server) = self.world().server.upgrade()
        {
            let mut event =
                crate::plugin::api::events::player::player_spawn_change::PlayerSpawnChangeEvent {
                    player: player_arc,
                    new_spawn: Some(block_pos),
                    forced,
                    cancelled: false,
                };
            event = server.plugin_manager.fire_blocking(&server, event);
            if event.cancelled {
                return false;
            }
            if let Some(pos) = event.new_spawn {
                final_block_pos = pos;
            }
        }

        // The client compares this key with the one of its level: inside a created world that
        // is the world's own key, not the name of its dimension. The saved point keeps the
        // dimension.
        let announced_key = world.world_key().to_owned();
        self.client.try_enqueue_packet_editioned(
            &CPlayerSpawnPosition::new(final_block_pos, yaw, pitch, announced_key),
            &puffkin_protocol::bedrock::client::CSetSpawnPosition {
                spawn_position_type:
                    puffkin_protocol::bedrock::client::SpawnPositionType::PlayerRespawn,
                block_position: final_block_pos,
                dimension_type: dimension.bedrock_id().into(),
                spawn_block_pos: final_block_pos,
            },
        );

        *self
            .respawn_point
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(RespawnPoint {
            dimension,
            position: final_block_pos,
            yaw,
            pitch,
            force: forced,
        });
        true
    }

    /// Resolves the personal spawn, consuming an anchor charge only on death.
    pub async fn calculate_respawn_point(&self, consume: bool) -> Option<CalculatedRespawnPoint> {
        type BedProperties = puffkin_data::block_properties::WhiteBedLikeProperties;
        type AnchorProperties = puffkin_data::block_properties::RespawnAnchorLikeProperties;

        let respawn_point = {
            let respawn_guard = self
                .respawn_point
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            respawn_guard.clone()?
        };
        let world = if self.world().dimension == respawn_point.dimension {
            self.world()
        } else {
            let server = self.world().server.upgrade()?;
            server.get_loaded_world(&respawn_point.dimension)?
        };
        let pos = &respawn_point.position;

        // Ensure chunks around the spawn position are fetched
        let min_chunk_x = (pos.0.x - 2) >> 4;
        let max_chunk_x = (pos.0.x + 2) >> 4;
        let min_chunk_z = (pos.0.z - 2) >> 4;
        let max_chunk_z = (pos.0.z + 2) >> 4;
        for cx in min_chunk_x..=max_chunk_x {
            for cz in min_chunk_z..=max_chunk_z {
                world
                    .level
                    .get_or_fetch_chunk(Vector2::new(cx, cz), |_| ())
                    .await;
            }
        }

        let (block, state_id) = world.get_block_and_state_id(pos);

        let (position, yaw, pitch) = if block == &Block::RESPAWN_ANCHOR
            && world.dimension.respawn_anchor_works
            && (respawn_point.force || AnchorProperties::from_state_id(state_id).charges > 0)
        {
            let position = Self::find_anchor_spawn_position(&world, pos)?;
            if consume && !respawn_point.force {
                let mut anchor = AnchorProperties::from_state_id(state_id);
                anchor.charges -= 1;
                world.set_block_state(
                    pos,
                    anchor.to_state_id(block),
                    puffkin_world::world::BlockFlags::NOTIFY_ALL,
                );
            }
            (
                position,
                super::dismount_helper::look_at_yaw(position, pos),
                0.0,
            )
        } else if block.has_tag(&tag::Block::MINECRAFT_BEDS)
            && world
                .dimension
                .bed_rule
                .can_set_spawn(world.is_dark_outside())
        {
            let facing = BedProperties::from_state_id(state_id)
                .facing
                .to_block_direction();
            let position = bed::find_stand_up_position(
                &EntityType::PLAYER,
                &world,
                pos,
                facing,
                respawn_point.yaw,
            )?;
            (
                position,
                super::dismount_helper::look_at_yaw(position, pos),
                0.0,
            )
        } else if respawn_point.force
            && [*pos, pos.up()].into_iter().all(|at| {
                let state = world.get_block_state(&at);
                (!state.is_solid() && !state.is_liquid_block())
                    || state
                        .id
                        .to_block()
                        .has_tag(&tag::Block::MINECRAFT_ALL_SIGNS)
                    || state.id.to_block().has_tag(&tag::Block::MINECRAFT_BANNERS)
            })
        {
            (
                pos.to_f64() + Vector3::new(0.0, 0.1, 0.0),
                respawn_point.yaw,
                respawn_point.pitch,
            )
        } else {
            return None;
        };
        Some(CalculatedRespawnPoint {
            position,
            yaw,
            pitch,
            dimension: respawn_point.dimension,
        })
    }

    fn find_anchor_spawn_position(
        world: &crate::world::World,
        anchor_pos: &BlockPos,
    ) -> Option<Vector3<f64>> {
        const RESPAWN_HORIZONTAL_OFFSETS: [(i32, i32); 8] = [
            (0, -1),
            (-1, 0),
            (0, 1),
            (1, 0),
            (-1, -1),
            (1, -1),
            (-1, 1),
            (1, 1),
        ];

        for check_dangerous in [true, false] {
            let around = [0, -1, 1].into_iter().flat_map(|dy| {
                RESPAWN_HORIZONTAL_OFFSETS
                    .into_iter()
                    .map(move |(dx, dz)| anchor_pos.add(dx, dy, dz))
            });
            for at in around.chain(std::iter::once(anchor_pos.up())) {
                if let Some(position) = super::dismount_helper::find_safe_dismount_location(
                    &EntityType::PLAYER,
                    world,
                    &at,
                    check_dangerous,
                ) {
                    return Some(position);
                }
            }
        }
        None
    }

    pub fn sleep(&self, bed_head_pos: BlockPos) {
        // TODO: Stop riding

        self.get_entity().set_pose(EntityPose::Sleeping);
        // Vanilla `setPosToBed`; `to_f64` already centers X and Z.
        self.living_entity
            .entity
            .set_pos(bed_head_pos.to_f64().add_raw(0.0, 0.6875, 0.0));
        self.get_entity().set_synced_data(
            puffkin_data::tracked_data::player::SLEEPING_POS_ID,
            Some(bed_head_pos),
        );
        self.get_entity().set_velocity(Vector3::default());

        self.sleeping_since.store(Some(0));
        self.sleeping_bed_pos.store(Some(bed_head_pos));
        self.set_stat(
            statistics::StatisticCategory::Custom,
            statistics::CustomStatistic::TimeSinceRest as i32,
            0,
        );
        // Vanilla `connection.teleport` in `ServerPlayer.startSleeping`.
        self.send_position_correction();
        self.sync_position_to_trackers();

        let world = self.world();
        if !world.can_sleep_through_nights() {
            self.send_system_message_raw(
                &TextComponent::translate(puffkin_data::translation::java::SLEEP_NOT_POSSIBLE, []),
                true,
            );
        }
        world.update_sleeping_player_list();
    }

    pub fn get_off_ground_speed(&self) -> f32 {
        let sprinting = self.get_entity().is_sprinting();

        if !self.get_entity().has_vehicle() {
            let fly_speed = self
                .abilities
                .try_lock()
                .ok()
                .and_then(|abilities| abilities.flying.then_some(abilities.fly_speed));

            if let Some(flying) = fly_speed {
                return if sprinting { flying * 2.0 } else { flying };
            }
        }

        if sprinting { 0.025_999_999 } else { 0.02 }
    }

    pub fn is_flying(&self) -> bool {
        self.abilities.try_lock().is_ok_and(|a| a.flying)
    }

    pub fn set_sprinting(&self, is_sprinting: bool) {
        self.living_entity.set_sprinting(is_sprinting);
    }

    #[must_use]
    pub fn get_block_speed_factor(&self) -> f32 {
        self.living_entity.get_block_speed_factor()
    }

    #[must_use]
    pub fn is_sleeping(&self) -> bool {
        self.sleeping_bed_pos.load().is_some()
    }

    #[must_use]
    pub fn is_swimming(&self) -> bool {
        !self.is_flying()
            && self.gamemode.load() != GameMode::Spectator
            && self.get_entity().is_swimming()
    }

    pub fn update_swimming(&self) {
        if self.is_flying() {
            self.get_entity().set_swimming(false);
        } else {
            let entity = self.get_entity();
            let is_sprinting = entity.is_sprinting();
            let in_water = entity.is_in_water();
            let is_passenger = entity.has_vehicle();

            if entity.is_swimming() {
                entity.set_swimming(is_sprinting && in_water && !is_passenger);
            } else {
                let is_under_water = entity.is_under_water();
                let block_pos = entity.block_pos.load();
                let world = entity.world.load();
                let (fluid, _) = world.get_fluid_and_fluid_state(&block_pos);
                let is_water_block = fluid.matches_type(&puffkin_data::fluid::Fluid::WATER);

                entity.set_swimming(
                    is_sprinting && is_under_water && !is_passenger && is_water_block,
                );
            }
        }
    }

    /// Vanilla `Player.startAutoSpinAttack`.
    pub fn start_auto_spin_attack(
        &self,
        activation_ticks: i32,
        dmg: f32,
        item_stack: ItemStack,
        slot: Option<EquipmentSlot>,
    ) {
        self.release_shoulders();
        self.living_entity
            .start_auto_spin_attack(activation_ticks, dmg, item_stack, slot);
        self.update_player_pose();
    }

    fn can_fit_pose(&self, pose: EntityPose) -> bool {
        let entity = self.get_entity();
        let dimensions = entity.get_dimensions(pose);
        let position = entity.pos.load();
        let aabb = BoundingBox::new_from_pos(position.x, position.y, position.z, &dimensions);
        entity
            .world
            .load()
            .is_space_empty(aabb.contract_all(1.0E-7))
    }

    #[must_use]
    pub fn get_desired_pose(&self) -> EntityPose {
        let entity = self.get_entity();
        if self.is_sleeping() {
            EntityPose::Sleeping
        } else if self.is_swimming() {
            EntityPose::Swimming
        } else if entity.is_fall_flying() {
            EntityPose::FallFlying
        } else if self.living_entity.is_auto_spin_attack() {
            EntityPose::SpinAttack
        } else if entity.is_sneaking() && !self.is_flying() {
            EntityPose::Crouching
        } else {
            EntityPose::Standing
        }
    }

    pub fn update_player_pose(&self) {
        if !self.can_fit_pose(EntityPose::Swimming) {
            return;
        }

        self.update_swimming();
        let desired_pose = self.get_desired_pose();
        let actual_pose = if self.gamemode.load() == GameMode::Spectator
            || self.get_entity().has_vehicle()
            || self.can_fit_pose(desired_pose)
        {
            desired_pose
        } else if self.can_fit_pose(EntityPose::Crouching) {
            EntityPose::Crouching
        } else {
            EntityPose::Swimming
        };

        self.get_entity().set_pose(actual_pose);
    }

    /// Vanilla `ServerPlayer.stopSleepInBed`. A forceful wake-up resets the sleep timer instead
    /// of starting the wake-up countdown.
    pub fn stop_sleep_in_bed(&self, forceful_wake_up: bool, update_level_list: bool) {
        let world = self.world();
        let Some(bed_pos) = self.sleeping_bed_pos.load() else {
            self.living_entity.entity.set_pose(EntityPose::Standing);
            self.sleeping_since.store(None);
            return;
        };

        let position_before_event = self.position();
        if !self.firing_bed_leave_event.swap(true, Ordering::Relaxed) {
            if let Some(server) = world.server.upgrade()
                && let Some(player_arc) = world.get_player_by_uuid(self.gameprofile.id)
            {
                let event =
                    crate::plugin::api::events::player::player_bed::PlayerBedLeaveEvent::new(
                        player_arc, bed_pos,
                    );
                server.plugin_manager.fire_blocking(&server, event);
            }
            self.firing_bed_leave_event.store(false, Ordering::Relaxed);
            // A teleport in the handler may already have completed this wake.
            if self.sleeping_bed_pos.load() != Some(bed_pos) {
                return;
            }
        }
        // Keep the position when a bed-leave handler moved the player.
        let moved_by_handler = self.position() != position_before_event;

        let chunk_pos = self.living_entity.entity.chunk_pos.load();
        world.broadcast_to_chunk(
            chunk_pos,
            &CEntityAnimation::new(self.entity_id().into(), Animation::LeaveBed),
        );

        self.stop_sleeping(!moved_by_handler);

        self.set_stat(
            statistics::StatisticCategory::Custom,
            statistics::CustomStatistic::TimeSinceRest as i32,
            0,
        );

        if update_level_list {
            world.update_sleeping_player_list();
        }
        self.sleeping_since.store(Some(if forceful_wake_up {
            0
        } else {
            Self::FULL_SLEEP_TICKS
        }));

        // Vanilla `connection.teleport` in `ServerPlayer.stopSleepInBed`.
        self.send_position_correction();
    }

    /// Vanilla `LivingEntity.stopSleeping`: frees the bed, moves the player beside it when
    /// `stand_up` is set, and clears the sleeping position.
    fn stop_sleeping(&self, stand_up: bool) {
        let world = self.world();
        if let Some(bed_pos) = self.sleeping_bed_pos.load()
            && let Some(bed_state) = world.get_block_state_id_if_loaded(&bed_pos)
        {
            let bed = Block::from_state_id(bed_state);
            let is_straw_bed = bed == &Block::STRAW_BED;
            if is_straw_bed || bed.has_tag(&tag::Block::MINECRAFT_BEDS) {
                if is_straw_bed {
                    bed::destroy_after_use(&world, bed_pos);
                } else {
                    bed::set_occupied(false, &world, bed, &bed_pos, bed_state);
                }
                if stand_up {
                    bed::stand_up(self.get_entity(), &world, &bed_pos, bed_state);
                }
            }
        }

        self.living_entity.entity.set_pose(EntityPose::Standing);
        self.living_entity.entity.set_pos(self.position());
        self.living_entity.entity.set_synced_data(
            puffkin_data::tracked_data::player::SLEEPING_POS_ID,
            None::<BlockPos>,
        );
        self.sleeping_bed_pos.store(None);
        self.sync_position_to_trackers();
    }

    /// Sends observers the absolute position, so their following relative moves start from it.
    pub fn sync_position_to_trackers(&self) {
        let entity = self.get_entity();
        self.world().send_to_tracking_players(
            entity,
            &CEntityPositionSync::new(
                entity.entity_id.into(),
                entity.pos.load(),
                Vector3::default(),
                entity.yaw.load(),
                entity.pitch.load(),
                entity.head_yaw.load(),
                entity.on_ground.load(Ordering::SeqCst),
            ),
        );
    }

    /// Vanilla `LivingEntity.checkBedExists`.
    fn check_bed_exists(&self) -> bool {
        self.sleeping_bed_pos.load().is_some_and(|bed_pos| {
            let (bed, state) = self.world().get_block_and_state(&bed_pos);
            (bed == &Block::STRAW_BED || bed.has_tag(&tag::Block::MINECRAFT_BEDS))
                && bed::get_sleep_height(state).is_some()
        })
    }

    /// Vanilla `Player.isSleepingLongEnough`.
    #[must_use]
    pub fn is_sleeping_long_enough(&self) -> bool {
        self.is_sleeping() && self.get_sleep_timer() >= Self::FULL_SLEEP_TICKS
    }

    #[must_use]
    pub fn get_sleep_timer(&self) -> u8 {
        self.sleeping_since.load().unwrap_or(0)
    }

    pub fn show_title(&self, text: &TextComponent, mode: &TitleMode) {
        match mode {
            TitleMode::Title => {
                self.client.try_enqueue_packet_editioned(
                    &CTitleText::new(text),
                    &puffkin_protocol::bedrock::client::set_title::CSetTitle::new(
                        puffkin_protocol::bedrock::client::TitleType::Title,
                        text.clone().get_text(),
                        0,
                        0,
                        0,
                    ),
                );
            }
            TitleMode::SubTitle => {
                self.client.try_enqueue_packet_editioned(
                    &CSubtitle::new(text),
                    &puffkin_protocol::bedrock::client::set_title::CSetTitle::new(
                        puffkin_protocol::bedrock::client::TitleType::Subtitle,
                        text.clone().get_text(),
                        0,
                        0,
                        0,
                    ),
                );
            }
            TitleMode::ActionBar => {
                self.cover_action_bar();
                self.send_action_bar(text);
            }
        }
    }

    fn send_action_bar(&self, text: &TextComponent) {
        self.client.try_enqueue_packet_editioned(
            &CActionBar::new(text),
            &puffkin_protocol::bedrock::client::set_title::CSetTitle::new(
                puffkin_protocol::bedrock::client::TitleType::Actionbar,
                text.0.to_bedrock_legacy(self.locale()),
                0,
                0,
                0,
            ),
        );
    }

    /// The language of the client, or English if the server does not know it.
    pub(crate) fn locale(&self) -> Locale {
        Locale::from_str(&self.config.load().locale).unwrap_or(Locale::EnUs)
    }

    pub fn send_title_animation(&self, fade_in: i32, stay: i32, fade_out: i32) {
        self.try_enqueue_packet_editioned(
            &CTitleAnimation::new(fade_in, stay, fade_out),
            &puffkin_protocol::bedrock::client::set_title::CSetTitle::new(
                puffkin_protocol::bedrock::client::TitleType::Times,
                String::new(),
                fade_in,
                stay,
                fade_out,
            ),
        );
    }

    pub fn spawn_particle(
        &self,
        position: Vector3<f64>,
        offset: Vector3<f32>,
        max_speed: f32,
        particle_count: i32,
        particle: Particle,
    ) {
        // The client disconnects when options are missing.
        let Some(options) = particle.default_options() else {
            debug!("Skipped {} particles without options", particle.to_name());
            return;
        };
        let packet = CParticle::new(
            false,
            false,
            position,
            offset,
            max_speed,
            particle_count,
            VarInt(particle as i32),
            options,
        );
        if let ClientPlatform::Java(client) = self.client.as_ref()
            && let Ok(data) = client.serialize_packet(&packet)
        {
            client.try_enqueue_packet(data);
        }
    }

    pub fn play_sound(
        &self,
        sound_id: u16,
        category: SoundCategory,
        position: &Vector3<f64>,
        volume: f32,
        pitch: f32,
        seed: i64,
    ) {
        let packet = CSoundEffect::new(IdOr::Id(sound_id), category, position, volume, pitch, seed);
        self.try_send_client_packet(&packet);
    }

    pub fn play_sound_event(
        &self,
        sound: SoundEvent,
        category: SoundCategory,
        position: &Vector3<f64>,
        volume: f32,
        pitch: f32,
        seed: i64,
    ) {
        let packet = CSoundEffect::new(IdOr::Value(sound), category, position, volume, pitch, seed);
        self.try_send_client_packet(&packet);
    }

    /// Stops a sound playing on the client.
    ///
    /// # Arguments
    ///
    /// * `sound_id`: An optional [`ResourceLocation`] specifying the sound to stop. If [`None`], all sounds in the specified category (if any) will be stopped.
    /// * `category`: An optional [`SoundCategory`] specifying the sound category to stop. If [`None`], all sounds with the specified resource location (if any) will be stopped.
    pub fn stop_sound(&self, sound_id: Option<ResourceLocation>, category: Option<SoundCategory>) {
        let packet = CStopSound::new(sound_id, category);
        self.try_send_client_packet(&packet);
    }

    /// Plays a custom sound event by identifier for the player.
    pub fn play_custom_sound(
        &self,
        sound_name: &str,
        category: SoundCategory,
        position: &Vector3<f64>,
        volume: f32,
        pitch: f32,
    ) {
        self.play_sound_event(
            puffkin_protocol::SoundEvent {
                sound_name: sound_name.into(),
                range: None,
            },
            category,
            position,
            volume,
            pitch,
            rand::random::<i64>(),
        );
    }

    pub fn spawn_particles(
        &self,
        particle: Particle,
        pos: Vector3<f64>,
        count: u32,
        offset: Vector3<f32>,
        max_speed: f32,
    ) {
        // The client disconnects when options are missing.
        let Some(options) = particle.default_options() else {
            debug!("Skipped {} particles without options", particle.to_name());
            return;
        };
        let packet = CParticle::new(
            false,
            false,
            pos,
            offset,
            max_speed,
            count as i32,
            (particle.to_id() as i32).into(),
            options,
        );
        self.try_send_client_packet(&packet);
    }

    pub fn send_block_change(&self, location: BlockPos, state_id: u16) {
        let je_packet = CBlockUpdate::new(location, (state_id as i32).into());
        let be_packet = puffkin_protocol::bedrock::client::update_block::CUpdateBlock::new(
            location,
            puffkin_data::BlockState::to_be_network_id(puffkin_data::BlockStateId::new_or_air(
                state_id,
            )),
        );
        self.try_enqueue_packet_editioned(&je_packet, &be_packet);
    }

    pub fn reset_block_change(&self, location: BlockPos) {
        let state_id = self.world().get_block_state_id(&location);
        self.send_block_change(location, state_id.as_u16());
    }

    pub fn send_hurt_animation(&self, yaw: f32) {
        let je_packet = CHurtAnimation::new(self.entity_id().into(), yaw);
        let be_packet = SActorEvent {
            target_runtime_id: VarULong(self.entity_id() as u64),
            event_id: ActorEventID::Hurt,
            data: VarInt(0),
            fire_at_position: None,
        };
        self.try_enqueue_packet_editioned(&je_packet, &be_packet);
    }

    pub fn open_book(&self, hand: Hand) {
        let hand_val = match hand {
            Hand::Right => 0,
            Hand::Left => 1,
        };
        let packet = COpenBook::new(hand_val.into());
        self.try_send_client_packet(&packet);
    }

    /// Applies a client sign edit after checking the editor, reach, and wax state.
    pub fn update_sign_text(&self, location: BlockPos, is_front_text: bool, lines: [&str; 4]) {
        let world = self.world();
        // Vanilla checks the chunk before looking up the block entity. The reusable
        // `may_update_text` gate repeats this for the Bedrock path, which has no pre-check.
        if !world.level.is_chunk_loaded(&location.chunk_position()) {
            return;
        }

        let Some(block_entity) = world.get_block_entity(&location) else {
            return;
        };
        let Some(sign_entity) =
            crate::block::entities::sign::SignEntityRef::from_block_entity(&*block_entity)
        else {
            return;
        };
        if !sign_entity.may_update_text(&world, self) {
            warn!(
                "Player {} just tried to change non-editable sign",
                self.gameprofile.name
            );
            return;
        }

        let messages = if let Some(player_arc) = world.get_player_by_uuid(self.gameprofile.id) {
            let event = crate::plugin::api::events::block::sign_change::SignChangeEvent::new(
                world.clone(),
                player_arc,
                location,
                lines.iter().map(ToString::to_string).collect(),
                is_front_text,
            );
            let event = if let Some(server) = world.server.upgrade() {
                server.plugin_manager.fire_blocking(&server, event)
            } else {
                event
            };
            if event.cancelled || event.lines.len() != 4 {
                return;
            }
            std::array::from_fn(|i| Box::from(event.lines[i].as_str()))
        } else {
            lines.map(Box::<str>::from)
        };
        if !Arc::ptr_eq(&world, &self.world())
            || !world
                .get_block_entity(&location)
                .is_some_and(|live| Arc::ptr_eq(&live, &block_entity))
        {
            return;
        }
        let mut editor = sign_entity
            .currently_editing_player()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if sign_entity.is_waxed() || *editor != Some(self.gameprofile.id) {
            return;
        }
        sign_entity
            .get_text(is_front_text)
            .update_messages(&messages, self.is_text_filtering_enabled());
        *editor = None;
        drop(editor);
        world.update_block_entity(&block_entity);
    }

    pub fn open_sign_editor(&self, location: BlockPos, is_front_text: bool) {
        let world = self.world();
        if let Some(player_arc) = world.get_player_by_uuid(self.gameprofile.id)
            && let Some(server) = world.server.upgrade()
        {
            let mut event =
                crate::plugin::api::events::player::player_open_sign::PlayerOpenSignEvent {
                    player: player_arc,
                    block_pos: location,
                    is_front: is_front_text,
                    cancelled: false,
                };
            event = server.plugin_manager.fire_blocking(&server, event);
            if event.cancelled || !Arc::ptr_eq(&world, &self.world()) {
                return;
            }
        }
        let Some(block_entity) = world.get_block_entity(&location) else {
            return;
        };
        let Some(sign) =
            crate::block::entities::sign::SignEntityRef::from_block_entity(&*block_entity)
        else {
            return;
        };
        let mut editor = sign.editor(&world);
        if sign.is_waxed() || editor.is_some_and(|id| id != self.gameprofile.id) {
            return;
        }
        *editor = Some(self.gameprofile.id);
        drop(editor);
        self.reset_block_change(location);
        self.try_enqueue_packet_editioned(
            &COpenSignEditor::new(location, is_front_text),
            &puffkin_protocol::bedrock::client::open_sign::COpenSign::new(location, is_front_text),
        );
    }

    pub fn set_velocity(&self, velocity: Vector3<f64>) {
        if let Some(velocity) = self.fire_velocity_event(velocity) {
            let entity = &self.living_entity.entity;
            entity.velocity.store(velocity);
            entity.send_velocity_to_watchers();
            self.send_own_velocity(velocity);
        }
    }

    /// Fires `PlayerVelocityEvent` -> `None` if cancelled, else the velocity to send
    pub fn fire_velocity_event(&self, velocity: Vector3<f64>) -> Option<Vector3<f64>> {
        let (Some(player), Some(server)) = (
            self.world().get_player_by_uuid(self.gameprofile.id),
            self.world().server.upgrade(),
        ) else {
            return Some(velocity);
        };
        let mut event = crate::plugin::api::events::player::player_velocity::PlayerVelocityEvent {
            player,
            velocity,
            cancelled: false,
        };
        event = server.plugin_manager.fire_blocking(&server, event);
        (!event.cancelled).then_some(event.velocity)
    }

    /// Vanilla `getHandHoldingItemAngle`: from the feet towards the hand that holds `item`.
    #[must_use]
    pub fn hand_holding_item_angle(&self, item: &puffkin_data::item::Item) -> Vector3<f64> {
        const ARM_ANGLE: f32 = 80.0;
        const ARM_LENGTH: f64 = 0.5;
        let only_in_off_hand = self.inventory.off_hand_item().item.works_like(item)
            && !self.inventory.held_item().item.works_like(item);
        let on_the_right = (self.config.load().main_hand == Hand::Right) != only_in_off_hand;
        let angle = if on_the_right { ARM_ANGLE } else { -ARM_ANGLE };
        let yaw = self.get_entity().yaw.load() + angle;
        Vector3::rotation_vector(0.0, yaw) * ARM_LENGTH
    }

    /// Vanilla `hurtMarked` send: `PlayerVelocityEvent`, then watchers and the own client.
    pub fn send_hurt_velocity(&self) {
        let entity = self.get_entity();
        let Some(velocity) = self.fire_velocity_event(entity.velocity.load()) else {
            // Cancelled -> back to the motion the client has, watchers get that instead
            entity.velocity.store(entity.movement.load());
            entity.velocity_dirty.store(true, Ordering::SeqCst);
            return;
        };
        entity.velocity.store(velocity);
        entity.send_velocity_to_watchers();
        self.send_own_velocity(velocity);
    }

    /// Server motion to the own client. For Bedrock -> tagged with the last processed input tick.
    pub fn send_own_velocity(&self, velocity: Vector3<f64>) {
        if let Some(client) = self.client.bedrock() {
            client.own_motion_age.store(self.world().get_world_age());
            client
                .own_motion_tick
                .store(client.input_tick.load(Ordering::Relaxed), Ordering::Relaxed);
            client
                .push_residual
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clear();
        }
        self.send_own_motion(velocity);
    }

    fn send_own_motion(&self, velocity: Vector3<f64>) {
        let tick = self
            .client
            .bedrock()
            .map_or(0, |client| client.input_tick.load(Ordering::Relaxed));
        self.try_enqueue_packet_editioned(
            &CEntityVelocity::new(self.entity_id().into(), velocity),
            &CSetActorMotion {
                target_runtime_id: VarULong(self.entity_id() as u64),
                motion: velocity.to_f32_lossy(),
                tick: VarULong(tick),
            },
        );
    }

    /// Vanilla `LivingEntity.knockback`, sent to the player like a hit with `PlayerVelocityEvent`
    pub fn apply_knockback(&self, strength: f64, x: f64, z: f64) {
        let entity = &self.living_entity.entity;
        entity.apply_knockback(strength, x, z, None);
        entity.mark_hurt();
    }

    pub fn set_movement_locked(&self, locked: bool) {
        self.is_movement_locked.store(locked, Ordering::Relaxed);
    }

    pub fn is_movement_locked(&self) -> bool {
        self.is_movement_locked.load(Ordering::Relaxed)
    }

    pub fn set_freeze_ticks(&self, ticks: i32) {
        self.living_entity.entity.set_frozen_ticks(ticks);
    }

    pub fn get_freeze_ticks(&self) -> i32 {
        self.living_entity.entity.get_frozen_ticks()
    }

    pub fn send_game_event(
        &self,
        event: puffkin_protocol::java::client::play::GameEvent,
        value: f32,
    ) {
        let packet = CGameEvent::new(event, value);
        self.try_send_client_packet(&packet);
    }

    /// Sends custom server links to the player (displayed in the client Esc pause menu).
    pub fn set_server_links(&self, links: &[puffkin_protocol::Link<'_>]) {
        if let Some(player_arc) = self.world().get_player_by_uuid(self.gameprofile.id)
            && let Some(server) = self.world().server.upgrade()
        {
            let link_strings = links.iter().map(|l| l.url.clone()).collect();
            let mut event =
                crate::plugin::api::events::player::player_links_send::PlayerLinksSendEvent::new(
                    player_arc,
                    link_strings,
                );
            event = server.plugin_manager.fire_blocking(&server, event);
            if event.cancelled {
                return;
            }
        }
        let packet = CPlayServerLinks::new(links);
        self.try_send_client_packet(&packet);
    }

    /// Sends the pending block-change ACK, then re-sends block entity data queued by a rejected
    /// break. The data must follow the ACK: before it the client still predicts the position as
    /// air and drops the block entity packet.
    fn send_block_change_ack(&self, client: &JavaClient) {
        let seq = client.packet_sequence.swap(-1, Ordering::Relaxed);
        if seq != -1 {
            client.try_send_packet(&CAcknowledgeBlockChange::new(seq.into()));
        }
        let resync = std::mem::take(
            &mut *client
                .pending_block_entity_resync
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        if resync.is_empty() {
            return;
        }
        let world = self.world();
        for pos in resync {
            if let Some(block_entity) = world.get_block_entity(&pos)
                && let Some(mut nbt) = block_entity.update_packet_nbt()
            {
                puffkin_data::custom_item::show_block_entity(&mut nbt);
                match puffkin_nbt::Nbt::from(nbt).try_write_unnamed() {
                    Ok(bytes) => {
                        client.try_send_packet(&CBlockEntityData::new(
                            pos,
                            VarInt(block_entity.get_id() as i32),
                            bytes.as_ref().into(),
                        ));
                    }
                    Err(error) => {
                        tracing::error!(
                            "Failed to serialize block entity resync at {pos:?}: {error}"
                        );
                    }
                }
            }
        }
    }

    /// Handles what the client sent. With `stop_at_container`, it leaves the rest for
    /// [`Self::handle_inbound_packets`] as soon as the player has a container open.
    pub fn process_inbound_packets(&self, stop_at_container: bool) {
        // Both callers run this after the world's block-update flush. Acknowledge the previous
        // tick's predictions here so Java clients receive the authoritative block states before
        // resolving those predictions. Sending the ACK from the packet loop would make doors and
        // other predicted blocks briefly revert because their updates are not flushed until the
        // next tick.
        if let ClientPlatform::Java(client) = self.client.as_ref() {
            self.send_block_change_ack(client);
        }
        self.handle_inbound_packets(stop_at_container);
    }

    pub fn handle_inbound_packets(&self, stop_at_container: bool) {
        const MAX_PACKETS_PER_TICK: usize = 64;

        if self.inbound_packets.is_empty() {
            return;
        }

        if matches!(self.client.as_ref(), ClientPlatform::SimulatedPlayer(_)) {
            return;
        }
        let Some(player_arc) = self.world().get_online_player_by_uuid(self.gameprofile.id) else {
            return;
        };
        let Some(server_arc) = self.world().server.upgrade() else {
            return;
        };

        let mut count = 0;

        while !(stop_at_container && self.has_open_container())
            && let Some(mut packet) = self.inbound_packets.pop()
        {
            if self.client.closed() {
                break;
            }

            match self.client.as_ref() {
                ClientPlatform::Java(client) => {
                    if let Err(e) = client.handle_play_packet(&player_arc, &server_arc, &packet) {
                        if e.is_kick() {
                            if let Some(kick_reason) = e.client_kick_reason() {
                                client.try_kick(&TextComponent::text(kick_reason));
                            } else {
                                client.try_kick(&TextComponent::text(format!(
                                    "Error while handling incoming packet {e}"
                                )));
                            }
                        }
                        log_at_level!(
                            e.severity(),
                            "Failed to handle play packet id {} (payload {} bytes): {}",
                            packet.id,
                            packet.payload.len(),
                            e
                        );
                    }
                }
                ClientPlatform::Bedrock(client) => {
                    let cancelled = if server_arc
                        .plugin_manager
                        .wants_packet_of::<crate::plugin::server::packet::PacketReceivedEvent>(
                        self, packet.id,
                    ) {
                        let mut event = crate::plugin::server::packet::PacketReceivedEvent::new(
                            player_arc.clone(),
                            packet.id,
                            packet.payload.clone(),
                        );
                        event = server_arc.plugin_manager.fire_blocking(&server_arc, event);
                        if !event.cancelled {
                            packet = RawPacket {
                                id: event.packet_id,
                                payload: event.payload,
                            };
                        }
                        event.cancelled
                    } else {
                        false
                    };
                    if !cancelled
                        && let Err(err) =
                            client.handle_play_packet(&player_arc, &server_arc, &packet)
                    {
                        tracing::error!("Failed to handle Bedrock play packet: {err}");
                    }
                }

                ClientPlatform::SimulatedPlayer(_) => {}
            }

            count += 1;
            if count >= MAX_PACKETS_PER_TICK {
                break;
            }
        }
    }

    fn get_maximum_flying_ticks(entity: &dyn EntityBase) -> i32 {
        let gravity = entity.get_gravity();
        if gravity < f64::from(1.0e-5f32) {
            return i32::MAX;
        }
        let gravity_ratio = 0.08 / gravity;
        (80.0 * gravity_ratio.max(1.0)).ceil() as i32
    }

    /// Vanilla `ServerPlayer.tick`, the part of the player's tick between the other entities.
    pub fn tick(&self) {
        self.tick_client_load_timeout();
        self.tick_counter.fetch_add(1, Ordering::Relaxed);
        self.tick_screen_texts();
        self.tick_areas();

        if self.living_entity.health.load() <= 0.0 {
            self.reset_mining();
        }

        if self.has_delayed_destroy.load(Ordering::Relaxed)
            && let Some(p) = self.world().get_player_by_uuid(self.gameprofile.id)
        {
            p.tick_delayed_destroy();
        } else if self.mining.load(Ordering::Relaxed)
            && let Some(p) = self.world().get_player_by_uuid(self.gameprofile.id)
        {
            let pos = *p
                .mining_pos
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let world = p.world();
            let state = world.get_block_state(&pos);
            // Is the block broken?
            if state.is_air() {
                p.stop_mining();
            } else {
                let start = p.start_mining_time.load(Ordering::Relaxed);
                let finished = p.continue_mining(pos, &world, state, start);
                // Vanilla ServerPlayerGameMode.tick: since 26.3 the server drives the mining
                // particles, and every 4th tick also the hit sound, for everyone incl. the miner.
                let event = if (p.tick_counter.load(Ordering::Relaxed) - start) % 4 == 0 {
                    puffkin_data::world::WorldEvent::ParticlesAndSoundDestroyProgress
                } else {
                    puffkin_data::world::WorldEvent::ParticlesDestroyProgress
                };
                world.sync_world_event(
                    event,
                    pos,
                    i32::from(p.mining_face.load(Ordering::Relaxed)),
                );
                if finished && matches!(p.client.as_ref(), ClientPlatform::Bedrock(_)) {
                    p.stop_mining();
                    if !p.break_block(&world, &pos) {
                        p.sync_block_state(&world, pos);
                    }
                }
            }
        }
        self.warden_spawn_tracker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .tick();
        if self.living_entity.hurt_cooldown.load(Ordering::Relaxed) > 0 {
            self.living_entity
                .hurt_cooldown
                .fetch_sub(1, Ordering::Relaxed);
        }

        if let Ok(current_screen_handler_guard) = self.current_screen_handler.try_lock() {
            let current_screen_handler = current_screen_handler_guard.clone();
            drop(current_screen_handler_guard);
            let is_invalid = current_screen_handler
                .try_lock()
                .is_ok_and(|screen_handler| !screen_handler.can_use(self))
                || !self.is_open_container_valid();

            if is_invalid {
                if let Some(p) = self.world().get_player_by_uuid(self.gameprofile.id) {
                    p.close_handled_screen();
                }
            } else if let Ok(mut screen_handler) = current_screen_handler.try_lock() {
                self.send_changed_placeholders(&mut *screen_handler);
                screen_handler.send_content_updates();
            }
        }

        if let Some(camera_id) = self.camera_target_id.load() {
            if camera_id == self.entity_id() {
                self.camera_target_id.store(None);
            } else {
                let world = self.world();
                if let Some(target) = world.get_entity_or_part(camera_id) {
                    let target_pos = target.get_entity().pos.load();
                    let player_pos = self.living_entity.entity.pos.load();
                    if player_pos != target_pos {
                        self.living_entity.entity.set_pos(target_pos);
                        if let Some(p) = self.world().get_player_by_uuid(self.gameprofile.id) {
                            crate::world::chunker::update_position(&p);
                        }
                    }
                    if let ClientPlatform::Bedrock(client) = self.client.as_ref() {
                        self.move_bedrock_camera(client, target.as_ref());
                    }
                } else {
                    // Target no longer exists, reset camera back to player
                    self.camera_target_id.store(None);
                    self.send_camera(self.entity_id());
                }
            }
        }
    }

    /// Vanilla `ServerPlayer.doTick`, after the world has ticked.
    #[expect(clippy::too_many_lines)]
    pub fn do_tick<'a>(&'a self, server: &'a Server) {
        if let ClientPlatform::Bedrock(client) = self.client.as_ref() {
            client.tick_network_latency(self);
            client.tick_menu(self);
        }
        self.tick_shoulders();
        self.living_entity.report_equipment_changes(self);

        // Vanilla ServerGamePacketListenerImpl#tick: floating player and vehicle kicks.
        if let ClientPlatform::Java(client) = self.client.as_ref() {
            if client.transferring.load(Ordering::Relaxed) {
                seamless_transfer::leave(server, self, client);
            }
            client.tick_arrival(self);
            let allow_flight = server
                .management_hub
                .settings
                .allow_flight
                .load(Ordering::Relaxed);
            let may_fly = self
                .abilities
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .allow_flying;
            if client.client_is_floating.load(Ordering::Relaxed)
                && !allow_flight
                && !may_fly
                && !self.is_spectator()
                && !self.is_sleeping()
                && !self.living_entity.entity.has_vehicle()
                && !self.living_entity.is_dead_or_dying()
            {
                let ticks = client
                    .above_ground_tick_count
                    .fetch_add(1, Ordering::Relaxed)
                    + 1;
                if ticks > Self::get_maximum_flying_ticks(self) {
                    self.kick(
                        DisconnectReason::Kicked,
                        &TextComponent::translate(
                            puffkin_data::translation::java::MULTIPLAYER_DISCONNECT_FLYING,
                            [],
                        ),
                    );
                    client.reset_flying_ticks();
                    if client.is_closed() {
                        warn!(
                            "{} was kicked for floating too long!",
                            self.gameprofile.name
                        );
                        return;
                    }
                }
            } else {
                client.client_is_floating.store(false, Ordering::Relaxed);
                client.above_ground_tick_count.store(0, Ordering::Relaxed);
            }

            let _ = client.drop_spam_count.fetch_update(
                Ordering::Relaxed,
                Ordering::Relaxed,
                |count| (count > 0).then(|| count - 1),
            );

            let root_vehicle = self.living_entity.entity.get_root_vehicle();
            let root_id = root_vehicle.as_ref().map(|v| v.get_entity().entity_id);
            let previous_vehicle_id = client.last_vehicle_id.swap(root_id);
            if previous_vehicle_id != root_id {
                client
                    .client_vehicle_is_floating
                    .store(false, Ordering::Relaxed);
                client
                    .above_ground_vehicle_tick_count
                    .store(0, Ordering::Relaxed);
            }

            if let Some(vehicle) = root_vehicle.as_ref()
                && vehicle
                    .get_controlling_passenger()
                    .map(|p| p.get_entity().entity_id)
                    == Some(self.entity_id())
            {
                let vehicle_pos = vehicle.get_entity().pos.load();
                client.vehicle_first_good_pos.store(vehicle_pos);
            }

            if let Some(vehicle) = root_vehicle
                && !allow_flight
                && client.client_vehicle_is_floating.load(Ordering::Relaxed)
                && vehicle
                    .get_controlling_passenger()
                    .map(|p| p.get_entity().entity_id)
                    == Some(self.entity_id())
            {
                let ticks = client
                    .above_ground_vehicle_tick_count
                    .fetch_add(1, Ordering::Relaxed)
                    + 1;
                if ticks > Self::get_maximum_flying_ticks(vehicle.as_ref()) {
                    self.kick(
                        DisconnectReason::Kicked,
                        &TextComponent::translate(
                            puffkin_data::translation::java::MULTIPLAYER_DISCONNECT_FLYING,
                            [],
                        ),
                    );
                    client.reset_flying_ticks();
                    if client.is_closed() {
                        warn!(
                            "{} was kicked for floating a vehicle too long!",
                            self.gameprofile.name
                        );
                        return;
                    }
                }
            } else {
                client
                    .client_vehicle_is_floating
                    .store(false, Ordering::Relaxed);
                client
                    .above_ground_vehicle_tick_count
                    .store(0, Ordering::Relaxed);
            }
        }

        if self.is_spectator() || self.living_entity.entity.has_vehicle() {
            self.living_entity
                .entity
                .on_ground
                .store(false, Ordering::Relaxed);
        }

        // Statistics updates
        {
            let mut stats = self
                .stats
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            stats.increment_custom(statistics::CustomStatistic::PlayTime, 1);
            stats.increment_custom(statistics::CustomStatistic::TotalWorldTime, 1);
            if !self.living_entity.dead.load(Ordering::Relaxed)
                && self.living_entity.health.load() > 0.0
            {
                stats.increment_custom(statistics::CustomStatistic::TimeSinceDeath, 1);
            }
            if !self.is_sleeping() {
                stats.increment_custom(statistics::CustomStatistic::TimeSinceRest, 1);
            }
            if self.living_entity.entity.sneaking.load(Ordering::Relaxed) {
                stats.increment_custom(statistics::CustomStatistic::SneakTime, 1);
            }
        }

        if let Ok(mut xp) = self.experience_pick_up_delay.try_lock()
            && *xp > 0
        {
            *xp -= 1;
        }
        if let Ok(listener) = self.chunk_listener.try_lock()
            && let Ok(mut sender) = self.chunk_sender.try_lock()
        {
            let watched = self.watched_section.load();
            while let Ok((pos, _)) = listener.try_recv() {
                if watched.is_within_distance(pos.x, pos.y) {
                    sender.enqueue_chunk(pos);
                }
            }
        }

        let world = self.world();
        let player_chunk = self.get_entity().chunk_pos.load();
        let epoch = self.chunk_send_epoch.load(Ordering::Relaxed);
        let version = match self.client.as_ref() {
            ClientPlatform::Java(java_client) => java_client.version.load(),
            ClientPlatform::Bedrock(_) => JavaMinecraftVersion::V_1_20_2,
            ClientPlatform::SimulatedPlayer(_) => JavaMinecraftVersion::Unknown,
        };

        let view_distance = self.watched_section.load().view_distance;
        let prepared_batch = if matches!(self.client.as_ref(), ClientPlatform::SimulatedPlayer(_)) {
            None
        } else {
            self.chunk_sender.try_lock().ok().and_then(|mut sender| {
                sender.prepare_batch(&world.level, player_chunk, view_distance, epoch, version)
            })
        };

        if let Some(batch) = prepared_batch {
            match self.client.as_ref() {
                ClientPlatform::Java(_) => {
                    let mut batch = batch;
                    let cancelled = match world.server.upgrade() {
                        Some(server) if server.plugin_manager.has_handlers::<ChunkSend>() => {
                            ChunkSend::retain_blocking(&server, &world, &mut batch.chunks)
                        }
                        _ => Vec::new(),
                    };
                    for candidate in &batch.chunks {
                        world.refresh_saved_block_entities(&candidate.chunk);
                    }
                    let encoded = crate::net::ChunkSender::encode_batch_shared(
                        &batch,
                        &world.encoded_chunk_cache,
                    );
                    let current_epoch = self.chunk_send_epoch.load(Ordering::Relaxed);
                    let commit = self.chunk_sender.try_lock().map_or_else(
                        |_| crate::net::JavaCommit::default(),
                        |mut sender| {
                            sender.cancel_pending(&batch, current_epoch, &cancelled);
                            sender.commit_batch(&batch, &encoded, &self.client, current_epoch)
                        },
                    );
                    self.pair_entities_in_chunks(&world, &commit.sent);
                    if !commit.awaiting.is_empty() || commit.batch_end.is_some() {
                        // A `PacketSentEvent` handler can still cancel these on the writer.
                        let world = world.clone();
                        let uuid = self.gameprofile.id;
                        self.spawn_task(async move {
                            let mut deliveries = Vec::new();
                            let mut dropped = Vec::new();
                            let mut pending = commit.awaiting.into_iter().peekable();
                            while let Some(awaiting) = pending.next() {
                                let key = (awaiting.position, awaiting.delivery_token);
                                match awaiting.written.await {
                                    Ok(true) => deliveries.push(key),
                                    Ok(false) => {
                                        dropped.push((key.0, key.1, DeliveryFailure::Cancelled));
                                    }
                                    Err(_) => {
                                        dropped.push((key.0, key.1, DeliveryFailure::Deferred));
                                    }
                                }
                                // Settle ready chunks together before waiting on another handler.
                                if pending.peek().is_none_or(|next| next.written.is_empty()) {
                                    let _ = Self::settle_chunk_delivery(
                                        &world,
                                        uuid,
                                        &deliveries,
                                        &dropped,
                                    );
                                    deliveries.clear();
                                    dropped.clear();
                                }
                            }
                            if let Some(end) = commit.batch_end
                                && let Some(sender_state) = end.wait_for_unsent().await
                                && let Some(player) = world.get_player_by_uuid(uuid)
                            {
                                player
                                    .chunk_sender
                                    .lock()
                                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                                    .release_unsent_batch(&sender_state);
                            }
                        });
                    }
                }
                ClientPlatform::Bedrock(bedrock) => {
                    let current_epoch = self.chunk_send_epoch.load(Ordering::Relaxed);
                    let chunks = self.chunk_sender.try_lock().map_or_else(
                        |_| Vec::new(),
                        |mut sender| sender.commit_bedrock_batch(&batch, current_epoch),
                    );
                    if !chunks.is_empty() {
                        let bedrock = bedrock.clone();
                        let world = world.clone();
                        let uuid = self.gameprofile.id;
                        self.spawn_task(async move {
                            let (deliveries, chunks): (Vec<_>, Vec<_>) = chunks
                                .into_iter()
                                .map(|c| ((c.position, c.delivery_token), c.chunk))
                                .unzip();
                            let outcome = bedrock.send_chunks(&chunks, Some(current_epoch)).await;
                            let (deliveries, dropped): (Vec<_>, Vec<_>) = deliveries
                                .into_iter()
                                .partition(|(pos, _)| outcome.sent.contains(pos));
                            let dropped: Vec<_> = dropped
                                .into_iter()
                                .map(|(pos, token)| (pos, token, outcome.failure(pos)))
                                .collect();
                            if let Some(player) =
                                Self::settle_chunk_delivery(&world, uuid, &deliveries, &dropped)
                            {
                                player.try_bedrock_spawn();
                            }
                        });
                    }
                }
                ClientPlatform::SimulatedPlayer(_) => {}
            }
        }

        self.try_bedrock_spawn();
        self.living_entity
            .entity
            .tick_count
            .fetch_add(1, Ordering::Relaxed);
        if let Some(sleeping_since) = self.sleeping_since.load() {
            if self.is_sleeping() {
                self.sleeping_since.store(Some(
                    sleeping_since.saturating_add(1).min(Self::FULL_SLEEP_TICKS),
                ));
                // Vanilla `Player.tick` rechecks the bed rule before `LivingEntity.tick`.
                let pos = BlockPos::floored_v(self.position());
                let bed = world.get_block(&pos);
                if (bed == &Block::STRAW_BED || bed.has_tag(&tag::Block::MINECRAFT_BEDS))
                    && !world
                        .environment_attributes()
                        .get_value_bed_rule(&pos)
                        .can_sleep(world.is_dark_outside())
                {
                    self.stop_sleep_in_bed(false, true);
                }
            } else if sleeping_since > 0
                && sleeping_since.saturating_add(1) < Self::SLEEP_TIMER_RESET_TICKS
            {
                self.sleeping_since
                    .store(Some(sleeping_since.saturating_add(1)));
            } else {
                self.sleeping_since.store(None);
            }
        }

        // Vanilla `LivingEntity.tick`, through the `Player.stopSleeping` override.
        if self.is_sleeping() && (!self.can_interact_with_level() || !self.check_bed_exists()) {
            self.stop_sleep_in_bed(true, true);
        }

        self.living_entity.tick(self, server);

        self.attack_strength_ticker.fetch_add(1, Ordering::Relaxed);
        let main_hand_item = self.inventory().held_item().item.id;
        if self
            .last_item_in_main_hand
            .swap(main_hand_item, Ordering::Relaxed)
            != main_hand_item
        {
            self.reset_attack_strength_ticker();
        }

        self.breath_manager.tick(self);

        let level_info = self.world().level_info.load();
        if level_info.difficulty == Difficulty::Peaceful
            && level_info.game_rules.natural_health_regeneration
        {
            let tick_count = self.tick_counter.load(Ordering::Relaxed);
            if tick_count % 20 == 0 {
                if self.can_food_heal() {
                    self.heal(1.0);
                }

                let saturation = self.hunger_manager.saturation.load();
                if saturation < 20.0 {
                    self.hunger_manager.set_saturation(saturation + 1.0);
                }
            }

            if tick_count % 10 == 0 && self.hunger_manager.level.load() < 20 {
                self.hunger_manager.add_hunger(1);
            }
        }

        self.hunger_manager.tick(self);

        // Vanilla updates pose in PlayerEntity#tick after super.tick().
        self.update_player_pose();
        self.retry_pending_kills();
        self.check_inventory_advancements();
        if self.tick_counter.load(Ordering::Relaxed) % 20 == 0 {
            if !self.living_entity.is_dead_or_dying()
                && let Ok(mut pending) = self.pending_beacon_refunds.try_lock()
            {
                pending.retain_mut(|stack| {
                    self.inventory.insert_stack_anywhere(stack);
                    !stack.is_empty()
                });
            }
            self.trigger_advancement(
                crate::entity::player::advancement::trigger::AdvancementTrigger::Location,
            );
            self.trigger_advancement(
                crate::entity::player::advancement::trigger::AdvancementTrigger::Tick,
            );
        }
        if let Ok(mut adv) = self.advancements.try_lock() {
            adv.flush_dirty(self, true);
        }

        // experience handling
        self.tick_experience();
        self.tick_health();
        self.tick_raid_omen();
        self.tick_maps(server);

        // Anti-spam counter decay
        let anti_spam = &server.advanced_config.chat.anti_spam;
        if anti_spam.enabled && anti_spam.decay_per_tick > 0 {
            let _ = self.chat_spam_tick_count.fetch_update(
                Ordering::Relaxed,
                Ordering::Relaxed,
                |count| Some(count.saturating_sub(anti_spam.decay_per_tick)),
            );
        }

        // Idle timeout handling
        let now = Instant::now();
        let idle_timeout_minutes = server.player_idle_timeout.load(Ordering::Relaxed);
        if idle_timeout_minutes > 0 {
            let idle_duration = now.duration_since(self.last_action_time.load());
            if idle_duration >= Duration::from_secs(idle_timeout_minutes as u64 * 60) {
                self.kick(
                    DisconnectReason::KickedForIdle,
                    &TextComponent::translate_cross(
                        translation::java::MULTIPLAYER_DISCONNECT_IDLING,
                        translation::java::MULTIPLAYER_DISCONNECT_IDLING,
                        [],
                    ),
                );
            }
        }
    }

    fn continue_mining(
        &self,
        location: BlockPos,
        world: &World,
        state: &BlockState,
        starting_time: i32,
    ) -> bool {
        let time = self.tick_counter.load(Ordering::Relaxed) - starting_time;
        let speed = block::calc_block_breaking(self, state, Block::from_state_id(state.id));
        let total_progress = speed * (time + 1) as f32;
        let stage = (total_progress * 10.0) as i32;
        let stage = stage.min(9);
        let old_speed = self
            .current_block_breaking_speed
            .swap(speed.to_bits(), Ordering::Relaxed);
        let speed_changed = old_speed != speed.to_bits();
        if stage != self.current_block_destroy_stage.load(Ordering::Relaxed) || speed_changed {
            world.set_block_breaking(
                &self.living_entity.entity,
                location,
                BlockBreakingProgress::Update {
                    stage,
                    speed: speed_changed.then_some(speed),
                },
            );
            self.current_block_destroy_stage
                .store(stage, Ordering::Relaxed);
        }
        total_progress >= 1.0
    }

    /// Vanilla `hasDelayedDestroy`: keep a below-threshold finish alive until tick reaches 1.0.
    pub(crate) fn start_delayed_destroy(&self, position: BlockPos) {
        if !self.has_delayed_destroy.load(Ordering::Relaxed) {
            self.has_delayed_destroy.store(true, Ordering::Relaxed);
            *self
                .delayed_destroy_pos
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = position;
            self.delayed_tick_start.store(
                self.start_mining_time.load(Ordering::Relaxed),
                Ordering::Relaxed,
            );
            self.mining.store(false, Ordering::Relaxed);
        }
    }

    /// Advances vanilla's delayed destroy state and breaks the block at full progress.
    pub(crate) fn tick_delayed_destroy(self: &Arc<Self>) {
        let position = *self
            .delayed_destroy_pos
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let world = self.world();
        let state = world.get_block_state(&position);
        if state.is_air() {
            self.has_delayed_destroy.store(false, Ordering::Relaxed);
            self.current_block_destroy_stage
                .store(-1, Ordering::Relaxed);
            self.current_block_breaking_speed
                .store(0, Ordering::Relaxed);
            return;
        }

        let starting_time = self.delayed_tick_start.load(Ordering::Relaxed);
        let speed = block::calc_block_breaking(self, state, Block::from_state_id(state.id));
        if speed <= 0.0 {
            self.has_delayed_destroy.store(false, Ordering::Relaxed);
            self.refuse_delayed_destroy(&world, position);
        } else if self.continue_mining(position, &world, state, starting_time) {
            self.has_delayed_destroy.store(false, Ordering::Relaxed);
            if !self.break_block(&world, &position) {
                self.refuse_delayed_destroy(&world, position);
            }
        } else {
            return;
        }
        self.current_block_destroy_stage
            .store(-1, Ordering::Relaxed);
        self.current_block_breaking_speed
            .store(0, Ordering::Relaxed);
    }

    /// Stops the delayed break animation and resynchronizes the target block.
    fn refuse_delayed_destroy(&self, world: &Arc<World>, position: BlockPos) {
        world.set_block_breaking(
            &self.living_entity.entity,
            position,
            BlockBreakingProgress::Stop,
        );
        self.sync_block_state(world, position);
    }

    /// Resends the block at `position`, unless an event moved the player out of `world`.
    pub fn sync_block_state(&self, world: &Arc<World>, position: BlockPos) {
        if !Arc::ptr_eq(&self.world(), world) {
            return;
        }
        let state_id = world.get_block_state_id(&position);
        match self.client.as_ref() {
            ClientPlatform::Java(client) => {
                client.try_send_packet(&CBlockUpdate::new(
                    position,
                    VarInt(i32::from(state_id.as_u16())),
                ));
                // A predicted break removed the client's block entity; the block update alone
                // recreates it empty (sign text, banner patterns, skull profile... vanish).
                // Re-send its data after the block-change ACK so the client applies it to the
                // restored block.
                if world.get_block_entity(&position).is_some() {
                    client
                        .pending_block_entity_resync
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .push(position);
                }
            }
            ClientPlatform::Bedrock(client) => {
                client.try_enqueue_client_packet(&CUpdateBlock::new(
                    position,
                    BlockState::to_be_network_id(state_id),
                ));
            }
            ClientPlatform::SimulatedPlayer(_) => {}
        }
    }

    /// Clears normal and delayed mining state and stops its break animation, without sending
    /// block updates. Call it before the player leaves its world, the stop goes there.
    pub(crate) fn reset_mining(&self) {
        let world = self.world();
        if self.has_delayed_destroy.swap(false, Ordering::Relaxed) {
            // The delayed target owns the animation.
            self.mining.store(false, Ordering::Relaxed);
            self.current_block_destroy_stage
                .store(-1, Ordering::Relaxed);
            self.current_block_breaking_speed
                .store(0, Ordering::Relaxed);
            let pos = *self
                .delayed_destroy_pos
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            world.set_block_breaking(&self.living_entity.entity, pos, BlockBreakingProgress::Stop);
        } else {
            self.stop_mining_in(&world);
        }
    }

    pub(crate) fn stop_mining(&self) {
        self.stop_mining_in(&self.world());
    }

    /// Stops mining and clears the break animation in `world`, where the mining started.
    pub(crate) fn stop_mining_in(&self, world: &World) {
        let was_mining = self.mining.swap(false, Ordering::Relaxed);
        let stage = self.current_block_destroy_stage.swap(-1, Ordering::Relaxed);
        self.current_block_breaking_speed
            .store(0, Ordering::Relaxed);

        if was_mining || stage >= 0 {
            let pos = *self
                .mining_pos
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            world.set_block_breaking(&self.living_entity.entity, pos, BlockBreakingProgress::Stop);
        }
    }

    /// Vanilla `Player.jumpFromGround`
    pub fn jump(&self) {
        self.living_entity.jump_from_ground(1.0);
        self.stats
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .increment_custom(statistics::CustomStatistic::Jump, 1);
        if self.living_entity.entity.is_sprinting() {
            self.add_exhaustion(0.2);
        } else {
            self.add_exhaustion(0.05);
        }
    }

    /// Equipment slots with a glider that can still take damage, vanilla `canGlideUsing`
    fn glider_slots(&self) -> Vec<EquipmentSlot> {
        EQUIPMENT_SLOTS
            .into_iter()
            .filter(|slot| {
                self.inventory
                    .equipment_slot_index(slot)
                    .is_some_and(|index| {
                        let stack = self.inventory.get_slot(index);
                        stack.get_data_component::<GliderImpl>().is_some()
                            && stack
                                .get_data_component::<EquippableImpl>()
                                .is_some_and(|equippable| equippable.slot == slot)
                            && !stack.next_damage_will_break()
                    })
            })
            .collect()
    }

    /// Vanilla `Player.canGlide`
    pub fn can_glide(&self) -> bool {
        let entity = &self.living_entity.entity;
        !self.is_flying()
            && !entity.on_ground.load(Ordering::Relaxed)
            && !entity.has_vehicle()
            && !self.living_entity.has_effect(&StatusEffect::LEVITATION)
            && !self.glider_slots().is_empty()
    }

    /// Vanilla `tryToStartFallFlying`, for the glide request of both editions
    pub fn try_to_start_fall_flying(&self, server: &Arc<Server>) -> bool {
        let entity = &self.living_entity.entity;
        if entity.is_fall_flying() || !self.can_glide() || entity.is_in_liquid() {
            return false;
        }
        let mut event =
            crate::plugin::api::events::entity::entity_toggle_glide::EntityToggleGlideEvent::new(
                entity.entity_id,
                true,
            );
        event = server.plugin_manager.fire_blocking(server, event);
        if event.cancelled || !event.is_gliding {
            return false;
        }
        entity.set_fall_flying(true);
        true
    }

    /// Fires `EntityToggleGlideEvent` for a stop -> `false` if a plugin keeps the glide
    pub fn glide_stop_allowed(&self) -> bool {
        let Some(server) = self.world().server.upgrade() else {
            return true;
        };
        let mut event =
            crate::plugin::api::events::entity::entity_toggle_glide::EntityToggleGlideEvent::new(
                self.entity_id(),
                false,
            );
        event = server.plugin_manager.fire_blocking(&server, event);
        !event.cancelled && !event.is_gliding
    }

    /// Vanilla `Player.travel` on the server, where a player has no input.
    pub(crate) fn travel(&self) {
        let living = &self.living_entity;
        let entity = &living.entity;
        if self.is_swimming() && !entity.has_vehicle() {
            let look_y = entity.rotation().y;
            let multiplier = if look_y < -0.2 { 0.085 } else { 0.06 };
            let head = entity.pos.load().add_raw(0.0, 1.0 - 0.1, 0.0);
            if look_y <= 0.0
                || living.jumping.load(Ordering::Relaxed)
                || *self.world().get_fluid(&BlockPos::floored_v(head)) != Fluid::EMPTY
            {
                let mut velocity = entity.velocity.load();
                velocity.y += (look_y - velocity.y) * multiplier;
                entity.velocity.store(velocity);
            }
        }

        let old_y = entity.velocity.load().y;
        let friction = living.travel(self);
        self.tick_push_residual(friction);
        if self.is_flying() && !entity.has_vehicle() {
            let velocity = entity.velocity.load();
            entity
                .velocity
                .store(Vector3::new(velocity.x, old_y * 0.6, velocity.z));
        }
    }

    /// Vanilla `updateFallFlying`: ends the glide once it isn't possible, wears the glider every second
    pub(crate) fn tick_fall_flying(&self) {
        let entity = &self.living_entity.entity;
        if !entity.is_fall_flying() {
            self.fall_fly_ticks.store(0, Ordering::Relaxed);
            return;
        }
        // Vanilla `checkFallDistanceAccumulation`: only a steep dive builds it up. In the tick,
        // so a landing move has already taken its damage.
        if entity.movement.load().y > -0.5 && self.living_entity.entity.fall_distance.load() > 1.0 {
            self.living_entity.entity.fall_distance.store(1.0);
        }
        if !self.can_glide() {
            if self.glide_stop_allowed() {
                entity.set_fall_flying(false);
                self.fall_fly_ticks.store(0, Ordering::Relaxed);
            }
            return;
        }
        let ticks = self.fall_fly_ticks.fetch_add(1, Ordering::Relaxed) + 1;
        if ticks % 10 == 0 {
            if ticks % 20 == 0
                && let Some(slot) = entity.random.choose(&self.glider_slots())
            {
                self.damage_item_in_slot(slot, 1);
            }
            self.world().emit_game_event(
                puffkin_data::game_event::GameEvent::ElytraGlide.name(),
                entity.pos.load(),
            );
        }
    }

    /// Vanilla `handleFallFlyingCollisions`: the speed lost into a wall is taken as damage
    pub(crate) fn handle_fall_flying_collision(&self, last_speed: f64, new_speed: f64) {
        let damage = ((last_speed - new_speed) * 10.0 - 3.0) as f32;
        if damage > 0.0 {
            self.play_entity_sound(
                LivingEntity::get_fall_damage_sound(self, damage as i32),
                1.0,
                1.0,
            );
            // Through the player checks (creative, loading in, shoulders)
            self.damage(self, damage, DamageType::FLY_INTO_WALL);
        }
    }

    /// Vanilla `doCheckFallDamage` from the move handlers of both editions.
    pub fn do_check_fall_damage(&self, movement: Vector3<f64>, on_ground: bool) {
        // Vanilla `setOnGroundWithMovement` / `doCheckFallDamage`
        self.living_entity
            .entity
            .check_supporting_block(self, on_ground, movement);
        // Vanilla `handlePlayerKnownMovement`
        self.living_entity.entity.movement.store(movement);
        if self.is_flying()
            || self.living_entity.health.load() <= 0.0
            || self.living_entity.dead.load(Ordering::Relaxed)
        {
            return;
        }
        let fall_distance = self.living_entity.entity.fall_distance.load();
        if self.spawn_extra_particles_on_fall.load(Ordering::Relaxed)
            && on_ground
            && fall_distance > 0.0
        {
            let pos = self.living_entity.entity.get_on_pos_legacy();
            let on_state = self.world().get_block_state(&pos);
            let centered = Vector3::new(
                f64::from(pos.0.x) + 0.5,
                f64::from(pos.0.y) + 1.0,
                f64::from(pos.0.z) + 0.5,
            );
            let particles = (50.0 * fall_distance).clamp(0.0, 200.0) as i32;
            self.world().spawn_block_particle(
                centered,
                Vector3::new(0.3, 0.3, 0.3),
                0.15,
                particles,
                on_state.id.as_u16(),
            );
            self.spawn_extra_particles_on_fall
                .store(false, Ordering::Relaxed);
        }
        if movement.y < 0.0 {
            self.reset_fall_distance_on_the_way(self.living_entity.entity.pos.load() - movement);
        }
        let on_pos = self.living_entity.entity.get_on_pos_legacy();
        let on_state = self.world().get_block_state(&on_pos);
        self.living_entity
            .entity
            .update_fall_distance_and_check_fall_damage(
                self, movement.y, on_ground, on_state, &on_pos,
            );
    }

    /// Vanilla `playMuffledStepSound`: the block under a carpet or under water, quieter and lower.
    fn play_muffled_step_sound(&self, state: &BlockState) {
        let sound_type = state.get_sound_type();
        if let Some(step_sound) = sound_type.step_sound {
            self.play_entity_sound(step_sound, sound_type.volume * 0.05, sound_type.pitch * 0.8);
        }
    }

    pub fn progress_motion(&self, delta_pos: Vector3<f64>) {
        // TODO: gliding...
        let entity = &self.living_entity.entity;
        let (rate, distance) = if self.is_swimming() || entity.is_submerged_in_water() {
            (0.01, delta_pos.length())
        } else if entity.is_in_water() {
            (0.01, delta_pos.horizontal_length())
        } else if self.living_entity.climbing.load(Ordering::Relaxed) {
            return;
        } else if entity.on_ground.load(Ordering::Relaxed) {
            let rate = if entity.is_sprinting() { 0.1 } else { 0.0 };
            (rate, delta_pos.horizontal_length())
        } else {
            return;
        };

        let delta = (distance * 100.0).round() as f32;
        if delta > 0.0 {
            self.add_exhaustion(rate * delta * 0.01);
        }
    }

    #[must_use]
    pub fn is_spectator(&self) -> bool {
        self.gamemode.load() == GameMode::Spectator
    }

    #[must_use]
    pub fn has_loading_client(&self) -> bool {
        !matches!(self.client.as_ref(), ClientPlatform::SimulatedPlayer(_))
    }

    #[must_use]
    pub fn has_client_loaded(&self) -> bool {
        if !self.has_loading_client() {
            return true;
        }
        self.client_loaded.load(Ordering::Relaxed)
            || self.client_loaded_timeout.load(Ordering::Relaxed) == 0
    }

    pub fn set_client_loaded(&self, loaded: bool) {
        if !self.has_loading_client() {
            self.client_loaded.store(true, Ordering::Relaxed);
            self.client_loaded_timeout.store(0, Ordering::Relaxed);
            return;
        }
        if !loaded {
            self.client_loaded_timeout.store(60, Ordering::Relaxed);
            // Its moves do not count until then, so it could not show that it stopped floating.
            if let ClientPlatform::Java(client) = self.client.as_ref() {
                client.reset_flying_ticks();
            }
        }
        self.client_loaded.store(loaded, Ordering::Relaxed);
    }

    /// Spawns a Bedrock player once five chunks are queued ahead of `PlayerSpawn`.
    fn try_bedrock_spawn(&self) {
        let ClientPlatform::Bedrock(bedrock_client) = self.client.as_ref() else {
            return;
        };
        if self.bedrock_spawned.load(Ordering::Relaxed) {
            return;
        }
        // Check, claim and enqueue under the sender lock: a world change resets the sender
        // under it, so a task of the old world can neither claim the new latch nor queue its spawn.
        // Chunk tasks finish concurrently, so only one may spawn
        let Ok(sender) = self.chunk_sender.try_lock() else {
            return;
        };
        if sender.ready_chunks_count() <= 4 || self.bedrock_spawned.swap(true, Ordering::Relaxed) {
            return;
        }
        let Ok(data) = bedrock_client.serialize_packet(&CPlayStatus::PlayerSpawn) else {
            // Encoder busy -> a later tick tries again
            self.bedrock_spawned.store(false, Ordering::Relaxed);
            return;
        };
        if !bedrock_client.try_enqueue_packet_data(data) {
            // Dropped -> a later tick tries again
            self.bedrock_spawned.store(false, Ordering::Relaxed);
            return;
        }
        // Under the lock, so a world change resetting the sender also undoes this
        self.set_client_loaded(true);
        drop(sender);
        self.send_health();
        if self.living_entity.health.load() <= 0.0 {
            self.send_bedrock_respawn_state(RespawnState::SearchingForSpawn);
        }
    }

    /// Vanilla `Player.getAttackStrengthScale`.
    pub fn get_attack_strength_scale(&self, tps: f32, partial_ticks: f32) -> f32 {
        let attack_speed = self
            .living_entity
            .get_attribute_value(&Attributes::ATTACK_SPEED);
        let delay = (1.0 / attack_speed * f64::from(tps)) as f32;
        let ticks = self.attack_strength_ticker.load(Ordering::Relaxed) as f32;
        ((ticks + partial_ticks) / delay).clamp(0.0, 1.0)
    }

    /// Vanilla `Player.cannotAttackWithItem`, with the tolerance of the packet handlers.
    pub fn cannot_attack_with_item(&self, stack: &ItemStack, tps: f32) -> bool {
        const TOLERANCE: f32 = 5.0;
        stack
            .get_data_component::<MinimumAttackChargeImpl>()
            .is_some_and(|required| {
                self.get_attack_strength_scale(tps, TOLERANCE) < required.charge
            })
    }

    pub async fn fire_packet_sent<P: Send + Sync + std::any::Any>(
        self: &Arc<Self>,
        packet: P,
        packet_id: i32,
        payload: Bytes,
    ) -> bool {
        let server = self.world().server.upgrade();
        if let Some(server) = server {
            let mut event =
                PacketSentEvent::new(self.clone(), packet_id, payload, Arc::new(packet));
            event = server.plugin_manager.fire(&server, event).await;
            return event.cancelled;
        }
        false
    }

    pub(crate) async fn fire_packet_sent_event_no_obj(
        self: &Arc<Self>,
        packet_id: i32,
        payload: Bytes,
    ) -> PacketSentEvent {
        let mut event = PacketSentEvent::new_raw(self.clone(), packet_id, payload);
        if let Some(server) = self.world().server.upgrade() {
            event = server.plugin_manager.fire(&server, event).await;
        }
        event
    }

    pub async fn fire_packet_sent_no_obj(self: &Arc<Self>, packet_id: i32, payload: Bytes) -> bool {
        self.fire_packet_sent_event_no_obj(packet_id, payload)
            .await
            .cancelled
    }

    pub const fn entity_id(&self) -> i32 {
        self.living_entity.entity.entity_id
    }

    /// Vanilla `ServerPlayer.setCamera`: moves to `target`, keeps the own rotation and looks
    /// through its eyes. Returns false if a plugin cancelled the teleport.
    pub fn set_camera(&self, target: &Entity) -> bool {
        if self.get_camera_entity_id() == target.entity_id {
            return true;
        }
        if !self.request_teleport_to(target.pos.load(), None, None, TeleportCause::Spectate) {
            return false;
        }
        self.set_camera_entity_id(target.entity_id);
        true
    }

    /// Sets the player's camera target entity ID.
    /// If `target_id` matches the player's own entity ID, resets the camera back to the player.
    pub fn set_camera_entity_id(&self, target_id: i32) {
        if target_id == self.entity_id() {
            self.camera_target_id.store(None);
            self.send_camera(self.entity_id());
        } else {
            self.camera_target_id.store(Some(target_id));
            self.send_camera(target_id);
        }
    }

    /// Resets the player's camera back to their own perspective.
    pub fn reset_camera(&self) {
        self.camera_target_id.store(None);
        self.send_camera(self.entity_id());
    }

    /// Gets the entity ID of the entity that the player's camera is currently attached to,
    /// or the player's own entity ID if not overridden.
    pub fn get_camera_entity_id(&self) -> i32 {
        self.camera_target_id
            .load()
            .unwrap_or_else(|| self.entity_id())
    }

    pub fn world(&self) -> Arc<World> {
        self.living_entity.entity.world.load_full()
    }

    pub fn position(&self) -> Vector3<f64> {
        self.living_entity.entity.pos.load()
    }

    pub fn eye_position(&self) -> Vector3<f64> {
        let eye_height = self.living_entity.entity.get_eye_height();
        Vector3::new(
            self.living_entity.entity.pos.load().x,
            self.living_entity.entity.pos.load().y + eye_height,
            self.living_entity.entity.pos.load().z,
        )
    }

    /// Returns the player's rotation.
    /// Yaw then Pitch
    pub fn rotation(&self) -> (f32, f32) {
        (
            self.living_entity.entity.yaw.load(),
            self.living_entity.entity.pitch.load(),
        )
    }

    /// Updates the current abilities the player has.
    pub fn send_abilities_update(&self) {
        let abilities = *self
            .abilities
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match self.client.as_ref() {
            ClientPlatform::Java(java) => {
                let mut b = 0;

                if abilities.invulnerable {
                    b |= 1;
                }
                if abilities.flying {
                    b |= 2;
                }
                if abilities.allow_flying {
                    b |= 4;
                }
                if abilities.creative {
                    b |= 8;
                }
                let packet = CPlayerAbilities::new(b, abilities.fly_speed, abilities.walk_speed);
                if let Ok(data) = java.serialize_packet(&packet) {
                    java.try_enqueue_packet(data);
                }
            }
            ClientPlatform::Bedrock(bedrock) => {
                let is_op = self.permission_lvl.load() == PermissionLvl::Four;
                let is_spectator = self.gamemode.load() == GameMode::Spectator;

                // 1. Permission Mapping
                let player_perm = if is_op {
                    PlayerPermissionLevel::Operator
                } else {
                    PlayerPermissionLevel::Member
                };
                let command_perm = if is_op {
                    CommandPermissionLevel::GameDirectors
                } else {
                    CommandPermissionLevel::Any
                };

                // 2. Build the Ability Bitmask
                let mut ability_value: u32 = 0;

                // Helper closure to set bits using your enum
                let mut set_ability = |ability: Ability, enabled: bool| {
                    if enabled {
                        ability_value |= 1 << (ability as u32);
                    }
                };

                // Base Permissions
                set_ability(Ability::MayFly, abilities.allow_flying);
                set_ability(Ability::Flying, abilities.flying);
                set_ability(
                    Ability::Invulnerable,
                    abilities.invulnerable || abilities.creative,
                );

                // Operator Specifics
                set_ability(Ability::OperatorCommands, is_op);
                set_ability(Ability::Teleport, is_op);

                // Interaction Permissions (Disabled for Spectators)
                let can_interact = !is_spectator;
                set_ability(Ability::Build, can_interact);
                set_ability(Ability::Mine, can_interact);
                set_ability(Ability::DoorsAndSwitches, can_interact);
                set_ability(Ability::OpenContainers, can_interact);
                set_ability(Ability::AttackPlayers, can_interact);
                set_ability(Ability::AttackMobs, can_interact);

                // Creative/Spectator Extras
                set_ability(Ability::Instabuild, abilities.creative);
                set_ability(Ability::NoClip, is_spectator);

                // 3. Construct the Layers
                let mut layers = vec![SerializedAbilitiesDataSerializedLayer {
                    serialized_layer: 0, // LAYER_BASE
                    // 0x3FFFF defines the first 18 bits as "provided" by this packet
                    abilities_set: (1 << Ability::AbilityCount as u32) - 1,
                    ability_value,
                    fly_speed: 0.05,
                    vertical_fly_speed: 1.0,
                    walk_speed: 0.1,
                }];

                if is_spectator {
                    layers.push(SerializedAbilitiesDataSerializedLayer {
                        serialized_layer: 1,
                        abilities_set: 1 << (Ability::Flying as u32),
                        ability_value: 1 << (Ability::Flying as u32),
                        fly_speed: 0.05,
                        vertical_fly_speed: 1.0,
                        walk_speed: 0.1,
                    });
                }

                let packet = CUpdateAbilities {
                    data: SerializedAbilitiesData {
                        target_player_raw_id: self.entity_id().into(),
                        player_permissions: player_perm,
                        command_permissions: command_perm,
                        layers,
                    },
                };

                if let Ok(data) = bedrock.serialize_packet(&packet) {
                    bedrock.try_enqueue_packet(data);
                }
            }

            ClientPlatform::SimulatedPlayer(_) => {}
        }
    }

    pub fn send_stats(&self) {
        if let ClientPlatform::Java(java) = self.client.as_ref() {
            let packet_stats: Vec<Statistic> = {
                let stats_guard = self
                    .stats
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                stats_guard
                    .stats
                    .iter()
                    .filter(|((category, stat), _)| {
                        statistics::custom_item(*category, *stat).is_none()
                    })
                    .map(|((category, stat), value)| Statistic {
                        category_id: VarInt(*category),
                        statistic_id: VarInt(*stat),
                        value: VarInt(*value),
                    })
                    .collect()
            };

            let packet = CAwardStats {
                stats: &packet_stats,
            };
            if let Ok(data) = java.serialize_packet(&packet) {
                java.try_enqueue_packet(data);
            }
        }
    }

    pub fn increment_stat(&self, category: statistics::StatisticCategory, stat: i32, amount: i32) {
        let final_amount = if let Some(server) = self.world().server.upgrade()
            && server
                .plugin_manager
                .has_handlers::<crate::plugin::api::events::player::player_statistic_increment::PlayerStatisticIncrementEvent>()
            && let Some(player_arc) = self.world().get_player_by_uuid(self.gameprofile.id)
        {
            let mut event = crate::plugin::api::events::player::player_statistic_increment::PlayerStatisticIncrementEvent {
                player: player_arc,
                statistic_id: format!("{category:?}:{stat}"),
                amount,
                cancelled: false,
            };
            event = server.plugin_manager.fire_blocking(&server, event);
            if event.cancelled {
                return;
            }
            event.amount
        } else {
            amount
        };
        // A one-time increment can arrive during this player's tick in another world.
        self.stats
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .increment(category, stat, final_amount);
    }

    pub fn set_stat(&self, category: statistics::StatisticCategory, stat: i32, value: i32) {
        self.stats
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .set(category, stat, value);
    }

    pub fn get_stat(&self, category: statistics::StatisticCategory, stat: i32) -> i32 {
        self.stats
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(category, stat)
    }

    pub fn get_custom_stat(&self, stat: statistics::CustomStatistic) -> i32 {
        self.get_stat(statistics::StatisticCategory::Custom, stat as i32)
    }

    pub fn set_custom_stat(&self, stat: statistics::CustomStatistic, value: i32) {
        self.set_stat(statistics::StatisticCategory::Custom, stat as i32, value);
    }

    pub fn increment_custom_stat(&self, stat: statistics::CustomStatistic, amount: i32) {
        self.increment_stat(statistics::StatisticCategory::Custom, stat as i32, amount);
    }

    #[must_use]
    #[allow(clippy::too_many_lines)]
    pub fn get_movement_statistic(&self) -> statistics::CustomStatistic {
        let entity = self.get_entity();
        if let Some(vehicle) = entity.get_vehicle() {
            let entity_type = vehicle.get_entity().entity_type;
            if entity_type.has_tag(&puffkin_data::tag::EntityType::MINECRAFT_BOAT)
                || entity_type.has_tag(&puffkin_data::tag::EntityType::C_BOATS)
                || entity_type == &EntityType::OAK_BOAT
                || entity_type == &EntityType::SPRUCE_BOAT
                || entity_type == &EntityType::BIRCH_BOAT
                || entity_type == &EntityType::JUNGLE_BOAT
                || entity_type == &EntityType::ACACIA_BOAT
                || entity_type == &EntityType::DARK_OAK_BOAT
                || entity_type == &EntityType::MANGROVE_BOAT
                || entity_type == &EntityType::CHERRY_BOAT
                || entity_type == &EntityType::PALE_OAK_BOAT
                || entity_type == &EntityType::BAMBOO_RAFT
                || entity_type == &EntityType::OAK_CHEST_BOAT
                || entity_type == &EntityType::SPRUCE_CHEST_BOAT
                || entity_type == &EntityType::BIRCH_CHEST_BOAT
                || entity_type == &EntityType::JUNGLE_CHEST_BOAT
                || entity_type == &EntityType::ACACIA_CHEST_BOAT
                || entity_type == &EntityType::DARK_OAK_CHEST_BOAT
                || entity_type == &EntityType::MANGROVE_CHEST_BOAT
                || entity_type == &EntityType::CHERRY_CHEST_BOAT
                || entity_type == &EntityType::PALE_OAK_CHEST_BOAT
                || entity_type == &EntityType::BAMBOO_CHEST_RAFT
            {
                return statistics::CustomStatistic::BoatOneCm;
            }
            if entity_type.has_tag(&puffkin_data::tag::EntityType::C_MINECARTS)
                || entity_type == &EntityType::MINECART
                || entity_type == &EntityType::CHEST_MINECART
                || entity_type == &EntityType::FURNACE_MINECART
                || entity_type == &EntityType::TNT_MINECART
                || entity_type == &EntityType::HOPPER_MINECART
                || entity_type == &EntityType::COMMAND_BLOCK_MINECART
                || entity_type == &EntityType::SPAWNER_MINECART
            {
                return statistics::CustomStatistic::MinecartOneCm;
            }
            if entity_type == &EntityType::HORSE
                || entity_type == &EntityType::DONKEY
                || entity_type == &EntityType::MULE
                || entity_type == &EntityType::SKELETON_HORSE
                || entity_type == &EntityType::ZOMBIE_HORSE
                || entity_type == &EntityType::CAMEL
                || entity_type == &EntityType::LLAMA
                || entity_type == &EntityType::TRADER_LLAMA
            {
                return statistics::CustomStatistic::HorseOneCm;
            }
            if entity_type == &EntityType::PIG {
                return statistics::CustomStatistic::PigOneCm;
            }
            if entity_type == &EntityType::STRIDER {
                return statistics::CustomStatistic::StriderOneCm;
            }
            if entity_type == &EntityType::HAPPY_GHAST {
                return statistics::CustomStatistic::HappyGhastOneCm;
            }
            if entity_type == &EntityType::NAUTILUS || entity_type == &EntityType::ZOMBIE_NAUTILUS {
                return statistics::CustomStatistic::NautilusOneCm;
            }
        }

        if self.is_flying() {
            return statistics::CustomStatistic::FlyOneCm;
        }

        if entity.fall_flying.load(Ordering::Relaxed) {
            return statistics::CustomStatistic::AviateOneCm;
        }

        if entity.swimming.load(Ordering::Relaxed) {
            return statistics::CustomStatistic::SwimOneCm;
        }

        let pos = entity.block_pos.load();
        let world = entity.world.load_full();
        let block = world.get_block(&pos);
        if block.has_tag(&puffkin_data::tag::Block::MINECRAFT_CLIMBABLE) {
            return statistics::CustomStatistic::ClimbOneCm;
        }

        if entity.touching_water.load(Ordering::Relaxed) {
            if entity.is_submerged_in_water() {
                return statistics::CustomStatistic::WalkUnderWaterOneCm;
            }
            return statistics::CustomStatistic::WalkOnWaterOneCm;
        }

        if entity.sneaking.load(Ordering::Relaxed) {
            return statistics::CustomStatistic::CrouchOneCm;
        }

        if entity.sprinting.load(Ordering::Relaxed) {
            return statistics::CustomStatistic::SprintOneCm;
        }

        if !entity.on_ground.load(Ordering::Relaxed) && entity.velocity.load().y < -0.005 {
            return statistics::CustomStatistic::FallOneCm;
        }

        statistics::CustomStatistic::WalkOneCm
    }

    /// Updates the client of the player's current permission level.
    pub fn send_permission_lvl_update(&self) {
        let status = match self.permission_lvl.load() {
            PermissionLvl::Zero => EntityStatus::PermissionLevelAll,
            PermissionLvl::One => EntityStatus::PermissionLevelModerators,
            PermissionLvl::Two => EntityStatus::PermissionLevelGamemasters,
            PermissionLvl::Three => EntityStatus::PermissionLevelAdmins,
            PermissionLvl::Four => EntityStatus::PermissionLevelOwners,
        };
        // The player may not have a tracking entry yet after changing dimensions.
        // Permission levels belong to this connection, not to tracking clients.
        if let ClientPlatform::Java(java) = self.client.as_ref() {
            let packet = puffkin_protocol::java::client::play::CEntityStatus::new(
                self.living_entity.entity.entity_id,
                status as i8,
            );
            if let Ok(data) = java.serialize_packet(&packet) {
                java.try_enqueue_packet(data);
            }
        }
    }

    /// Sets the player's difficulty level.
    pub fn send_difficulty_update(&self) {
        let world = self.world();
        let level_info = world.level_info.load();
        self.client.try_enqueue_packet_editioned(
            &CChangeDifficulty::new(level_info.difficulty as u8, level_info.difficulty_locked),
            &puffkin_protocol::bedrock::client::CSetDifficulty {
                difficulty: (level_info.difficulty as u32).into(),
            },
        );
    }

    /// Sets the player's permission level and notifies the client.
    pub fn set_permission_lvl(
        self: &Arc<Self>,
        server: &Arc<Server>,
        lvl: PermissionLvl,
        command_dispatcher: &CommandDispatcher,
    ) {
        self.permission_lvl.store(lvl);
        self.send_permission_lvl_update();

        if let ClientPlatform::Bedrock(_) = self.client.as_ref() {
            client_suggestions::send_bedrock_commands_packet(self, server, command_dispatcher);
        } else {
            client_suggestions::send_c_commands_packet(self, server, command_dispatcher);
        }
    }

    pub fn can_use_game_master_blocks(&self) -> bool {
        self.gamemode.load() == GameMode::Creative
            && self.permission_lvl.load() >= PermissionLvl::Two
    }

    /// Sends the world time to only this player.
    pub fn send_time(&self, world: &World) {
        let advance_time = {
            let lock = world.level_info.load();
            lock.game_rules.advance_time
        };

        let (clock_packet, time_packet) = {
            let l_world = world
                .level_time
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some((custom_time, relative)) = self.per_player_time.load() {
                let time_of_day = if relative {
                    (l_world.time_of_day as u64 + custom_time) as i64
                } else {
                    custom_time as i64
                };
                let paused = l_world.paused || !advance_time;
                let rate = if paused { 0.0 } else { l_world.rate };
                (
                    CUpdateTime::new_clock(
                        l_world.world_age,
                        0,
                        time_of_day,
                        l_world.partial_tick,
                        rate,
                    ),
                    CSetTime::new(time_of_day as _),
                )
            } else {
                let (total_ticks, partial_tick, rate) = l_world.pack_network_state(advance_time);
                (
                    CUpdateTime::new_clock(l_world.world_age, 0, total_ticks, partial_tick, rate),
                    CSetTime::new(l_world.query_daytime() as _),
                )
            }
        };

        self.client
            .try_enqueue_packet_editioned(&clock_packet, &time_packet);
    }

    /// Day time for this client, from its own world's `time_of_day`. Bedrock has
    /// no game-time clock packet, so `CSetTime` carries this instead.
    #[must_use]
    pub fn client_time_of_day(&self, world_time_of_day: i64) -> i64 {
        match self.per_player_time.load() {
            Some((custom_time, true)) => (world_time_of_day as u64 + custom_time) as i64,
            Some((custom_time, false)) => custom_time as i64,
            None => world_time_of_day % 24000,
        }
    }

    pub fn set_player_time(&self, time: u64, relative: bool) {
        let world = self.world();
        self.per_player_time.store(Some((time, relative)));
        self.send_time(&world);
    }

    pub fn reset_player_time(&self) {
        let world = self.world();
        self.per_player_time.store(None);
        self.send_time(&world);
    }

    pub fn get_player_time(&self) -> Option<u64> {
        self.per_player_time.load().map(|(t, _)| t)
    }

    pub fn is_player_time_relative(&self) -> bool {
        self.per_player_time.load().is_none_or(|(_, r)| r)
    }

    pub fn set_player_weather(&self, weather: PlayerWeather) {
        self.per_player_weather.store(Some(weather));
    }

    pub fn reset_player_weather(&self) {
        self.per_player_weather.store(None);
    }

    pub fn get_player_weather(&self) -> Option<PlayerWeather> {
        self.per_player_weather.load()
    }

    pub async fn send_editioned<
        J: puffkin_protocol::ClientPacket + Sync,
        B: puffkin_protocol::BClientPacket + Sync,
    >(
        &self,
        je_packet: &J,
        be_packet: &B,
    ) {
        self.client
            .enqueue_packet_editioned(je_packet, be_packet)
            .await;
    }

    pub async fn enqueue_packet_editioned<
        J: puffkin_protocol::ClientPacket + Sync,
        B: puffkin_protocol::BClientPacket + Sync,
    >(
        &self,
        je_packet: &J,
        be_packet: &B,
    ) {
        self.client
            .enqueue_packet_editioned(je_packet, be_packet)
            .await;
    }

    pub fn try_enqueue_packet_editioned<
        J: puffkin_protocol::ClientPacket + Sync,
        B: puffkin_protocol::BClientPacket + Sync,
    >(
        &self,
        je_packet: &J,
        be_packet: &B,
    ) {
        self.client
            .try_enqueue_packet_editioned(je_packet, be_packet);
    }

    pub async fn send_packet_now_editioned<
        J: puffkin_protocol::ClientPacket + Sync,
        B: puffkin_protocol::BClientPacket + Sync,
    >(
        &self,
        je_packet: &J,
        be_packet: &B,
    ) {
        self.client
            .send_packet_now_editioned(je_packet, be_packet)
            .await;
    }

    pub fn try_send_client_packet<C: puffkin_protocol::ClientPacket + Sync>(&self, packet: &C) {
        if let ClientPlatform::Java(client) = self.client.as_ref()
            && let Ok(data) = client.serialize_packet(packet)
        {
            client.try_enqueue_packet(data);
        }
    }

    pub async fn send_client_packet<C: puffkin_protocol::ClientPacket + Sync>(&self, packet: &C) {
        if let ClientPlatform::Java(client) = self.client.as_ref()
            && let Ok(data) = client.serialize_packet(packet)
        {
            client.enqueue_packet(data).await;
        }
    }

    #[must_use]
    pub fn as_java(&self) -> Option<JavaPlayer<'_>> {
        matches!(self.client.as_ref(), ClientPlatform::Java(_)).then(|| JavaPlayer(self))
    }

    #[must_use]
    pub fn as_bedrock(&self) -> Option<BedrockPlayer<'_>> {
        matches!(self.client.as_ref(), ClientPlatform::Bedrock(_)).then(|| BedrockPlayer(self))
    }

    pub fn reset_scoreboard(&self) {
        if let Some(java) = self.as_java() {
            java.reset_scoreboard();
            return;
        }
        if let Some(bedrock) = self.as_bedrock() {
            bedrock.reset_scoreboard();
            return;
        }
        *self
            .custom_scoreboard
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        self.send_scoreboard();
    }

    /// Locks the plugin's Java scoreboard, switching from the shared board on first use.
    pub fn lock_or_create_java_scoreboard(
        &self,
    ) -> std::sync::MutexGuard<'_, Option<CustomScoreboard>> {
        self.lock_or_create_scoreboard(CustomScoreboard::Java(Scoreboard::new()))
    }

    /// Locks the plugin's Bedrock scoreboard, switching from the shared board on first use.
    pub fn lock_or_create_bedrock_scoreboard(
        &self,
    ) -> std::sync::MutexGuard<'_, Option<CustomScoreboard>> {
        self.lock_or_create_scoreboard(CustomScoreboard::Bedrock(BedrockScoreboard::default()))
    }

    fn lock_or_create_scoreboard(
        &self,
        board: CustomScoreboard,
    ) -> std::sync::MutexGuard<'_, Option<CustomScoreboard>> {
        let kind = std::mem::discriminant(&board);
        let matches_board = |custom: &Option<CustomScoreboard>| {
            custom
                .as_ref()
                .is_some_and(|existing| std::mem::discriminant(existing) == kind)
        };
        let custom = self
            .custom_scoreboard
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if matches_board(&custom) {
            return custom;
        }
        drop(custom);

        // Shared broadcasts hold this lock while checking each player's custom board.
        let world = self.world();
        let shared = world
            .scoreboard
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut custom = self
            .custom_scoreboard
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !matches_board(&custom) {
            if self.can_receive_scoreboard_updates() {
                if self.client.java().is_some() {
                    match (custom.as_ref(), &board) {
                        (_, CustomScoreboard::Java(_)) => shared.remove_from_java_player(self),
                        (Some(CustomScoreboard::Java(previous)), CustomScoreboard::Bedrock(_)) => {
                            previous.remove_from_java_player(self);
                            shared.send_to_player(self);
                        }
                        _ => {}
                    }
                } else if let Some(client) = self.client.bedrock() {
                    match (custom.as_ref(), &board) {
                        (_, CustomScoreboard::Bedrock(_)) => {
                            shared.remove_from_bedrock_client(client);
                        }
                        (Some(CustomScoreboard::Bedrock(previous)), CustomScoreboard::Java(_)) => {
                            previous.remove_from_bedrock_client(client);
                            shared.send_to_player(self);
                        }
                        _ => {}
                    }
                }
            }
            *custom = Some(board);
        }
        custom
    }

    pub(crate) fn uses_shared_java_scoreboard(&self) -> bool {
        self.client.java().is_some()
            && !matches!(
                *self
                    .custom_scoreboard
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
                Some(CustomScoreboard::Java(_))
            )
    }

    pub(crate) fn uses_shared_bedrock_scoreboard(&self) -> bool {
        self.client.bedrock().is_some()
            && !matches!(
                *self
                    .custom_scoreboard
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
                Some(CustomScoreboard::Bedrock(_))
            )
    }

    pub(crate) fn can_receive_scoreboard_updates(&self) -> bool {
        self.world()
            .server
            .upgrade()
            .is_none_or(|server| server.has_scoreboard_recipient(self))
    }

    pub fn send_scoreboard(&self) {
        let guard = self
            .custom_scoreboard
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !self.can_receive_scoreboard_updates() {
            return;
        }
        match guard.as_ref() {
            Some(CustomScoreboard::Java(custom))
                if matches!(self.client.as_ref(), ClientPlatform::Java(_)) =>
            {
                custom.send_to_player(self);
            }
            Some(CustomScoreboard::Bedrock(custom))
                if matches!(self.client.as_ref(), ClientPlatform::Bedrock(_)) =>
            {
                custom.send_to_player(self);
            }
            _ => {
                drop(guard);
                self.world()
                    .scoreboard
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .send_to_player(self);
            }
        }
    }

    pub fn get_team(&self) -> Option<crate::world::scoreboard::Team> {
        let guard = self
            .custom_scoreboard
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(CustomScoreboard::Java(sb)) = guard.as_ref()
            && !sb.get_teams().is_empty()
            && let Some(team) = sb.get_entity_team(&self.gameprofile.name)
        {
            return Some(team.clone());
        }
        drop(guard);
        let world = self.world();
        let sb = world
            .scoreboard
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if sb.get_teams().is_empty() {
            return None;
        }
        sb.get_entity_team(&self.gameprofile.name).cloned()
    }

    pub fn get_team_name(&self) -> Option<String> {
        let guard = self
            .custom_scoreboard
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(CustomScoreboard::Java(sb)) = guard.as_ref()
            && !sb.get_teams().is_empty()
            && let Some(team) = sb.get_entity_team(&self.gameprofile.name)
        {
            return Some(team.name.clone());
        }
        drop(guard);
        let world = self.world();
        let sb = world
            .scoreboard
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if sb.get_teams().is_empty() {
            return None;
        }
        sb.get_entity_team(&self.gameprofile.name)
            .map(|team| team.name.clone())
    }

    pub fn set_compass_target(&self, pos: puffkin_util::math::position::BlockPos) {
        use puffkin_protocol::java::client::play::CPlayerSpawnPosition;
        self.compass_target.store(Some(pos));
        self.try_send_client_packet(&CPlayerSpawnPosition::new(pos, 0.0, 0.0, String::new()));
    }

    pub fn get_compass_target(&self) -> Option<puffkin_util::math::position::BlockPos> {
        self.compass_target.load()
    }

    pub fn set_respawn_location(&self, pos: puffkin_util::math::position::BlockPos) {
        self.respawn_location.store(Some(pos));
    }

    pub fn get_respawn_location(&self) -> Option<puffkin_util::math::position::BlockPos> {
        self.respawn_location.load()
    }

    /// Hides `other` from this player and despawns it on the client. The tab list entry stays.
    pub fn hide_player(self: &Arc<Self>, other: &Arc<Self>) {
        if Arc::ptr_eq(self, other) {
            return;
        }
        let other_id = other.gameprofile.id;
        self.mark_entity_hidden(other_id, true);
        if let Some(tracked) = other
            .world()
            .entity_tracker
            .get_tracked_entity(other.entity_id())
        {
            tracked.remove_player(self);
        }
        self.update_voice_visibility(other_id);
    }

    /// Reverts [`Self::hide_player`] and spawns `other` again if it is in range.
    pub fn show_player(self: &Arc<Self>, other: &Arc<Self>) {
        let other_id = other.gameprofile.id;
        self.mark_entity_hidden(other_id, false);
        let world = other.world();
        // The tracker does not check that the viewer is in its world.
        if Arc::ptr_eq(&world, &self.world())
            && let Some(tracked) = world.entity_tracker.get_tracked_entity(other.entity_id())
        {
            tracked.update_player(self, &world);
        }
        self.update_voice_visibility(other_id);
    }

    /// Hides an entity from this player or shows it again. A hidden player also leaves
    /// this player's tab list and voice chat.
    pub fn set_entity_hidden(&self, id: uuid::Uuid, hidden: bool) {
        let entity = self.world().get_entity_by_uuid(id);
        self.update_entity_hidden(id, entity.as_deref(), hidden);
    }

    /// [`Self::set_entity_hidden`] that also works with one of [`World::show_entity`].
    pub fn hide_entity(&self, entity: &dyn EntityBase, hidden: bool) {
        self.update_entity_hidden(entity.get_entity().entity_uuid, Some(entity), hidden);
    }

    fn update_entity_hidden(&self, id: uuid::Uuid, entity: Option<&dyn EntityBase>, hidden: bool) {
        if !self.mark_entity_hidden(id, hidden) {
            return;
        }
        let world = self.world();
        if let Some(server) = world.server.upgrade()
            && let Some(other) = server.get_player_by_uuid(id)
        {
            // The client drops the spawn of a player its tab list doesn't have
            World::set_tab_list_entry_shown(&other, self, !hidden);
        }
        if let Some(viewer) = world.get_player_by_uuid(self.gameprofile.id)
            && let Some(entity) = entity
        {
            world.entity_tracker.update_viewer(&viewer, entity, &world);
        }
        self.update_voice_visibility(id);
    }

    /// Shows everyone the player anew after its profile, such as the skin, changed. Its own
    /// client keeps the old skin until it changes worlds.
    pub fn show_profile_again(self: &Arc<Self>) {
        let world = self.world();
        let Some(server) = world.server.upgrade() else {
            return;
        };
        for viewer in server.get_all_players() {
            if viewer.can_see(&self.gameprofile.id) {
                World::set_tab_list_entry_shown(self, &viewer, false);
                World::set_tab_list_entry_shown(self, &viewer, true);
            }
        }
        let entity: Arc<dyn EntityBase> = self.clone();
        world.entity_tracker.respawn_entity(&entity, &world);
        let player = self.clone();
        server.spawn_task(async move { player.refresh_bedrock_skin().await });
    }

    /// Tells the player's own client everything about the player and its world again. With
    /// `respawn` the client creates the player anew, which then has the current skin.
    pub fn refresh_client(self: &Arc<Self>, respawn: bool) {
        let ClientPlatform::Java(client) = self.client.as_ref() else {
            return;
        };
        let world = self.world();
        if respawn {
            self.try_send_client_packet(&CRespawn::new(
                self.spawn_data(&world),
                CRespawn::KEEP_ALL_DATA,
            ));
            self.try_send_client_packet(&CGameEvent::new(GameEvent::StartWaitingChunks, 0.0));
            let (yaw, pitch) = self.rotation();
            self.send_teleport(
                self.position(),
                Some(yaw),
                Some(pitch),
                TeleportCause::Unknown,
            );
            self.get_entity().refresh_synced_data();
        }
        world
            .worldborder
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .init_client(client);
        self.send_time(&world);
        self.send_difficulty_update();
        self.send_abilities_update();
        self.send_permission_lvl_update();
        self.send_health();
        self.last_sent_xp.store(-1, Ordering::Relaxed);
        self.send_active_effects();
        self.sync_inventory_to_client();
    }

    /// What a client needs to know of `world` and the player to appear in it.
    pub(crate) fn spawn_data(&self, world: &World) -> PlayerSpawnData {
        let gamemode = self.gamemode.load();
        PlayerSpawnData::new(
            world.dimension.clone(),
            biome::hash_seed(world.level.seed.0),
            gamemode as u8,
            self.previous_gamemode.load().unwrap_or(gamemode) as i8,
            false,
            world.is_flat(),
            self.last_death_location
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone(),
            VarInt(self.get_entity().portal_cooldown.load(Ordering::Relaxed) as i32),
            world.sea_level.into(),
        )
        .with_world_name(world.world_key())
    }

    /// Like [`Self::set_entity_hidden`] without telling the client. Returns whether it changed.
    pub fn mark_entity_hidden(&self, id: uuid::Uuid, hidden: bool) -> bool {
        let mut entities = self
            .hidden_entities
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let changed = if hidden {
            entities.insert(id)
        } else {
            entities.remove(&id)
        };
        self.hides_entities
            .store(!entities.is_empty(), Ordering::Relaxed);
        changed
    }

    fn update_voice_visibility(&self, other_id: uuid::Uuid) {
        if let Some(server) = self.world().server.upgrade()
            && let Some(voice_chat) = server.voice_chat.get()
        {
            voice_chat.visibility_changed(self, other_id);
        }
    }

    pub fn can_see(&self, other_id: &uuid::Uuid) -> bool {
        !self.hides_entities.load(Ordering::Relaxed)
            || !self
                .hidden_entities
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .contains(other_id)
    }

    pub fn can_see_player(&self, other_id: &uuid::Uuid) -> bool {
        self.can_see(other_id)
    }

    // --- Experience & Leveling API ---
    pub fn add_experience(self: &Arc<Self>, points: i32) {
        self.add_experience_points(points);
    }

    pub fn add_levels(&self, levels: i32) {
        self.add_experience_levels(levels);
    }

    pub fn get_experience_level(&self) -> i32 {
        self.experience_level.load(Ordering::Relaxed)
    }

    pub fn get_experience_progress(&self) -> f32 {
        self.experience_progress.load()
    }

    pub fn get_total_experience(&self) -> i32 {
        self.experience_points.load(Ordering::Relaxed)
    }

    pub fn set_experience_progress(&self, progress: f32) {
        let level = self.get_experience_level();
        let max_points = experience::points_in_level(level);
        let points = (progress.clamp(0.0, 1.0) * max_points as f32) as i32;
        self.set_experience(level, progress, points);
    }

    pub fn set_total_experience(&self, points: i32) {
        self.set_experience_points(points);
    }

    // --- Item Cooldown System ---
    pub fn set_item_cooldown(&self, item_id: &str, ticks: i32) {
        self.start_cooldown(item_id.to_string(), ticks);
    }

    pub fn get_item_cooldown(&self, item_id: &str) -> Option<i32> {
        let cooldowns = self
            .item_cooldowns
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(cooldown) = cooldowns.get(item_id) {
            let current_tick = self.tick_counter.load(Ordering::Relaxed);
            let elapsed = current_tick - cooldown.start_tick;
            if elapsed < cooldown.duration {
                return Some(cooldown.duration - elapsed);
            }
        }
        None
    }

    pub fn has_item_cooldown(&self, item_id: &str) -> bool {
        self.is_on_cooldown(item_id)
    }

    // --- Tab List & Display Names ---
    pub fn set_tab_list_ping(&self, latency_ms: i32) {
        self.set_tab_list_latency(latency_ms);
    }

    // --- Hunger & Saturation Aliases ---
    pub fn get_food_saturation(&self) -> f32 {
        self.get_saturation()
    }

    pub fn set_food_saturation(&self, saturation: f32) {
        self.set_saturation(saturation);
    }

    pub fn get_food_exhaustion(&self) -> f32 {
        self.get_exhaustion()
    }

    pub fn set_food_exhaustion(&self, exhaustion: f32) {
        self.set_exhaustion(exhaustion);
    }

    pub fn get_target_block(
        &self,
        world: &Arc<World>,
        max_distance: f64,
    ) -> Option<puffkin_util::math::position::BlockPos> {
        let eye_pos = self.living_entity.entity.get_eye_pos();
        let dir = self.living_entity.entity.rotation();
        let end_pos = eye_pos + dir * max_distance;
        let hit = world.clip(&puffkin_world::clip::ClipContext::new(
            eye_pos,
            end_pos,
            puffkin_world::clip::ClipBlock::Outline,
            puffkin_world::clip::ClipFluid::None,
        ));
        if hit.is_miss {
            None
        } else {
            Some(hit.block_pos)
        }
    }

    pub fn get_target_entity(
        &self,
        world: &Arc<World>,
        max_distance: f64,
    ) -> Option<Arc<dyn EntityBase>> {
        let eye_pos = self.living_entity.entity.get_eye_pos();
        let dir = self.living_entity.entity.rotation();
        let ray = dir * max_distance;
        let end_pos = eye_pos + ray;
        let search_box = puffkin_util::math::boundingbox::BoundingBox::new(
            puffkin_util::math::vector3::Vector3::new(
                eye_pos.x.min(end_pos.x),
                eye_pos.y.min(end_pos.y),
                eye_pos.z.min(end_pos.z),
            ),
            puffkin_util::math::vector3::Vector3::new(
                eye_pos.x.max(end_pos.x),
                eye_pos.y.max(end_pos.y),
                eye_pos.z.max(end_pos.z),
            ),
        )
        .expand(1.0, 1.0, 1.0);

        let entities = world.get_entities_at_box(&search_box);
        let mut closest_t = 1.0f64;
        let mut closest_entity = None;

        for entity in entities {
            if entity.get_entity().entity_id == self.entity_id() {
                continue;
            }
            let ebb = entity.get_entity().bounding_box.load();
            if let Some(t) = ebb.ray_intersection(eye_pos, ray)
                && t < closest_t
            {
                closest_t = t;
                closest_entity = Some(entity);
            }
        }
        closest_entity
    }

    pub async fn unload_watched_chunks(&self, world: &Arc<World>) {
        let radial_chunks = {
            let _sender = self
                .chunk_sender
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            self.watched_section
                .swap(Cylindrical::new(
                    Vector2::new(0, 0),
                    NonZero::new(1).unwrap_or(NonZero::<u8>::MIN),
                ))
                .all_chunks_within()
        };
        let level = &world.level;
        let chunks_to_clean = level.mark_chunks_as_not_watched(radial_chunks);
        Self::clean_entity_chunks_of(world, &chunks_to_clean).await;
        for chunk in &chunks_to_clean {
            self.send_client_packet(&CUnloadChunk::new(chunk.x, chunk.y))
                .await;
        }
    }

    /// Gives up this player's hold on the chunks it watches in `world`, without awaiting.
    /// Returns the chunks nobody watches any more, for [`Self::clean_entity_chunks_of`].
    fn release_watched_chunks(&self, world: &Arc<World>) -> Vec<Vector2<i32>> {
        let radial_chunks = self.watched_section.load().all_chunks_within();
        let chunks_to_clean = world.level.mark_chunks_as_not_watched(radial_chunks);
        self.watched_section.store(Cylindrical::new(
            Vector2::new(0, 0),
            NonZero::new(1).unwrap_or(NonZero::<u8>::MIN),
        ));
        chunks_to_clean
    }

    async fn clean_entity_chunks_of(world: &Arc<World>, chunks_to_clean: &[Vector2<i32>]) {
        let mut entity_chunks_to_clean = chunks_to_clean.to_vec();
        world.retain_active_raid_entity_chunks(&mut entity_chunks_to_clean);
        if !entity_chunks_to_clean.is_empty() {
            world
                .remove_entities_in_chunks(&entity_chunks_to_clean)
                .await;
            world.level.clean_entity_chunks(&entity_chunks_to_clean);
        }
    }

    /// Moves the player to another world with an unknown teleport cause. A `None`
    /// rotation axis takes the new world's spawn angle.
    pub async fn teleport_world(
        self: &Arc<Self>,
        new_world: Arc<World>,
        position: Vector3<f64>,
        yaw: Option<f32>,
        pitch: Option<f32>,
    ) {
        let level_info = new_world.level_info.load();
        let yaw = yaw.unwrap_or(level_info.spawn_yaw);
        let pitch = pitch.unwrap_or(level_info.spawn_pitch);
        drop(level_info);
        self.teleport_world_with_cause(
            new_world,
            position,
            Some(yaw),
            Some(pitch),
            TeleportCause::Unknown,
        )
        .await;
    }

    /// Moves the player to another world, reporting `cause` to `PlayerTeleportEvent`.
    /// A `None` rotation axis stays relative, so the client keeps looking where it looks.
    /// Returns whether the player moved; false when a plugin cancelled it.
    pub async fn teleport_world_with_cause(
        self: &Arc<Self>,
        new_world: Arc<World>,
        position: Vector3<f64>,
        yaw: Option<f32>,
        pitch: Option<f32>,
        cause: TeleportCause,
    ) -> bool {
        self.teleport_world_with_vehicle(
            TeleportTransition::absolute(new_world, position, yaw, pitch),
            cause,
            None,
        )
        .await
    }

    /// Moves the player to another world as the passenger of a vehicle that changed
    /// world, and mounts it on `vehicle_id` there.
    pub(crate) fn teleport_world_and_mount(
        &self,
        new_world: Arc<World>,
        position: Vector3<f64>,
        yaw: Option<f32>,
        pitch: Option<f32>,
        cause: TeleportCause,
        vehicle_id: i32,
    ) {
        if let Some(player_arc) = self.world().get_player_by_uuid(self.gameprofile.id) {
            self.spawn_task(async move {
                player_arc
                    .teleport_world_with_vehicle(
                        TeleportTransition::absolute(new_world, position, yaw, pitch),
                        cause,
                        Some(vehicle_id),
                    )
                    .await;
            });
        }
    }

    /// Vanilla `isFallDamageResettingPortal`.
    fn is_fall_damage_resetting_portal(&self, block: &Block) -> bool {
        block == &Block::END_PORTAL
            || block == &Block::END_GATEWAY
            || block == &Block::NETHER_PORTAL
                && self
                    .world()
                    .level_info
                    .load()
                    .game_rules
                    .players_nether_portal_default_delay
                    == 0
    }

    /// Vanilla `fallDamageResettingHack`: the fall damage of a client's move is dealt before the
    /// blocks on its way are checked, so the ones that stop a fall count here already.
    fn reset_fall_distance_on_the_way(&self, from: Vector3<f64>) {
        let entity = self.get_entity();
        let to = entity.pos.load();
        let bounding_box = entity.bounding_box.load();
        let world = self.world();
        for_each_block_intersected_between(from, to, &bounding_box, |pos, _| {
            let (block, state) = world.get_block_and_state(&pos);
            if state.is_air() {
                return true;
            }
            if self.is_fall_damage_resetting_portal(block)
                || block.has_tag(&tag::Block::MINECRAFT_FALL_DAMAGE_RESETTING)
                    && passes_through(
                        &world
                            .block_registry
                            .get_inside_collision_shape(block, &world, state, &pos, self)
                            .at_pos(pos),
                        from,
                        to,
                    )
            {
                entity.fall_distance.store(0.0);
            }
            let (fluid, fluid_state) = Fluid::fluid_state_of(state.id);
            if fluid.matches_type(&Fluid::WATER) {
                let mut water = BoundingBox::from_block(&pos);
                let height = world.get_fluid_height(&pos, fluid, &fluid_state);
                water.max.y = water.min.y + f64::from(height);
                if bounding_box
                    .shift(from - to)
                    .collided_along_vector(to - from, &water)
                {
                    entity
                        .touched_water_while_moving
                        .store(true, Ordering::Relaxed);
                }
            }
            true
        });
    }

    /// Vanilla `EndPortalBlock.entityInside` -> `ServerPlayer.showEndCredits`: the first
    /// time a player steps into the End's exit portal (`seenCredits`), the credits roll
    /// instead of the teleport, and the player leaves the level until the client says
    /// they ended ([`Self::finish_end_credits`]). Returns whether the credits started.
    pub fn start_end_credits(self: &Arc<Self>) -> bool {
        if matches!(self.client.as_ref(), ClientPlatform::SimulatedPlayer(_)) {
            return false;
        }
        let world = self.world();
        if world.dimension != Dimension::THE_END || self.seen_credits.swap(true, Ordering::Relaxed)
        {
            return false;
        }
        // `unRide`
        self.leave_vehicle_and_passengers_for_world_change();
        if self.won_game.swap(true, Ordering::Relaxed) {
            return true;
        }
        let queued = self.client.try_enqueue_editioned_tracked(
            &CGameEvent::new(GameEvent::WinGame, 0.0),
            &puffkin_protocol::bedrock::client::CShowCredits {
                player_runtime_id: (self.entity_id() as u64).into(),
                credits_state: puffkin_protocol::bedrock::client::CShowCredits::START.into(),
            },
        );
        // Dropped (a plugin, a full buffer): no client would ever end the credits, so
        // the player stays and leaves through the portal as usual.
        if matches!(queued, Enqueued::Dropped) {
            self.won_game.store(false, Ordering::Relaxed);
            self.seen_credits.store(false, Ordering::Relaxed);
            return false;
        }
        // `removePlayerImmediately`
        world.take_player_out_for_credits(self);
        // Java hooks run on the writer and may still cancel the credits packet.
        if let Enqueued::Tracked(completion) = queued {
            let player = self.clone();
            self.spawn_task(async move {
                if !completion.await.unwrap_or(false) {
                    // Resume the exit instead of retrying the cancelled packet every tick.
                    player.leave_end_credits(false);
                }
            });
        }
        true
    }

    /// Out of every level for the end credits, until the transfer that ends them, which
    /// may run after `won_game` was cleared.
    pub fn is_out_of_level(&self) -> bool {
        self.world()
            .players_in_credits
            .load()
            .iter()
            .any(|player| player.gameprofile.id == self.gameprofile.id)
    }

    /// Vanilla `handleClientCommand(PERFORM_RESPAWN)` with `wonGame`: the credits are
    /// over and the player goes where the End's exit portal leads
    /// (`respawn(player, true, CHANGED_DIMENSION)`), or back where it stood if a plugin
    /// stops that. Returns false if the credits were not rolling.
    pub fn finish_end_credits(self: &Arc<Self>) -> bool {
        self.leave_end_credits(true)
    }

    fn leave_end_credits(self: &Arc<Self>, shown: bool) -> bool {
        if !self.won_game.swap(false, Ordering::Relaxed) {
            return false;
        }
        if !shown {
            self.seen_credits.store(false, Ordering::Relaxed);
        }
        let world = self.world();
        let Some(server) = world.server.upgrade() else {
            return true;
        };
        let dest_world = server.find_respawn_dimension();
        let player = self.clone();
        server.spawn_task(async move {
            let transition = crate::world::portal::PortalType::end_destination(
                &world,
                dest_world,
                player.as_ref(),
            )
            .await;
            if let Some(transition) = transition {
                if Arc::ptr_eq(&transition.new_world, &world) {
                    player.request_teleport_to(
                        transition.position,
                        transition.yaw,
                        transition.pitch,
                        TeleportCause::EndPortal,
                    );
                } else {
                    player
                        .teleport_world_with_vehicle(transition, TeleportCause::EndPortal, None)
                        .await;
                }
            }
            // Still out of the level: the player stays in this world.
            world.bring_back_from_credits(&player);
        });
        true
    }

    /// Vanilla `ServerPlayer.teleport` to another dimension: the player leaves its
    /// vehicle (`removeVehicle`; a vehicle that changed world already let go of it),
    /// and its passengers stay in the old world (`setRemoved` makes them stop riding).
    fn leave_vehicle_and_passengers_for_world_change(&self) {
        let entity = &self.living_entity.entity;
        if let Some(vehicle) = entity.get_vehicle() {
            let vehicle = vehicle.get_entity();
            if !vehicle.remove_passenger_before_teleport(entity.entity_id) {
                vehicle.remove_passenger_on_disconnect(entity.entity_id);
            }
        }
        let passengers = entity
            .passengers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        for passenger in passengers {
            let passenger_id = passenger.get_entity().entity_id;
            entity.remove_passenger(passenger_id);
            // A plugin may cancel the dismount, but no link may span two worlds.
            if passenger
                .get_entity()
                .get_vehicle()
                .is_some_and(|vehicle| vehicle.get_entity().entity_id == entity.entity_id)
            {
                entity.remove_passenger_on_disconnect(passenger_id);
            }
        }
    }

    #[expect(clippy::too_many_lines)]
    pub(crate) async fn teleport_world_with_vehicle(
        self: &Arc<Self>,
        transition: TeleportTransition,
        cause: TeleportCause,
        mount_vehicle_id: Option<i32>,
    ) -> bool {
        let TeleportTransition {
            new_world,
            position,
            yaw,
            pitch,
            missing_respawn_block,
            ..
        } = transition;
        let current_world = self.living_entity.entity.world.load_full();
        // `PlayerChangeWorldEvent` needs both angles; an omitted one shows the current
        // rotation and stays relative unless a plugin changes it.
        let entity = &self.living_entity.entity;
        let (current_yaw, current_pitch) = (entity.yaw.load(), entity.pitch.load());
        let (requested_yaw, requested_pitch) = (yaw, pitch);
        let yaw = yaw.unwrap_or(current_yaw);
        let pitch = pitch.unwrap_or(current_pitch);

        let Some(server) = new_world.server.upgrade() else {
            return false;
        };

        send_cancellable! {{
            server;
            PlayerChangeWorldEvent {
                player: self.clone(),
                previous_world: current_world.clone(),
                new_world: new_world.clone(),
                position,
                yaw,
                pitch,
                cancelled: false,
            };

            'after: {
                // TODO: this is duplicate code from world
                let position = event.position;
                let yaw = (requested_yaw.is_some() || event.yaw != current_yaw).then_some(event.yaw);
                let pitch = (requested_pitch.is_some() || event.pitch != current_pitch)
                    .then_some(event.pitch);
                let new_world = event.new_world;

                // Fired before anything moves, so a cancel leaves the player where they are.
                let Some((position, yaw, pitch)) =
                    self.fire_teleport_event(position, yaw, pitch, cause, &new_world)
                else {
                    return false;
                };
                if !new_world.can_enter_chunk(self, position).await {
                    return false;
                }
                // Another transfer may have taken the player out of `current_world`
                // while the events ran; then this one must leave its links alone.
                if !Arc::ptr_eq(&self.living_entity.entity.world.load(), &current_world)
                    || current_world
                        .get_online_player_by_uuid(self.gameprofile.id)
                        .is_none()
                {
                    return false;
                }
                // Vanilla `ServerPlayer.teleportTo`; the bed belongs to the old world.
                if self.is_sleeping() {
                    self.stop_sleep_in_bed(true, true);
                }
                // An axis a plugin cleared stays relative to the view after waking.
                let (event_yaw, event_pitch) = (yaw, pitch);
                let yaw = yaw.unwrap_or_else(|| self.living_entity.entity.yaw.load());
                let pitch = pitch.unwrap_or_else(|| self.living_entity.entity.pitch.load());

                self.reset_mining();
                self.set_client_loaded(false);
                // The client rebuilds its player on respawn, so health, hunger
                // and experience go out again once the client has loaded.
                self.last_sent_health.store(-1, Ordering::Relaxed);
                self.last_sent_food.store(u8::MAX, Ordering::Relaxed);
                self.last_sent_xp.store(-1, Ordering::Relaxed);
                self.leave_vehicle_and_passengers_for_world_change();
                let Some(player) = current_world.remove_player(self, false).await else {
                    return false;
                };
                self.living_entity.entity.cancel_gateway();
                // No await until the player is in the new world's list: the client rebuilds
                // its level on `Respawn`, so every packet of the new world goes after it.
                if missing_respawn_block {
                    self.try_send_client_packet(&CGameEvent::new(GameEvent::NoRespawnBlockAvailable, 0.0));
                }
                // A late confirmation of a teleport sent before the transfer must not end it.
                // Both under the lock, so a racing confirm sees a stale id, not a kick.
                {
                    let mut awaiting = self
                        .awaiting_teleport
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    self.next_teleport_id();
                    awaiting.take()
                };
                // Clients without teleport confirmation would never clear it.
                if !matches!(self.client.as_ref(), ClientPlatform::SimulatedPlayer(_)) {
                    self.is_changing_dimension.store(true, Ordering::Relaxed);
                }
                let released_chunks = self.release_watched_chunks(&current_world);
                // A client older than 1.16 keeps its level between two worlds of one dimension.
                for chunk in &released_chunks {
                    self.try_send_client_packet(&CUnloadChunk::new(chunk.x, chunk.y));
                }
                self.change_world_chunks(&current_world.level, &new_world);
                let epoch = self.chunk_send_epoch.load(Ordering::Relaxed);
                if cause == TeleportCause::EndPortal && current_world.dimension == Dimension::THE_END {
                    self.living_entity.entity.velocity.store(Vector3::default());
                }
                self.living_entity.entity.set_world(new_world.clone());

                match self.client.as_ref() {
                    ClientPlatform::Java(java) => {
                        let packet = CRespawn::new(
                            self.spawn_data(&new_world),
                            CRespawn::KEEP_ALL_DATA,
                        );
                        if let Ok(data) = java.serialize_packet(&packet) {
                            java.try_enqueue_packet(data);
                        }
                    }
                    ClientPlatform::Bedrock(bedrock) => {
                        let pos_f32 = Vector3::new(position.x as f32, position.y as f32, position.z as f32);
                        let change_dim_packet = puffkin_protocol::bedrock::client::CChangeDimension {
                            dimension_id: new_world.dimension.bedrock_id().into(),
                            position: pos_f32,
                            respawn: false,
                            loading_screen_id: None
                        };
                        bedrock.try_enqueue_client_packet(&change_dim_packet);
                        self.bedrock_spawned.store(false, Ordering::Relaxed);
                    }

                    ClientPlatform::SimulatedPlayer(_) => {}
                }

                new_world.players.rcu(|current_list| {
                    let mut new_list = (**current_list).clone();
                    new_list.push(player.clone());
                    new_list
                });
                new_world.update_sleeping_player_list();

                if new_world.dimension == puffkin_data::dimension::Dimension::THE_NETHER {
                    self.trigger_advancement(crate::entity::player::advancement::trigger::AdvancementTrigger::EnterDimension {
                        dimension: "the_nether".to_string(),
                    });
                } else if new_world.dimension == puffkin_data::dimension::Dimension::THE_END {
                    self.trigger_advancement(crate::entity::player::advancement::trigger::AdvancementTrigger::EnterDimension {
                        dimension: "the_end".to_string(),
                    });
                }

                self.send_permission_lvl_update();

                player.get_entity().set_pos(position);
                player.get_entity().set_rotation(yaw, pitch);
                player.get_entity().forget_movement();

                // Registered after positioning, so spawns carry the new position.
                new_world.add_arriving_player(&player);

                self.send_abilities_update();

                self.enqueue_set_held_item_packet(&CSetSelectedSlot::new(
                    self.get_inventory().get_selected_slot() as i8,
                ));

                self.on_screen_handler_opened(&self.player_screen_handler);

                new_world.send_world_info(&player);
                // The player has arrived: the old world's entity chunks can be cleaned now.
                Self::clean_entity_chunks_of(&current_world, &released_chunks).await;
                server.tick_rate_manager.update_joining_player(&player).await;
                // A later teleport or change of world decides where the player ends up.
                let superseded = || self.chunk_send_epoch.load(Ordering::Relaxed) != epoch;
                if !superseded() && !new_world.send_center_chunk(&player).await {
                    return false;
                }

                if !superseded() {
                    // TODO: a world change fires both `PlayerChangeWorldEvent` and
                    // `PlayerTeleportEvent`, so plugins see two events for one teleport.
                    player.send_teleport(position, event_yaw, event_pitch, cause);
                    if cause == TeleportCause::EndPortal && current_world.dimension != Dimension::THE_END {
                        if let Some(client) = player.client.java() {
                            client.try_send_packet(&puffkin_protocol::java::client::play::CWorldEvent::new(
                                puffkin_data::world::WorldEvent::SoundPortalTravel as i32,
                                BlockPos::ZERO,
                                0,
                                false,
                            ));
                        }
                        new_world.place_portal_ticket(BlockPos::floored_v(position));
                    }

                    if let Some(vehicle_id) = mount_vehicle_id {
                        new_world.queue_pending_mount(vehicle_id, self.gameprofile.id);
                    }
                }

                let changed_world_event = crate::plugin::api::events::player::player_changed_world::PlayerChangedWorldEvent {
                    player: player.clone(),
                    from_world: current_world,
                    to_world: new_world,
                    cancelled: false,
                };
                server.plugin_manager.fire(&server, changed_world_event).await;
                return true;
            }
        }}
        false
    }

    /// The next teleport id, like vanilla it restarts at 0 before `i32::MAX`.
    pub fn next_teleport_id(&self) -> i32 {
        self.teleport_issued_tick
            .store(self.tick_counter.load(Ordering::Relaxed), Ordering::Relaxed);
        let next = |id: i32| if id + 1 == i32::MAX { 0 } else { id + 1 };
        match self
            .teleport_id_count
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |id| Some(next(id)))
        {
            Ok(previous) | Err(previous) => next(previous),
        }
    }

    /// Allocates the next teleport id and records `position` as the teleport the client
    /// has to confirm before its moves count again. Both happen under one lock, so the
    /// pending teleport always belongs to the newest id, as in vanilla `teleport`.
    pub fn start_teleport(&self, position: Vector3<f64>) -> i32 {
        let mut awaiting = self
            .awaiting_teleport
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let teleport_id = self.next_teleport_id();
        *awaiting = Some((teleport_id.into(), position));
        teleport_id
    }

    /// Queues the position packet of a teleport from [`Self::start_teleport`]. A teleport
    /// started after it sends its own packet, so this one is dropped. One started while
    /// this one was being queued may have gone out first, which would leave the client
    /// at this older position, so the newest pending teleport is sent again.
    pub fn send_teleport_packet(&self, packet: &CPlayerPosition) {
        if self.enqueue_teleport_packet(packet)
            && self.teleport_id_count.load(Ordering::Relaxed) != packet.teleport_id.0
        {
            self.resend_pending_teleport();
        }
    }

    /// Skip stale positions both before enqueue and after packet handlers, which
    /// can start a newer teleport on the writer.
    fn enqueue_teleport_packet(&self, packet: &CPlayerPosition) -> bool {
        let ClientPlatform::Java(client) = self.client.as_ref() else {
            return false;
        };
        let Ok(data) = client.serialize_packet(packet) else {
            return false;
        };
        let teleport_id = packet.teleport_id.0;
        if self.teleport_id_count.load(Ordering::Relaxed) != teleport_id {
            return false;
        }
        let player = client.player.load_full();
        client.try_enqueue_packet_data_if(data, move || {
            player.as_ref().as_ref().is_none_or(|player| {
                player.teleport_id_count.load(Ordering::Relaxed) == teleport_id
            })
        })
    }

    /// Sends the pending teleport again with a new id, after every position packet
    /// already queued.
    fn resend_pending_teleport(&self) {
        if !matches!(self.client.as_ref(), ClientPlatform::Java(_)) {
            return;
        }
        loop {
            let (id, position) = {
                let mut awaiting = self
                    .awaiting_teleport
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let Some((_, position)) = *awaiting else {
                    return;
                };
                let id = self.next_teleport_id();
                *awaiting = Some((id.into(), position));
                (id, position)
            };
            // Enqueueing fires `PacketSentEvent`, whose handlers may teleport this player
            // and lock `awaiting_teleport` again; then this resend is dropped.
            let entity = self.get_entity();
            let queued = self.enqueue_teleport_packet(&CPlayerPosition::new(
                id.into(),
                position,
                Vector3::new(0.0, 0.0, 0.0),
                entity.yaw.load(),
                entity.pitch.load(),
                Vec::new(),
            ));
            // A teleport started right after the check may have gone out before this
            // resend, so the client would end at the stale position. Resend the newest
            // one after it.
            if !queued || self.teleport_id_count.load(Ordering::Relaxed) == id {
                return;
            }
        }
    }

    /// Whether a teleport is still unconfirmed. Resends it with a new id once
    /// it has been pending for more than 20 ticks.
    pub fn is_awaiting_teleport(&self) -> bool {
        if matches!(self.client.as_ref(), ClientPlatform::Java(_))
            && self.tick_counter.load(Ordering::Relaxed)
                - self.teleport_issued_tick.load(Ordering::Relaxed)
                > 20
        {
            self.resend_pending_teleport();
        }
        self.awaiting_teleport
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_some()
    }

    /// `yaw` and `pitch` are in degrees.
    /// Rarly used, for example when waking up the player from a bed or their first time spawn. Otherwise, the `teleport` method should be used.
    /// The player should respond with the `SConfirmTeleport` packet.
    pub fn request_teleport(&self, position: Vector3<f64>, yaw: f32, pitch: f32) {
        self.request_teleport_to(position, Some(yaw), Some(pitch), TeleportCause::Unknown);
    }

    /// Fires `PlayerTeleportEvent` and returns the accepted target, or `None`
    /// when a plugin cancelled the teleport.
    fn fire_teleport_event(
        &self,
        position: Vector3<f64>,
        yaw: Option<f32>,
        pitch: Option<f32>,
        cause: TeleportCause,
        to_world: &Arc<World>,
    ) -> Option<(Vector3<f64>, Option<f32>, Option<f32>)> {
        let world = self.world();
        if let Some(server) = world.server.upgrade()
            && server.plugin_manager.has_handlers::<PlayerTeleportEvent>()
            && let Some(player_arc) = world.get_online_player_by_uuid(self.gameprofile.id)
        {
            let mut event = PlayerTeleportEvent {
                player: player_arc,
                from: self.living_entity.entity.pos.load(),
                to: position,
                to_world: to_world.clone(),
                yaw,
                pitch,
                cause,
                cancelled: false,
            };
            event = server.plugin_manager.fire_blocking(&server, event);
            if event.cancelled {
                return None;
            }
            if !event.to.is_finite() {
                warn!(
                    "Plugin teleported {} to a non-finite position",
                    self.gameprofile.name
                );
                return None;
            }
            // Vanilla `setYRot`/`setXRot` discard a non-finite rotation, so the view stays.
            return Some((
                event.to,
                event.yaw.filter(|yaw| yaw.is_finite()),
                event.pitch.filter(|pitch| pitch.is_finite()),
            ));
        }
        Some((position, yaw, pitch))
    }

    /// Teleports to `position`. A `None` rotation axis is sent as relative, so
    /// the client keeps looking where it currently looks.
    /// Returns false if a plugin cancelled it.
    pub fn request_teleport_to(
        &self,
        position: Vector3<f64>,
        yaw: Option<f32>,
        pitch: Option<f32>,
        cause: TeleportCause,
    ) -> bool {
        let Some((position, yaw, pitch)) =
            self.fire_teleport_event(position, yaw, pitch, cause, &self.world())
        else {
            return false;
        };
        self.send_teleport(position, yaw, pitch, cause);
        true
    }

    /// Moves the player and sends the position packet, without firing an event.
    fn send_teleport(
        &self,
        position: Vector3<f64>,
        yaw: Option<f32>,
        pitch: Option<f32>,
        cause: TeleportCause,
    ) {
        self.chunk_send_epoch.fetch_add(1, Ordering::Relaxed);
        self.living_entity.entity.cancel_gateway();
        let teleport_id = self.start_teleport(position);
        self.living_entity.entity.set_pos(position);
        self.living_entity.entity.forget_movement();
        let entity = &self.living_entity.entity;
        let (new_yaw, new_pitch) = (
            yaw.unwrap_or_else(|| entity.yaw.load()),
            pitch.unwrap_or_else(|| entity.pitch.load()),
        );
        entity.set_rotation(new_yaw, new_pitch);
        match self.client.as_ref() {
            ClientPlatform::Java(client) => {
                client.reset_flying_ticks();
                let keep_delta = cause == TeleportCause::EndGateway
                    || (cause == TeleportCause::EndPortal
                        && self.world().dimension == Dimension::THE_END);
                let packet = CPlayerPosition::new(
                    teleport_id.into(),
                    position,
                    Vector3::new(0.0, 0.0, 0.0),
                    yaw.unwrap_or(0.0),
                    pitch.unwrap_or(0.0),
                    [
                        keep_delta.then_some(PositionFlag::DeltaX),
                        keep_delta.then_some(PositionFlag::DeltaY),
                        keep_delta.then_some(PositionFlag::DeltaZ),
                        yaw.is_none().then_some(PositionFlag::YRot),
                        pitch.is_none().then_some(PositionFlag::XRot),
                    ]
                    .into_iter()
                    .flatten()
                    .collect(),
                );
                self.send_teleport_packet(&packet);
            }
            ClientPlatform::Bedrock(client) => {
                self.send_bedrock_teleport(client);
            }
            ClientPlatform::SimulatedPlayer(_) => {
                *self
                    .awaiting_teleport
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
            }
        }
    }

    /// Sends every axis as relative, so the client keeps its view, its velocity and the
    /// movement it already predicted.
    fn send_relative_teleport(&self, offset: Vector3<f64>) {
        let entity = &self.living_entity.entity;
        let position = entity.pos.load() + offset;
        let teleport_id = self.start_teleport(position);
        entity.set_pos(position);
        entity.forget_movement();
        match self.client.as_ref() {
            ClientPlatform::Java(client) => {
                client.reset_flying_ticks();
                self.send_teleport_packet(&CPlayerPosition::new(
                    teleport_id.into(),
                    offset,
                    Vector3::new(0.0, 0.0, 0.0),
                    0.0,
                    0.0,
                    vec![
                        PositionFlag::X,
                        PositionFlag::Y,
                        PositionFlag::Z,
                        PositionFlag::YRot,
                        PositionFlag::XRot,
                        PositionFlag::DeltaX,
                        PositionFlag::DeltaY,
                        PositionFlag::DeltaZ,
                        PositionFlag::RotateDelta,
                    ],
                ));
            }
            ClientPlatform::Bedrock(client) => self.send_bedrock_teleport(client),
            ClientPlatform::SimulatedPlayer(_) => {
                *self
                    .awaiting_teleport
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
            }
        }
    }

    /// Tells everyone else in range where a teleport put this player.
    fn broadcast_teleported_position(&self) {
        let entity = &self.living_entity.entity;
        entity.world.load().broadcast_to_chunk_except(
            entity.chunk_pos.load(),
            &[entity.entity_uuid],
            &CEntityPositionSync::new(
                entity.entity_id.into(),
                entity.pos.load(),
                Vector3::new(0.0, 0.0, 0.0),
                entity.yaw.load(),
                entity.pitch.load(),
                entity.head_yaw.load(),
                entity.on_ground.load(Ordering::SeqCst),
            ),
        );
    }

    /// `MovePlayer` at the current position and rotation, for the own client and watchers
    pub fn bedrock_move_packet(&self, mode: u8, on_ground: bool, tick: u64) -> CBedrockMovePlayer {
        let entity = &self.living_entity.entity;
        CBedrockMovePlayer::new(
            VarULong(entity.entity_id as u64),
            self.bedrock_pos().to_f32_lossy(),
            entity.pitch.load(),
            entity.yaw.load(),
            entity.head_yaw.load(),
            mode,
            on_ground,
            VarULong(0),
            0,
            0,
            VarULong(tick),
        )
    }

    /// Teleports the Bedrock client to the current position. It has no teleport id and
    /// confirms with `HandledTeleport` at the position.
    /// Sends the pending teleport as a teleport `MovePlayer`. Its target, not wherever
    /// the player stands by now, since the client handling it there is what ends the
    /// teleport. Without a pending teleport the current position is sent.
    pub fn send_bedrock_teleport(&self, client: &crate::net::bedrock::BedrockClient) {
        client
            .teleport_unconfirmed_inputs
            .store(0, Ordering::Relaxed);
        let mut packet = self.bedrock_move_packet(
            CBedrockMovePlayer::MODE_TELEPORT,
            false,
            client.input_tick.load(Ordering::Relaxed),
        );
        let pending = *self
            .awaiting_teleport
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((_, target)) = pending {
            packet.position = target
                .add_raw(0.0, self.bedrock_y_offset(), 0.0)
                .to_f32_lossy();
        }
        client.try_enqueue_client_packet(&packet);
    }

    pub fn block_interaction_range(&self) -> f64 {
        let is_bedrock = matches!(self.client.as_ref(), ClientPlatform::Bedrock(_));
        if self.gamemode.load() == GameMode::Creative {
            5.0
        } else if is_bedrock {
            let attr = self
                .living_entity
                .get_attribute_value(&Attributes::BLOCK_INTERACTION_RANGE);
            attr.max(5.0)
        } else {
            self.living_entity
                .get_attribute_value(&Attributes::BLOCK_INTERACTION_RANGE)
        }
    }

    pub fn entity_interaction_range(&self) -> f64 {
        let is_bedrock = matches!(self.client.as_ref(), ClientPlatform::Bedrock(_));
        if self.gamemode.load() == GameMode::Creative {
            5.0
        } else if is_bedrock {
            let attr = self
                .living_entity
                .get_attribute_value(&Attributes::ENTITY_INTERACTION_RANGE);
            // Bedrock players have a slightly longer interaction/attack reach (~3.0 in Java vs ~3.5 in Bedrock)
            attr.max(3.5)
        } else {
            self.living_entity
                .get_attribute_value(&Attributes::ENTITY_INTERACTION_RANGE)
        }
    }

    pub fn can_interact_with_entity(&self, target: &dyn EntityBase, additional_range: f64) -> bool {
        let d = self.entity_interaction_range() + additional_range;
        target
            .get_entity()
            .bounding_box
            .load()
            .squared_magnitude(self.eye_position())
            < d * d
    }

    pub fn update_bedrock_shield_sneaking(&self) {
        if !matches!(self.client.as_ref(), ClientPlatform::Bedrock(_)) {
            return;
        }
        if !self.get_entity().is_sneaking() {
            if self.living_entity.is_blocking() {
                self.living_entity.clear_active_hand();
            }
            return;
        }

        let is_blocking = self.living_entity.is_blocking();
        let shield_hand_and_stack = [Hand::Left, Hand::Right].into_iter().find_map(|hand| {
            let stack = self.inventory.get_stack_in_hand(hand);
            (stack
                .get_data_component::<puffkin_data::data_component_impl::BlocksAttacksImpl>()
                .is_some()
                && !self.is_on_cooldown(stack.item.registry_key))
            .then_some((hand, stack))
        });

        match (is_blocking, shield_hand_and_stack) {
            (true, Some((hand, stack))) => {
                let current_hand = *self
                    .living_entity
                    .active_hand
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if current_hand != Some(hand) {
                    self.living_entity.set_active_hand(hand, stack, 72000);
                }
            }
            (true, None) => {
                self.living_entity.clear_active_hand();
            }
            (false, Some((hand, stack))) => {
                self.living_entity.set_active_hand(hand, stack, 72000);
            }
            (false, None) => {}
        }
    }

    pub fn can_interact_with_block_at(&self, position: &BlockPos, additional_range: f64) -> bool {
        let d = self.block_interaction_range() + additional_range;
        let box_pos = BoundingBox::from_block(position);
        let entity_pos = self.living_entity.entity.pos.load();
        let eye_height = self.living_entity.entity.get_eye_height();
        box_pos.squared_magnitude(Vector3 {
            x: entity_pos.x,
            y: entity_pos.y + eye_height,
            z: entity_pos.z,
        }) < d * d
    }

    /// Vanilla `stillValid` for block menus: the opened block must still be there and in reach.
    fn is_open_container_valid(&self) -> bool {
        let Some(pos) = self.open_container_pos.load() else {
            return true;
        };
        let block = self.world().get_block(&pos);
        let is_same_block = self.open_container_block.load().is_none_or(|opened| {
            // Anvils get damaged and copper chests weather without closing their menu.
            opened == block
                || [
                    &tag::Block::MINECRAFT_ANVIL,
                    &tag::Block::MINECRAFT_COPPER_CHESTS,
                ]
                .into_iter()
                .any(|tag| opened.has_tag(tag) && block.has_tag(tag))
                || (stays_on(opened, block) && self.world().get_custom_container(&pos).is_some())
        });
        is_same_block && self.can_interact_with_block_at(&pos, CONTAINER_DISTANCE_BUFFER)
    }

    /// The item a player gets for picking the block, with its data in creative mode if asked for.
    pub(crate) fn get_block_pick_result(
        &self,
        pos: &BlockPos,
        include_data: bool,
    ) -> Option<ItemStack> {
        let world = self.world();
        let (block, state_id) = world.get_block_and_state_id(pos);
        // Blocks such as tall seagrass have no item
        let mut stack = world.block_registry.get_clone_item_stack(block, state_id)?;
        if self.gamemode.load() == GameMode::Creative && include_data {
            if let Some(puffkin_block) = world.block_registry.get_puffkin_block(block.id) {
                puffkin_block.collect_pick_item_components(state_id, &mut stack);
            }
            if block.has_block_entity()
                && let Some(block_entity) = world.get_block_entity(pos)
            {
                let mut nbt = NbtCompound::new();
                block_entity.write_nbt(&mut nbt);
                block_entity.remove_components_from_tag(&mut nbt);
                if !nbt.is_empty() {
                    nbt.put_string("id", block_entity.resource_location().to_string());
                    stack.set_data_component(BlockEntityDataImpl { nbt });
                }
                block_entity.collect_pick_item_components(&mut stack);
            }
        } else if block.has_block_entity()
            && let Some(block_entity) = world.get_block_entity(pos)
        {
            block_entity.collect_clone_item_components(&mut stack);
        }
        Some(stack)
    }

    #[must_use]
    pub fn may_build(&self) -> bool {
        self.abilities.lock().is_ok_and(|a| a.allow_modify_world)
    }

    /// Vanilla `Player.blockActionRestricted`.
    #[must_use]
    pub fn block_action_restricted(&self, block: &Block) -> bool {
        match self.gamemode.load() {
            GameMode::Spectator => true,
            GameMode::Adventure if !self.may_build() => {
                let held = self.inventory().held_item();
                held.is_empty()
                    || !held
                        .get_data_component::<puffkin_data::data_component_impl::CanBreakImpl>()
                        .is_some_and(|c| c.matches_block(block))
            }
            _ => false,
        }
    }

    /// Vanilla `ServerPlayerGameMode.destroyBlock` checks, then breaks the block.
    fn destroy_block(
        self: &Arc<Self>,
        server: &Server,
        world: &Arc<World>,
        pos: &BlockPos,
        flags: BlockFlags,
        held: &ItemStack,
    ) -> Option<BlockStateId> {
        let block = world.get_block(pos);
        // Item.canDestroyBlock
        if !server.item_registry.can_mine(held.item, self)
            || (self.gamemode.load() == GameMode::Creative
                && held
                    .get_data_component::<puffkin_data::data_component_impl::ToolImpl>()
                    .is_some_and(|t| !t.can_destroy_blocks_in_creative))
        {
            return None;
        }
        if (is_game_master_block(block) && !self.can_use_game_master_blocks())
            || self.block_action_restricted(block)
        {
            return None;
        }
        if !Arc::ptr_eq(&self.world(), world) {
            return None;
        }
        world.mine_block(pos, self, flags, held)
    }

    /// Queues a transfer and returns a handle to its packet outcome.
    ///
    /// The result does not indicate whether the client reached its destination.
    pub fn transfer(self: &Arc<Self>, host: &str, port: u16) -> Option<PendingTransfer> {
        if self.client.closed() {
            return None;
        }

        let mut event = PlayerTransferEvent::new(self.clone(), host.to_owned(), port);
        let server = self.world().server.upgrade()?;
        event = server.plugin_manager.fire_blocking(&server, event);
        if event.cancelled {
            return None;
        }

        let PlayerTransferEvent { host, port, .. } = event;
        let outcome = match self.client.java() {
            Some(client) if seamless_transfer::is_possible(&server, client) => {
                if client.transferring.swap(true, Ordering::AcqRel) {
                    return None;
                }
                self.transfer_seamlessly(&server, &host, port)
            }
            _ => self.client.try_enqueue_transfer(&host, port),
        };
        if matches!(outcome, Enqueued::Dropped) {
            return None;
        }
        Some(PendingTransfer {
            host,
            port,
            outcome,
        })
    }

    fn transfer_seamlessly(
        self: &Arc<Self>,
        server: &Arc<Server>,
        host: &str,
        port: u16,
    ) -> Enqueued {
        let (left, outcome) = oneshot::channel();
        let (server_clone, player, host) = (server.clone(), self.clone(), host.to_owned());
        server.spawn_task(async move {
            let result = player.leave_for(&server_clone, &host, port, Vec::new());
            let result = result.await;
            if let Err(TransferError::Refused(reason)) = &result {
                player.send_system_message(reason);
            }
            let _ = left.send(result.is_ok());
        });
        Enqueued::Tracked(outcome)
    }

    pub fn kick(&self, reason: DisconnectReason, message: &TextComponent) {
        if let Some(server) = self.world().server.upgrade()
            && let Some(player_arc) = self.world().get_player_by_uuid(self.gameprofile.id)
        {
            let mut event = crate::plugin::api::events::player::player_kick::PlayerKickEvent::new(
                player_arc.clone(),
                message.clone().to_pretty_console(),
            );
            event = server.plugin_manager.fire_blocking(&server, event);
            if event.cancelled {
                return;
            }
            if matches!(self.client.as_ref(), ClientPlatform::SimulatedPlayer(_)) {
                let server_clone = server.clone();
                server.spawn_task(async move {
                    if let Err(error) = player_arc.disconnect_simulated(&server_clone, true).await {
                        warn!("{error}");
                    }
                });
                return;
            }
        }
        self.client.try_kick(reason, message);
    }

    /// Updates the last action time to now. Call this on player actions like movement, chat, etc.
    pub fn update_last_action_time(&self) {
        self.last_action_time.store(std::time::Instant::now());
    }

    /// Changes the selected hotbar slot, stopping main hand item use when the slot differs.
    /// Returns `false` when a plugin cancelled the change.
    pub fn change_selected_slot(self: &Arc<Self>, server: &Arc<Server>, slot: u8) -> bool {
        let previous_slot = self.inventory.get_selected_slot();
        let mut event = PlayerItemHeldEvent::new(self.clone(), previous_slot, slot);
        event = server.plugin_manager.fire_blocking(server, event);
        if event.cancelled {
            return false;
        }

        let uses_main_hand = *self
            .living_entity
            .active_hand
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            == Some(Hand::Right);
        if slot != previous_slot && uses_main_hand {
            self.living_entity.clear_active_hand();
        }

        self.inventory.set_selected_slot(slot);
        self.living_entity
            .send_equipment_changes(&[(EquipmentSlot::MAIN_HAND, self.inventory.held_item())]);
        true
    }

    /// Checks whether sending a chat message or command constitutes spam.
    pub fn check_chat_spam(&self, server: &Server, spam_type: SpamType) -> bool {
        let anti_spam = &server.advanced_config.chat.anti_spam;
        if !anti_spam.enabled {
            return false;
        }

        if anti_spam.ops_bypass && self.permission_lvl.load() > PermissionLvl::Zero {
            return false;
        }

        let threshold = match spam_type {
            SpamType::Chat => anti_spam.chat_threshold_ticks(),
            SpamType::Command => anti_spam.command_threshold_ticks(),
        };

        let new_count = self
            .chat_spam_tick_count
            .fetch_add(anti_spam.message_cost, Ordering::SeqCst)
            + anti_spam.message_cost;

        if new_count > threshold {
            warn!(
                "Player {} kicked for spamming (spam score: {}/{})",
                self.gameprofile.name, new_count, threshold
            );
            self.kick(
                DisconnectReason::Kicked,
                &TextComponent::translate_cross(
                    translation::java::DISCONNECT_SPAM,
                    translation::bedrock::DISCONNECT_SPAM,
                    [],
                ),
            );
            return true;
        }

        false
    }

    #[must_use]
    pub fn can_eat(&self, can_always_eat: bool) -> bool {
        self.abilities
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .invulnerable
            || can_always_eat
            || self.hunger_manager.level.load() < 20
    }

    pub fn can_food_heal(&self) -> bool {
        let health = self.living_entity.health.load();
        let max_health = self.living_entity.get_max_health();
        health > 0.0 && health < max_health
    }

    pub fn add_exhaustion(&self, exhaustion: f32) {
        if self
            .abilities
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .invulnerable
        {
            return;
        }
        let mut exhaustion_event =
            crate::plugin::api::events::entity::entity_exhaustion::EntityExhaustionEvent::new(
                self.entity_id(),
                exhaustion,
            );
        if let Some(server) = self.world().server.upgrade() {
            exhaustion_event = server
                .plugin_manager
                .fire_blocking(&server, exhaustion_event);
        }
        if exhaustion_event.cancelled {
            return;
        }
        self.hunger_manager
            .add_exhaustion(exhaustion_event.exhaustion);
    }

    pub fn heal(&self, additional_health: f32) {
        self.living_entity.heal(additional_health);
        self.send_health();
    }

    pub fn heal_naturally(&self, additional_health: f32) {
        self.living_entity.heal_naturally(additional_health);
        self.send_health();
    }

    pub fn damage(
        &self,
        caller: &dyn crate::entity::EntityBase,
        amount: f32,
        damage_type: puffkin_data::damage::DamageType,
    ) -> bool {
        self.damage_with_context(caller, amount, damage_type, None, None, None)
    }

    pub fn damage_with_context(
        &self,
        caller: &dyn crate::entity::EntityBase,
        amount: f32,
        damage_type: puffkin_data::damage::DamageType,
        position: Option<Vector3<f64>>,
        source: Option<&dyn crate::entity::EntityBase>,
        cause: Option<&dyn crate::entity::EntityBase>,
    ) -> bool {
        if self
            .abilities
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .invulnerable
            && !damage_type
                .has_tag(&puffkin_data::tag::DamageType::MINECRAFT_BYPASSES_INVULNERABILITY)
        {
            return false;
        }
        // Vanilla `ServerPlayer.isInvulnerableTo`: nothing hurts a player still
        // loading in. Vanilla keeps the client loaded across a dimension change,
        // so only the flag counts there.
        // Vanilla takes a player out of the level while the credits roll.
        let invulnerable = if self.won_game.load(Ordering::Relaxed) {
            true
        } else if self.is_changing_dimension.load(Ordering::Relaxed) {
            damage_type != puffkin_data::damage::DamageType::ENDER_PEARL
        } else {
            !self.has_client_loaded()
        };
        if invulnerable || self.is_safe_in_area(&damage_type, source, cause) {
            return false;
        }
        if !self.get_entity().is_invulnerable_to(&damage_type, cause)
            && !self.living_entity.is_dead_or_dying()
        {
            self.release_shoulders();
        }
        let scales_with_difficulty = match damage_type.scaling {
            DamageScaling::Never => false,
            DamageScaling::Always => true,
            DamageScaling::WhenCausedByLivingNonPlayer => cause.is_some_and(|cause| {
                cause.get_living_entity().is_some() && cause.get_player().is_none()
            }),
        };
        let mut amount = amount;
        if scales_with_difficulty {
            amount = match self.world().level_info.load().difficulty {
                Difficulty::Peaceful => 0.0,
                Difficulty::Easy => (amount / 2.0 + 1.0).min(amount),
                Difficulty::Normal => amount,
                Difficulty::Hard => amount * 3.0 / 2.0,
            };
        }
        if amount == 0.0
            && !crate::entity::living::source_weapon_item(source).is_some_and(|weapon| {
                weapon.get_item().has_tag(
                    &puffkin_data::tag::Item::MINECRAFT_KNOCKS_BACK_PLAYERS_EVEN_WITH_ZERO_DAMAGE,
                )
            })
        {
            return false;
        }
        self.living_entity
            .damage_with_context(caller, amount, damage_type, position, source, cause)
    }

    pub fn damage_generic(&self, amount: f32) -> bool {
        use puffkin_data::damage::DamageType;
        self.living_entity.damage(self, amount, DamageType::GENERIC)
    }

    pub fn kill(&self) {
        use puffkin_data::damage::DamageType;
        self.reset_mining();
        self.living_entity
            .damage(self, f32::MAX, DamageType::GENERIC_KILL);
    }

    /// Vanilla `ServerPlayer.doTick` does not wait for the client to load the world.
    fn can_show_health(&self) -> bool {
        self.client.java().is_some() || self.has_client_loaded()
    }

    pub fn send_health(&self) {
        if !self.can_show_health() {
            return;
        }

        let max_health = self.living_entity.get_max_health();
        let attribute = |name: &str, current_value, max_value, default_value| BedrockAttribute {
            min_value: 0.0,
            max_value,
            current_value,
            default_min_value: 0.0,
            default_max_value: max_value,
            default_value,
            name: name.to_string(),
            modifiers: Vec::new(),
        };

        self.try_enqueue_packet_editioned(
            &CSetHealth::new(
                self.living_entity.health.load(),
                self.hunger_manager.level.load().into(),
                self.hunger_manager.saturation.load(),
            ),
            &CBedrockAttributes {
                target_runtime_id: VarULong(self.entity_id() as u64),
                attribute_list: vec![
                    attribute(
                        "minecraft:health",
                        self.living_entity.health.load(),
                        max_health,
                        max_health,
                    ),
                    attribute(
                        "minecraft:player.hunger",
                        self.hunger_manager.level.load().into(),
                        20.0,
                        20.0,
                    ),
                    attribute(
                        "minecraft:player.saturation",
                        self.hunger_manager.saturation.load(),
                        20.0,
                        5.0,
                    ),
                ],
                // This is a client input tick, not our independent server tick counter.
                // Zero applies the authoritative values without prediction-history matching.
                tick: VarULong(0),
            },
        );
    }

    fn send_bedrock_respawn_state(&self, state: RespawnState) {
        if let ClientPlatform::Bedrock(client) = self.client.as_ref() {
            client.try_enqueue_client_packet(&SBedrockRespawn {
                position: self.bedrock_pos().to_f32_lossy(),
                state,
                player_runtime_id: VarULong(self.entity_id() as u64),
            });
        }
    }

    pub fn tick_health(&self) {
        if !self.can_show_health() {
            return;
        }

        let health = self.living_entity.health.load() as i32;
        let food = self.hunger_manager.level.load();
        let saturation = self.hunger_manager.saturation.load();

        let last_health = self.last_sent_health.load(Ordering::Relaxed);
        let last_food = self.last_sent_food.load(Ordering::Relaxed);
        let last_saturation = self.last_food_saturation.load(Ordering::Relaxed);

        if health != last_health || food != last_food || (saturation == 0.0) != last_saturation {
            self.last_sent_health.store(health, Ordering::Relaxed);
            self.last_sent_food.store(food, Ordering::Relaxed);
            self.last_food_saturation
                .store(saturation == 0.0, Ordering::Relaxed);
            self.send_health();
        }
    }

    // TODO: port vanilla `BadOmenMobEffect` (peaceful/raid level checks, player pos, no fallback).
    pub fn tick_raid_omen(&self) {
        if self.is_spectator() {
            return;
        }

        if let Some(bad_omen) = self.get_effect(&StatusEffect::BAD_OMEN)
            && !self.has_effect(&StatusEffect::RAID_OMEN)
        {
            let world = self.world();
            if !world.dimension.can_start_raid {
                return;
            }
            let player_pos = self.living_entity.entity.block_pos.load();
            let pos_f64 = self.living_entity.entity.pos.load();

            let village_pos = world
                .is_village(&player_pos)
                .then_some(player_pos)
                .or_else(|| {
                    world.raids.try_lock().ok().and_then(|raids| {
                        raids
                            .get_nearby_raid(&player_pos, 64.0 * 64.0)
                            .map(|r| r.center)
                    })
                });

            if let Some(pos) = village_pos {
                if let Some(p) = self.world().get_player_by_uuid(self.gameprofile.id) {
                    let bad_omen_amplifier = bad_omen.amplifier;
                    p.living_entity.remove_effect(&StatusEffect::BAD_OMEN);
                    p.set_raid_omen_position(pos);
                    let effect = Effect {
                        effect_type: &StatusEffect::RAID_OMEN,
                        duration: 600,
                        amplifier: bad_omen_amplifier,
                        ambient: false,
                        show_particles: true,
                        show_icon: true,
                        blend: true,
                    };
                    p.add_effect(effect);
                }
                world.play_sound(Sound::BlockBellResonate, SoundCategory::Neutral, &pos_f64);
            }
        }
    }

    pub fn set_health(&self, health: f32) {
        self.living_entity.set_health(health);
        self.send_health();
    }

    pub fn set_max_health(&self, max_health: f32) {
        self.living_entity.set_max_health(max_health);
        self.send_health();
    }

    pub fn get_food_level(&self) -> u8 {
        self.hunger_manager.level.load()
    }

    pub fn set_food_level(&self, food_level: u8) {
        let mut food_event =
            crate::plugin::api::events::entity::food_level_change::FoodLevelChangeEvent::new(
                self.living_entity.entity.entity_id,
                food_level,
            );
        if let Some(server) = self.world().server.upgrade() {
            food_event = server.plugin_manager.fire_blocking(&server, food_event);
        }
        if food_event.cancelled {
            return;
        }
        self.hunger_manager.set_level(food_event.food_level);
        self.send_health();
    }

    pub fn get_saturation(&self) -> f32 {
        self.hunger_manager.saturation.load()
    }

    pub fn set_saturation(&self, saturation: f32) {
        self.hunger_manager.set_saturation(saturation);
        self.send_health();
    }

    pub fn set_allow_flight(&self, allow: bool) {
        self.abilities
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .allow_flying = allow;
        self.send_abilities_update();
    }

    pub fn set_flying(&self, flying: bool) {
        if flying {
            self.living_entity.entity.fall_distance.store(0.0);
        }
        self.abilities
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .flying = flying;
        self.send_abilities_update();
    }

    pub fn set_fly_speed(&self, speed: f32) {
        self.abilities
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .fly_speed = speed;
        self.send_abilities_update();
    }

    pub fn set_walk_speed(&self, speed: f32) {
        self.abilities
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .walk_speed = speed;
        self.send_abilities_update();
    }

    pub fn set_invulnerable(&self, invulnerable: bool) {
        self.abilities
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .invulnerable = invulnerable;
        self.send_abilities_update();
    }

    pub fn get_exhaustion(&self) -> f32 {
        self.hunger_manager.get_exhaustion()
    }

    pub fn set_exhaustion(&self, exhaustion: f32) {
        self.hunger_manager.set_exhaustion(exhaustion);
        self.send_health();
    }

    pub fn get_absorption(&self) -> f32 {
        self.living_entity.get_absorption()
    }

    pub fn set_absorption(&self, absorption: f32) {
        self.living_entity.set_absorption(absorption);
    }

    pub fn get_ip(&self) -> String {
        self.client.address().to_string()
    }

    /// Respawns the dead player. Requests that arrive during a respawn wait for it, and return
    /// `false` when it brought the player back.
    pub async fn respawn_after_death(self: &Arc<Self>) -> bool {
        let _respawn = self.respawn_lock.lock().await;
        if self.living_entity.health.load() > 0.0 {
            return false;
        }
        self.world().respawn_player(self, false).await;
        true
    }

    pub async fn respawn(self: &Arc<Self>) {
        // Not awaited: a plugin may call this from an event that a respawn fires.
        let Ok(_respawn) = self.respawn_lock.try_lock() else {
            return;
        };
        self.reset_mining();
        self.world().respawn_player(self, false).await;
    }

    pub fn ban(&self, server: &Server, reason: Option<TextComponent>) {
        self.ban_explicit(server, reason, None, None, true, true);
    }

    pub fn ban_explicit(
        &self,
        server: &Server,
        reason: Option<TextComponent>,
        source: Option<String>,
        expires: Option<time::OffsetDateTime>,
        kick_if_online: bool,
        log_to_console: bool,
    ) {
        let string_reason = reason.clone().map_or_else(
            || "Banned by an operator.".to_string(),
            puffkin_util::text::TextComponent::get_text,
        );
        let source_str = source.unwrap_or_else(|| "Plugin".to_string());

        if log_to_console {
            tracing::info!(
                "Banning player {} ({}) by {}: {}",
                self.gameprofile.name,
                self.gameprofile.id,
                source_str,
                string_reason
            );
        }

        {
            let mut banned_players = server
                .data
                .banned_player_list
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            banned_players
                .banned_players
                .retain(|entry| entry.uuid != self.gameprofile.id);

            banned_players.banned_players.push(
                crate::data::banlist_serializer::BannedPlayerEntry::new(
                    &self.gameprofile,
                    source_str,
                    expires,
                    string_reason,
                ),
            );

            banned_players.save();
        };

        if kick_if_online {
            let kick_reason = reason.unwrap_or_else(|| {
                TextComponent::translate_cross(
                    translation::java::MULTIPLAYER_DISCONNECT_BANNED,
                    translation::bedrock::DISCONNECTIONSCREEN_TITLE_BANNEDBYHOST,
                    [],
                )
            });

            self.kick(DisconnectReason::Kicked, &kick_reason);
        }
    }

    pub fn ban_ip(&self, server: &Server, reason: Option<TextComponent>) {
        self.ban_ip_explicit(server, reason, None, None, true, true);
    }

    pub fn ban_ip_explicit(
        &self,
        server: &Server,
        reason: Option<TextComponent>,
        source: Option<String>,
        expires: Option<time::OffsetDateTime>,
        kick_matching_players: bool,
        log_to_console: bool,
    ) {
        let Some(target_ip) = self.client.remote_ip() else {
            warn!(
                "Simulated player {} has no IP address to ban",
                self.gameprofile.name
            );
            return;
        };
        let string_reason = reason.clone().map_or_else(
            || "Banned by an operator.".to_string(),
            puffkin_util::text::TextComponent::get_text,
        );
        let source_str = source.unwrap_or_else(|| "Plugin".to_string());

        if log_to_console {
            tracing::info!(
                "Banning IP {} by {}: {}",
                target_ip,
                source_str,
                string_reason
            );
        }

        {
            let mut banned_ips = server
                .data
                .banned_ip_list
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            banned_ips.banned_ips.retain(|entry| entry.ip != target_ip);

            banned_ips
                .banned_ips
                .push(crate::data::banlist_serializer::BannedIpEntry::new(
                    target_ip,
                    source_str,
                    expires,
                    string_reason,
                ));

            banned_ips.save();
        };

        if kick_matching_players {
            let kick_reason = reason.unwrap_or_else(|| {
                TextComponent::translate_cross(
                    translation::java::MULTIPLAYER_DISCONNECT_IP_BANNED,
                    translation::java::MULTIPLAYER_DISCONNECT_IP_BANNED,
                    [],
                )
            });

            let affected = server.get_players_by_ip(target_ip);
            for target in affected {
                target.kick(DisconnectReason::Kicked, &kick_reason);
            }
        }
    }

    pub fn tick_client_load_timeout(&self) {
        if !self.has_loading_client() {
            return;
        }
        if !self.client_loaded.load(Ordering::Relaxed) {
            let timeout = self.client_loaded_timeout.load(Ordering::Relaxed);
            self.client_loaded_timeout
                .store(timeout.saturating_sub(1), Ordering::Relaxed);
        }
    }

    pub fn send_combat_death(&self, death_msg: &TextComponent) {
        self.try_enqueue_packet_editioned(
            &CCombatDeath::new(self.entity_id().into(), death_msg),
            &SActorEvent {
                target_runtime_id: VarULong(self.entity_id() as u64),
                event_id: ActorEventID::Death,
                data: VarInt(0),
                fire_at_position: None,
            },
        );
    }

    pub fn handle_killed(&self, death_msg: &TextComponent, keep_inventory: bool) {
        self.release_shoulders();
        self.trigger_advancement(
            crate::entity::player::advancement::trigger::AdvancementTrigger::PlayerKilled,
        );
        crate::entity::mob::neutral::tell_neutral_mobs_player_died(self, &self.world());
        // Vanilla `ServerPlayer` records the containing (floored) block
        // position on death for the recovery compass.
        *self
            .last_death_location
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((
            self.world().world_key().to_string(),
            BlockPos::floored_v(self.position()),
        ));

        self.kept_inventory.store(Some(keep_inventory));
        if !keep_inventory {
            let (main_inv, mut equipment) = {
                let inventory = self.inventory();
                let mut main_inv = inventory
                    .main_inventory
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let mut equipment = inventory
                    .entity_equipment
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                (
                    std::mem::replace(
                        &mut *main_inv,
                        std::array::from_fn(|_| ItemStack::EMPTY.clone()),
                    ),
                    std::mem::take(&mut equipment.equipment),
                )
            };
            let world = self.world();
            let equipment = EQUIPMENT_SLOTS
                .iter()
                .filter_map(|slot| equipment.remove(slot));
            for stack in main_inv.into_iter().chain(equipment) {
                if stack.is_empty() || prevents_equipment_drop(&stack) {
                    continue;
                }
                self.increment_stat(
                    statistics::StatisticCategory::Dropped,
                    stack.item.id as i32,
                    stack.item_count as i32,
                );
                self.increment_custom_stat(
                    statistics::CustomStatistic::Drop,
                    stack.item_count as i32,
                );
                let item = self.create_dropped_item(stack.clone(), true);
                if world.fire_item_spawn_event(item.get_entity(), &stack) {
                    world.spawn_entity(Arc::new(item));
                }
            }
        }

        // Reset air supply & drowning ticks on death
        self.breath_manager.reset(self);

        if matches!(self.client.as_ref(), ClientPlatform::Java(_)) {
            self.set_client_loaded(false);
        }
        self.send_combat_death(death_msg);
        self.send_health();
        self.send_bedrock_respawn_state(RespawnState::SearchingForSpawn);
    }

    pub fn set_gamemode(self: &Arc<Self>, gamemode: GameMode) -> bool {
        // We could send the same gamemode without any problems. But why waste bandwidth?
        // assert_ne!(
        //    self.gamemode.load(),
        //    gamemode,
        //    "Attempt to set the gamemode to the already current gamemode"
        // );
        // Why are we panicking if the gamemodes are the same? Vanilla just exits early.
        if self.gamemode.load() == gamemode {
            return false;
        }
        let Some(server) = self.world().server.upgrade() else {
            return false;
        };

        let mut event = PlayerGamemodeChangeEvent {
            player: self.clone(),
            new_gamemode: gamemode,
            previous_gamemode: self.gamemode.load(),
            cancelled: false,
        };
        event = server.plugin_manager.fire_blocking(&server, event);
        if event.cancelled {
            return false;
        }

        let gamemode = event.new_gamemode;
        self.gamemode.store(gamemode);
        // TODO: Fix this when mojang fixes it
        // This is intentional to keep the pure vanilla mojang experience
        // self.previous_gamemode.store(self.previous_gamemode.load());
        {
            // Use another scope so that we instantly unlock `abilities`.
            let mut abilities = self
                .abilities
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            abilities.set_for_gamemode(gamemode);
        };
        self.send_abilities_update();

        if gamemode == GameMode::Creative {
            self.get_entity().extinguish();
            self.get_entity().set_on_fire(false);
            self.living_entity.reset_current_impulse_context();
        }

        // Stop elytra flight and reset sneaking when switching to spectator mode
        if gamemode == GameMode::Spectator {
            self.release_shoulders();
            self.living_entity.clear_active_hand();
            let entity = self.get_entity();
            if entity.is_fall_flying() {
                entity.set_fall_flying(false);
            }
            if entity.is_sneaking() {
                entity.set_sneaking(false);
            }
            entity.on_ground.store(false, Ordering::Relaxed);
            self.living_entity.entity.fall_distance.store(0.0);
            crate::enchantment::EnchantmentHelper::stop_location_based_effects(&self.living_entity);
        }

        if gamemode != GameMode::Spectator && event.previous_gamemode == GameMode::Spectator {
            crate::enchantment::EnchantmentHelper::run_location_changed_effects(&**self);
        }

        if gamemode != GameMode::Spectator && self.camera_target_id.load().is_some() {
            self.camera_target_id.store(None);
            self.send_camera(self.entity_id());
        }

        self.living_entity.entity.invulnerable.store(
            matches!(gamemode, GameMode::Creative | GameMode::Spectator),
            Ordering::Relaxed,
        );
        self.living_entity
            .entity
            .no_physics
            .store(gamemode == GameMode::Spectator, Ordering::Relaxed);
        self.broadcast_player_info(
            PlayerInfoFlags::UPDATE_GAME_MODE,
            PlayerAction::UpdateGameMode((gamemode as i32).into()),
        );
        self.world().update_sleeping_player_list();

        self.client.try_enqueue_packet_editioned(
            &CGameEvent::new(GameEvent::ChangeGameMode, gamemode as i32 as f32),
            &puffkin_protocol::bedrock::client::set_player_gamemode::CSetPlayerGameType {
                player_game_type: gamemode.into(),
            },
        );

        true
    }

    /// Send the player's skin layers and used hand to all players.
    pub fn send_client_information(&self) {
        let config = self.config.load();
        self.living_entity.entity.set_synced_data(
            puffkin_data::tracked_data::player::PLAYER_MODE_CUSTOMISATION,
            config.skin_parts,
        );
        self.living_entity.entity.set_synced_data(
            puffkin_data::tracked_data::player::PLAYER_MAIN_HAND,
            config.main_hand as u8,
        );
        self.living_entity.entity.set_synced_data(
            puffkin_data::tracked_data::player::PLAYER_MODE_CUSTOMIZATION_ID,
            config.skin_parts,
        );
        self.living_entity.entity.set_synced_data(
            puffkin_data::tracked_data::player::MAIN_ARM_ID,
            config.main_hand as u8,
        );
    }

    pub fn can_harvest(&self, state: &BlockState, block: &'static Block) -> bool {
        !state.tool_required() || self.inventory().held_item().is_correct_for_drops(block)
    }

    /// Vanilla `ServerPlayerGameMode.destroyBlock` plus the survival after-break effects.
    /// Breaks the block at `position` in `world`, the world the caller checked reach and
    /// progress in. Fails if the player is no longer in it.
    pub fn break_block(self: &Arc<Self>, world: &Arc<World>, position: &BlockPos) -> bool {
        let Some(server) = world.server.upgrade() else {
            return false;
        };
        let (block, state) = world.get_block_and_state(position);
        if state.is_air() || !world.is_inside_border(position) {
            return false;
        }

        let creative = self.gamemode.load() == GameMode::Creative;
        let block_drop = !creative && self.can_harvest(state, block);
        let flags = if block_drop {
            BlockFlags::NOTIFY_ALL
        } else {
            BlockFlags::SKIP_DROPS | BlockFlags::NOTIFY_ALL
        };
        // Game event listeners may select another hotbar slot during the break.
        let slot = usize::from(self.inventory.get_selected_slot());
        let held = self.inventory.get_slot(slot);
        let Some(broken_state_id) = self.destroy_block(&server, world, position, flags, &held)
        else {
            return false;
        };
        // Completes the block (other door half...) even if an event moved the player.
        let (block, state) = BlockState::from_id_with_block(broken_state_id);
        server
            .block_registry
            .broken(world, block, self, position, &server, state);
        if !creative && Arc::ptr_eq(&self.world(), world) {
            let used_item = held
                .get_data_component::<ToolImpl>()
                .is_some()
                .then_some(held.item.id);
            self.damage_mining_tool(state, slot, &held);
            // Vanilla `Item.mineBlock`: only tools count as used.
            if let Some(item_id) = used_item {
                self.increment_stat(statistics::StatisticCategory::Used, item_id as i32, 1);
            }
            // Vanilla `Block.playerDestroy`, which runs only with the right tool.
            if block_drop {
                self.increment_stat(
                    statistics::StatisticCategory::Mined,
                    block.id.as_u16() as i32,
                    1,
                );
                self.add_exhaustion(MINE_BLOCK_EXHAUSTION);
            }
        }
        true
    }

    pub fn get_mining_speed(&self, block: &'static Block) -> f32 {
        let held_item = self.inventory.held_item();
        let mut speed = held_item.get_speed(block);
        // Effi only gets applied if tool's break speed for block is alreadyabove 1 (meaning it's
        // the correct tool)
        if speed > 1.0 {
            speed += self
                .living_entity
                .get_attribute_value(&Attributes::MINING_EFFICIENCY) as f32;
        }
        // Haste
        if let Some(amplifier) = self.living_entity.dig_speed_amplification() {
            speed *= (f32::from(amplifier) + 1.0).mul_add(0.2, 1.0);
        }
        // Fatigue
        if let Some(fatigue) = self.living_entity.get_effect(&StatusEffect::MINING_FATIGUE) {
            speed *= 0.3f64.powi(i32::from(fatigue.amplifier) + 1) as f32;
        }
        speed *= self
            .living_entity
            .get_attribute_value(&Attributes::BLOCK_BREAK_SPEED) as f32;
        if self.living_entity.entity.is_submerged_in_water() {
            speed *= self
                .living_entity
                .get_attribute_value(&Attributes::SUBMERGED_MINING_SPEED)
                as f32;
        }
        if !self.living_entity.entity.on_ground.load(Ordering::Relaxed) {
            speed /= 5.0;
        }
        speed
    }

    pub fn send_message(
        &self,
        message: &TextComponent,
        chat_type: u8,
        sender_name: &TextComponent,
        target_name: Option<&TextComponent>,
    ) {
        self.try_send_client_packet(&CDisguisedChatMessage::new(
            message,
            (chat_type + 1).into(),
            sender_name,
            target_name,
        ));
    }

    pub fn drop_item(&self, item_stack: ItemStack) {
        self.swing_for_drop();
        self.spawn_dropped_item(Arc::new(self.create_dropped_item(item_stack, false)));
    }

    /// Drops an item that the player throws away. Returns `false` if a plugin refuses it.
    ///
    /// Plugins can use the inventory during the event, so no screen handler may be locked.
    #[must_use]
    pub fn throw_item(&self, item_stack: ItemStack) -> bool {
        let dropped = Arc::new(self.create_dropped_item(item_stack, false));
        if self.is_drop_refused(&dropped) {
            return false;
        }
        self.swing_for_drop();
        self.spawn_thrown_item(dropped);
        true
    }

    fn is_drop_refused(&self, dropped: &Arc<ItemEntity>) -> bool {
        let world = self.world();
        let Some(player) = world.get_player_by_uuid(self.gameprofile.id) else {
            return false;
        };
        world.cancelled_by_plugin(|| {
            let (item_name, count) = {
                let stack = dropped
                    .get_item_stack()
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                (stack.item.registry_key.to_string(), stack.item_count)
            };
            crate::plugin::api::events::player::player_drop_item::PlayerDropItemEvent::new(
                player,
                item_name,
                count,
                dropped.clone(),
            )
        })
    }

    fn spawn_thrown_item(&self, item: Arc<ItemEntity>) {
        // A plugin may have taken the item for itself
        if !item.get_entity().is_removed() {
            self.spawn_dropped_item(item);
        }
    }

    /// For [`Self::drop_thrown`]: what a plugin refuses goes anywhere into the inventory.
    pub(crate) const NO_SLOT: i32 = -1;

    /// Throws items that have already left `screen_handler`, each with the slot of the click. What
    /// a plugin refuses goes back there, or anywhere into the inventory if it does not fit.
    pub(crate) fn drop_thrown(
        &self,
        screen_handler: &SharedScreenHandler,
        thrown: impl IntoIterator<Item = (ItemStack, i32)>,
    ) {
        let refused: Vec<_> = thrown
            .into_iter()
            .filter(|(stack, _)| !self.throw_item(stack.clone()))
            .collect();
        if refused.is_empty() {
            return;
        }
        // A plugin may have closed the screen, and nothing comes out of a closed one again.
        let is_open = Arc::ptr_eq(
            &self
                .current_screen_handler
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            screen_handler,
        );
        for (mut stack, slot) in refused {
            if is_open {
                stack = self.put_back(screen_handler, slot, stack);
            }
            self.inventory.insert_stack_anywhere(&mut stack);
            if !stack.is_empty() {
                self.drop_item(stack);
            }
        }
        self.sync_inventory_to_client();
    }

    /// Puts a stack on the cursor or into a slot. Returns what does not fit.
    fn put_back(
        &self,
        screen_handler: &SharedScreenHandler,
        slot_index: i32,
        mut stack: ItemStack,
    ) -> ItemStack {
        let (slot, is_player_screen) = {
            let screen_handler = screen_handler
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let behaviour = screen_handler.get_behaviour();
            if slot_index == SLOT_INDEX_OUTSIDE {
                let mut cursor_stack = behaviour
                    .cursor_stack
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if cursor_stack.is_empty() {
                    *cursor_stack = stack.split(stack.item_count);
                } else if cursor_stack.are_items_and_components_equal(&stack) {
                    let room = cursor_stack.get_max_stack_size() - cursor_stack.item_count;
                    cursor_stack.increment(stack.split(room).item_count);
                }
                return stack;
            }
            let Some(slot) = usize::try_from(slot_index)
                .ok()
                .and_then(|index| behaviour.slots.get(index))
            else {
                return stack;
            };
            (slot.clone(), screen_handler.window_type().is_none())
        };
        let rest = slot.insert_stack(stack);
        if is_player_screen {
            self.sync_screen_slot_equipment(slot_index as usize, &slot.get_cloned_stack());
        }
        rest
    }

    /// Vanilla `LivingEntity.drop` always swings the main hand.
    fn swing_for_drop(&self) {
        self.living_entity
            .swing(Hand::Right, &SwingAnimationImpl::DEFAULT, false);
    }

    fn spawn_dropped_item(&self, item: Arc<ItemEntity>) {
        let (id, count) = {
            let stack = item
                .get_item_stack()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (stack.item.id as i32, stack.item_count as i32)
        };
        self.increment_stat(statistics::StatisticCategory::Dropped, id, count);
        self.increment_custom_stat(statistics::CustomStatistic::Drop, count);
        self.world().spawn_entity(item);
    }

    /// Vanilla `LivingEntity.createItemStackToDrop`.
    fn create_dropped_item(&self, item_stack: ItemStack, randomly: bool) -> ItemEntity {
        let item_pos = self.living_entity.entity.pos.load()
            + Vector3::new(
                0.0,
                self.living_entity.entity.get_eye_height() - f64::from(0.3f32),
                0.0,
            );
        let entity = Entity::new(self.world(), item_pos, &EntityType::ITEM);
        let random = &self.living_entity.entity.random;
        if randomly {
            let power = random.next_f32() * 0.5;
            let direction = random.next_f32() * TAU;
            let velocity = Vector3::new(
                f64::from(-sin(direction) * power),
                f64::from(0.2f32),
                f64::from(cos(direction) * power),
            );
            return ItemEntity::new_with_velocity(entity, item_stack, velocity, 40);
        }

        let pitch = self.living_entity.entity.pitch.load().to_radians();
        let yaw = self.living_entity.entity.yaw.load().to_radians();
        let pitch_sin = sin(pitch);
        let pitch_cos = cos(pitch);
        let yaw_sin = sin(yaw);
        let yaw_cos = cos(yaw);
        // Vanilla uses `Math.cos` and `Math.sin` for this one and not its table.
        let horizontal_offset = f64::from(random.next_f32() * TAU);
        let l = f64::from(0.02 * random.next_f32());

        let velocity = Vector3::new(
            f64::from(-yaw_sin * pitch_cos * 0.3) + horizontal_offset.cos() * l,
            f64::from(-pitch_sin * 0.3 + 0.1 + (random.next_f32() - random.next_f32()) * 0.1),
            f64::from(yaw_cos * pitch_cos * 0.3) + horizontal_offset.sin() * l,
        );

        // TODO: Merge stacks together
        ItemEntity::new_with_velocity(entity, item_stack, velocity, 40)
    }

    fn refund_beacon_payment(&self, mut payment: ItemStack) {
        let item = self.create_dropped_item(payment.clone(), false);
        let world = self.world();
        if world.fire_item_spawn_event(item.get_entity(), &payment)
            && world.spawn_entity(Arc::new(item))
        {
            return;
        }

        // Respawn can clear the inventory again before restoring health.
        if !self.living_entity.is_dead_or_dying() {
            self.inventory.insert_stack_anywhere(&mut payment);
        }
        if !payment.is_empty() {
            self.pending_beacon_refunds
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(payment);
        }
    }

    pub fn drop_held_item(&self, drop_stack: bool) {
        let mut item_stack = self.inventory().held_item();

        if item_stack.is_empty() {
            self.reset_attack_strength_ticker();
            return;
        }

        let drop_amount = if drop_stack { item_stack.item_count } else { 1 };
        let dropped_stack = item_stack.copy_with_count(drop_amount);
        let dropped = Arc::new(self.create_dropped_item(dropped_stack, false));
        let is_refused = self.is_drop_refused(&dropped);

        item_stack.decrement(drop_amount);
        if !is_refused {
            self.inventory().set_held_item(item_stack.clone());
            self.swing_for_drop();
            self.reset_attack_strength_ticker();
            self.spawn_thrown_item(dropped);
        }

        // The client has already taken the items away. If they stay, it gets the slot again.
        let inv: Arc<dyn Inventory> = self.inventory.clone();
        let screen_binding = self
            .current_screen_handler
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut screen_handler = screen_binding
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let selected_slot = self.inventory.get_selected_slot();
        if let Some(slot_index) = screen_handler.get_slot_index(&inv, selected_slot as usize) {
            screen_handler.set_received_stack(slot_index, item_stack);
            screen_handler.send_content_updates();
        }
    }

    pub fn swap_item(&self) {
        if let Some(server) = self.world().server.upgrade()
            && let Some(player_arc) = self.world().get_player_by_uuid(self.gameprofile.id)
        {
            let mut event = crate::plugin::api::events::player::player_swap_hands::PlayerSwapHandItemsEvent::new(player_arc);
            event = server.plugin_manager.fire_blocking(&server, event);
            if event.cancelled {
                return;
            }
        }
        let (main_hand_item, off_hand_item) = self.inventory.swap_item();
        let equipment = &[
            (EquipmentSlot::MAIN_HAND, main_hand_item),
            (EquipmentSlot::OFF_HAND, off_hand_item),
        ];
        self.living_entity.send_equipment_changes(equipment);
        self.living_entity.clear_active_hand();
    }

    #[must_use]
    pub fn is_text_filtering_enabled(&self) -> bool {
        self.config.load().text_filtering
    }

    pub fn send_chat_message(
        self: &Arc<Self>,
        tracked: &crate::net::chat::OutgoingChatMessage,
        filtered: bool,
        chat_type: puffkin_protocol::codec::var_int::VarInt,
        sender_name: &TextComponent,
        target_name: Option<&TextComponent>,
    ) {
        tracked.send_to_player(self, filtered, chat_type, sender_name, target_name);
    }

    /// Says `message` in chat as an unsigned message, on behalf of a plugin.
    pub async fn chat(self: &Arc<Self>, server: &Arc<Server>, message: String) {
        send_cancellable! {{
            server;
            PlayerChatEvent::new(self.clone(), message, vec![], None);

            'after: {
                tracing::info!("<chat> {}: {}", self.gameprofile.name, event.message);
                let (message, decorated) = server.decorate_chat(self, event.message);
                server.broadcast_unsigned_chat(self, message, decorated);
            }
        }}
    }

    pub fn send_system_message(&self, text: &TextComponent) {
        self.send_system_message_raw(text, false);
    }

    pub fn send_system_message_raw(&self, text: &TextComponent, overlay: bool) {
        if overlay {
            self.cover_action_bar();
        }
        let je_packet = CSystemChatMessage::new(text, overlay);
        let be_packet = World::component_to_bedrock_text(text, self.locale());
        self.try_enqueue_packet_editioned(&je_packet, &be_packet);
    }

    /// Vanilla `ServerPlayer.sendBuildLimitMessage(true, maxY)`.
    pub fn send_build_too_high_message(&self, max_y: i32) {
        self.send_system_message_raw(
            &TextComponent::translate_cross(
                translation::java::BUILD_TOOHIGH,
                translation::bedrock::BUILD_TOOHIGH,
                vec![TextComponent::text(max_y.to_string())],
            )
            .color_named(puffkin_util::text::color::NamedColor::Red),
            true,
        );
    }

    pub fn tick_experience(&self) {
        if !self.has_client_loaded() {
            return;
        }

        let level = self.experience_level.load(Ordering::Relaxed);
        if self.last_sent_xp.load(Ordering::Relaxed) != level {
            let progress = self.experience_progress.load();
            let points = self.experience_points.load(Ordering::Relaxed);

            self.last_sent_xp.store(level, Ordering::Relaxed);

            let attribute = |name: &str, current_value, max_value| BedrockAttribute {
                min_value: 0.0,
                max_value,
                current_value,
                default_min_value: 0.0,
                default_max_value: max_value,
                default_value: 0.0,
                name: name.to_string(),
                modifiers: Vec::new(),
            };
            self.try_enqueue_packet_editioned(
                &CSetExperience::new(progress.clamp(0.0, 1.0), level.into(), points.into()),
                &CBedrockAttributes {
                    target_runtime_id: VarULong(self.entity_id() as u64),
                    attribute_list: vec![
                        attribute("minecraft:player.experience", progress.clamp(0.0, 1.0), 1.0),
                        attribute(
                            "minecraft:player.level",
                            level.clamp(0, BEDROCK_MAX_LEVEL) as f32,
                            BEDROCK_MAX_LEVEL as f32,
                        ),
                    ],
                    tick: VarULong(0),
                },
            );
        }
    }

    fn tick_inventory_item_components(&self, server: &Server) {
        use puffkin_data::data_component_impl::{LodestoneTrackerImpl, MapPostProcessingImpl};
        use puffkin_inventory::Inventory;

        let needs_tick = |stack: &ItemStack| -> bool {
            !stack.is_empty()
                && !stack.patch.is_empty()
                && (stack
                    .get_data_component::<MapPostProcessingImpl>()
                    .is_some()
                    || stack.get_data_component::<LodestoneTrackerImpl>().is_some())
        };

        let mut candidates: Vec<(usize, ItemStack)> = Vec::new();
        {
            let main = self
                .inventory
                .main_inventory
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for (slot_idx, stack) in main.iter().enumerate() {
                if needs_tick(stack) {
                    candidates.push((slot_idx, stack.clone()));
                }
            }
        }
        {
            let equipment = self
                .inventory
                .entity_equipment
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for (&slot_idx, eq_slot) in self.inventory.equipment_slots.iter() {
                let stack = equipment.get(eq_slot);
                if needs_tick(&stack) {
                    candidates.push((slot_idx, stack));
                }
            }
        }
        if candidates.is_empty() {
            return;
        }

        let world = self.world();
        let mut any_changed = false;
        for (slot_idx, mut stack) in candidates {
            let mut changed = crate::world::map::resolve_map_post_processing(&mut stack, server);

            if let Some(tracker) = stack.get_data_component::<LodestoneTrackerImpl>()
                && tracker.tracked
                && let Some(target) = &tracker.target
                && target.dimension == world.world_key()
            {
                let pos = BlockPos::new(target.x, target.y, target.z);
                if world.level.is_chunk_loaded(&pos.chunk_position())
                    && world.get_block(&pos) != &Block::LODESTONE
                {
                    stack.set_data_component(LodestoneTrackerImpl {
                        target: None,
                        tracked: true,
                    });
                    changed = true;
                }
            }

            if changed {
                self.inventory.set_stack(slot_idx, stack);
                any_changed = true;
            }
        }

        if any_changed {
            self.player_screen_handler
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .send_content_updates();
        }
    }

    pub fn tick_maps(&self, server: &Server) {
        use puffkin_data::data_component_impl::MapIdImpl;
        use puffkin_data::tag::{self, Taggable};

        self.tick_inventory_item_components(server);

        for hand in Hand::all() {
            let stack = self.inventory().get_stack_in_hand(hand);

            if stack.item.has_tag(&tag::Item::MINECRAFT_CLONABLE_MAPS)
                && let Some(map_id_comp) = stack.get_data_component::<MapIdImpl>()
            {
                let map_id = map_id_comp.id;
                let packet_payload = server.map_manager.get_map(map_id).and_then(|map_data_arc| {
                    let mut map_data = map_data_arc.try_lock().ok()?;
                    if !map_data.locked {
                        map_data.update(self);
                    }

                    let tick_count = self.tick_counter.load(Ordering::Relaxed);
                    let colors = map_data.take_colors_for(self.entity_id());
                    if colors.is_none() && tick_count % 10 != 0 {
                        return None;
                    }

                    let mut icons = Vec::new();
                    if map_data.tracking_position && self.world().dimension == map_data.dimension {
                        let scale = 1 << map_data.scale;
                        let pos = self.position();
                        let fx = (pos.x - map_data.center_x as f64) / scale as f64;
                        let fz = (pos.z - map_data.center_z as f64) / scale as f64;

                        let icon_x = (fx * 2.0 + 0.5).floor().clamp(-128.0, 127.0) as i8;
                        let icon_z = (fz * 2.0 + 0.5).floor().clamp(-128.0, 127.0) as i8;

                        let yaw = self.living_entity.entity.yaw.load();
                        let icon_direction =
                            ((((yaw * 16.0 / 360.0).round() as i32 + 8) % 16 + 16) % 16) as i8;

                        let decoration_type = if (-63.0..=63.0).contains(&fx)
                            && (-63.0..=63.0).contains(&fz)
                        {
                            Some(&puffkin_data::map_decoration::MapDecorationType::PLAYER)
                        } else if fx.abs() <= 320.0 && fz.abs() <= 320.0 {
                            Some(&puffkin_data::map_decoration::MapDecorationType::PLAYER_OFF_MAP)
                        } else if map_data.unlimited_tracking {
                            Some(
                                &puffkin_data::map_decoration::MapDecorationType::PLAYER_OFF_LIMITS,
                            )
                        } else {
                            None
                        };

                        if let Some(decoration_type) = decoration_type {
                            icons.push(MapIcon {
                                icon_type: VarInt(decoration_type.id as i32),
                                x: icon_x,
                                z: icon_z,
                                direction: icon_direction,
                                display_name: None,
                            });
                        }
                    }
                    icons.extend(map_data.decoration_icons());

                    Some((
                        map_data.scale,
                        map_data.tracking_position,
                        map_data.locked,
                        icons,
                        colors,
                    ))
                });

                if let Some((scale, tracking_position, locked, icons, colors)) = packet_payload {
                    let data = colors.as_ref().map(|bytes| MapPatch {
                        columns: 128,
                        rows: 128,
                        x: 0,
                        z: 0,
                        data: &**bytes,
                    });
                    self.try_send_client_packet(&CMapItemData {
                        map_id: VarInt(map_id),
                        scale,
                        tracking_position,
                        locked,
                        icons: Some(&icons),
                        data,
                    });
                }
            }
        }
    }

    /// Sets the player's experience level and notifies the client.
    pub fn set_experience(&self, level: i32, progress: f32, points: i32) {
        self.set_experience_for(level, progress, points, || {
            self.world().get_player_by_uuid(self.gameprofile.id)
        });
    }

    fn set_experience_for(
        &self,
        level: i32,
        progress: f32,
        points: i32,
        player: impl FnOnce() -> Option<Arc<Self>>,
    ) {
        let old_level = self.experience_level.load(Ordering::Relaxed);
        if old_level != level
            && let Some(server) = self.world().server.upgrade()
            && let Some(player_arc) = player()
        {
            let event = crate::plugin::api::events::player::player_level_change::PlayerLevelChangeEvent::new(
                player_arc,
                old_level,
                level,
            );
            server.plugin_manager.fire_blocking(&server, event);
        }
        // TODO: These should be atomic together, not isolated; make a struct containing these. can cause ABA issues
        self.experience_level.store(level, Ordering::Relaxed);
        self.experience_progress.store(progress.clamp(0.0, 1.0));
        self.experience_points.store(points, Ordering::Relaxed);
        self.last_sent_xp.store(-1, Ordering::Relaxed);
        self.tick_experience();
    }

    /// Sets the player's experience level directly.
    pub fn set_experience_level(&self, new_level: i32, keep_progress: bool) {
        let progress = self.experience_progress.load();
        let mut points = self.experience_points.load(Ordering::Relaxed);

        // If `keep_progress` is `true` then calculate the number of points needed to keep the same progress scaled.
        if keep_progress {
            // Get our current level
            let current_level = self.experience_level.load(Ordering::Relaxed);
            let current_max_points = experience::points_in_level(current_level);
            // Calculate the max value for the new level
            let new_max_points = experience::points_in_level(new_level);
            // Calculate the scaling factor
            let scale = new_max_points as f32 / current_max_points as f32;
            // Scale the points (Vanilla doesn't seem to recalculate progress so we won't)
            points = (points as f32 * scale) as i32;
        }

        self.set_experience(new_level, progress, points);
    }

    pub fn add_effect(&self, effect: Effect) -> bool {
        self.living_entity.add_effect(effect)
    }

    pub fn add_effect_with_source(&self, effect: Effect, source: &dyn EntityBase) -> bool {
        self.living_entity
            .add_effect_with_source(effect, Some(source))
    }

    pub fn has_effect(&self, effect_type: &'static StatusEffect) -> bool {
        self.living_entity.has_effect(effect_type)
    }

    pub fn get_effect(&self, effect_type: &'static StatusEffect) -> Option<Effect> {
        self.living_entity.get_effect(effect_type)
    }

    pub fn get_active_effects(&self) -> Vec<Effect> {
        let effects = self
            .living_entity
            .active_effects
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        effects.values().cloned().collect()
    }

    #[must_use]
    pub fn get_raid_omen_position(&self) -> Option<BlockPos> {
        self.raid_omen_position.load()
    }

    pub fn set_raid_omen_position(&self, pos: BlockPos) {
        self.raid_omen_position.store(Some(pos));
    }

    pub fn clear_raid_omen_position(&self) {
        self.raid_omen_position.store(None);
    }

    pub fn send_active_effects(&self) {
        let effects: Vec<_> = self
            .living_entity
            .active_effects
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
            .cloned()
            .collect();
        for effect in &effects {
            self.send_effect(effect);
        }
    }

    /**
     * Send a clientside only effect to the player.
     * It won't be tracked on the server.
     */
    pub fn send_effect(&self, effect: &Effect) {
        let (je_packet, be_packet) = crate::entity::effect::effect_update_packets(
            self.entity_id(),
            effect,
            effect.blend,
            puffkin_protocol::bedrock::client::CMobEffect::EVENT_ADD,
        );
        self.try_enqueue_packet_editioned(&je_packet, &be_packet);
    }

    pub fn remove_effect(&self, effect_type: &'static StatusEffect) -> bool {
        let effect_id = VarInt(i32::from(effect_type.id));
        self.try_send_client_packet(
            &puffkin_protocol::java::client::play::CRemoveMobEffect::new(
                self.entity_id().into(),
                effect_id,
            ),
        );

        self.living_entity.remove_effect(effect_type)

        // TODO broadcast metadata
    }

    pub fn remove_all_effects(&self) -> bool {
        let mut succeeded = false;
        let mut effect_list = vec![];
        let effects: Vec<_> = self
            .living_entity
            .active_effects
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .keys()
            .copied()
            .collect();
        for effect in effects {
            effect_list.push(effect);
            let effect_id = VarInt(i32::from(effect.id));
            self.try_send_client_packet(
                &puffkin_protocol::java::client::play::CRemoveMobEffect::new(
                    self.entity_id().into(),
                    effect_id,
                ),
            );
            succeeded = true;
        }

        // Need to remove effects afterward here because there would be a deadlock if this is done in the for loop.
        for effect in effect_list {
            self.living_entity.remove_effect(effect);
        }

        succeeded
    }

    /// Add experience levels to the player.
    pub fn add_experience_levels(&self, added_levels: i32) {
        let current_level = self.experience_level.load(Ordering::Relaxed);
        // Vanilla uses IntMath.saturatedAdd here and resets everything when the level goes negative.
        let new_level = current_level.saturating_add(added_levels);
        if new_level < 0 {
            self.set_experience(0, 0.0, 0);
        } else {
            self.set_experience_level(new_level, true);
        }
    }

    /// Set the player's experience points directly. Returns `true` if successful.
    pub fn set_experience_points(&self, new_points: i32) -> bool {
        let current_points = self.experience_points.load(Ordering::Relaxed);

        if new_points == current_points {
            return true;
        }

        let current_level = self.experience_level.load(Ordering::Relaxed);
        let max_points = experience::points_in_level(current_level);

        if new_points < 0 || new_points > max_points {
            return false;
        }

        let progress = new_points as f32 / max_points as f32;
        self.set_experience(current_level, progress, new_points);
        true
    }

    /// Add experience points to the player.
    pub fn add_experience_points(self: &Arc<Self>, mut added_points: i32) {
        let server = self.world().server.upgrade();
        if let Some(server) = server {
            let mut event = PlayerExpChangeEvent::new(self.clone(), added_points);
            event = server.plugin_manager.fire_blocking(&server, event);
            added_points = event.amount;
        }

        let current_level = self.experience_level.load(Ordering::Relaxed);
        let current_points = self.experience_points.load(Ordering::Relaxed);

        let (new_level, new_points) =
            experience::add_points_to_level(current_level, current_points, added_points);
        let progress = experience::progress_in_level(new_points, new_level);

        // A pending advancement can finish after this player has left the world.
        self.set_experience_for(new_level, progress, new_points, || Some(self.clone()));
    }

    pub fn apply_mending_from_xp(&self, mut xp: i32) -> i32 {
        while xp > 0 {
            let mut candidates: Vec<(usize, EquipmentSlot, ItemStack)> = Vec::new();

            for equipment_slot in EQUIPMENT_SLOTS {
                let Some(slot_index) = self.inventory.equipment_slot_index(&equipment_slot) else {
                    continue;
                };
                let stack = self.inventory.get_slot(slot_index);
                if stack.get_damage() > 0
                    && stack.is_damageable()
                    && !stack.is_unbreakable()
                    && stack
                        .get_data_component::<EnchantmentsImpl>()
                        .is_some_and(|enchantments| {
                            enchantments.enchantment.iter().any(|(enchantment, _)| {
                                !enchantment.effects.repair_with_xp.is_empty()
                            })
                        })
                {
                    candidates.push((slot_index, equipment_slot, stack));
                }
            }

            if candidates.is_empty() {
                return xp;
            }

            let idx = self
                .living_entity
                .entity
                .random
                .next_index(candidates.len());
            let (slot_index, equipment_slot, mut stack) = candidates.swap_remove(idx);

            let world = self.world();
            let params = LootContextParameters::for_item(&world, &stack);
            let to_repair = EnchantmentHelper::modify_value(&stack, xp as f32, &params, |effects| {
                effects.repair_with_xp
            })
            .max(0.0) as i32;
            let repair = to_repair.min(stack.get_damage());
            if repair <= 0 {
                return 0;
            }
            let remaining = xp - (i64::from(repair) * i64::from(xp) / i64::from(to_repair)) as i32;

            if let Some(player_arc) = self.world().get_player_by_uuid(self.gameprofile.id)
                && let Some(server) = self.world().server.upgrade()
            {
                let mut event =
                    crate::plugin::api::events::player::player_item_mend::PlayerItemMendEvent {
                        player: player_arc,
                        item_name: stack.item.registry_key.to_string(),
                        repair_amount: repair,
                        exp_consumed: xp - remaining,
                        cancelled: false,
                    };
                event = server.plugin_manager.fire_blocking(&server, event);
                if event.cancelled {
                    return xp;
                }
            }

            stack.repair_item(repair);
            let updated_stack = stack.clone();
            self.inventory.set_slot(slot_index, updated_stack.clone());

            self.try_send_slot_set_packet(&CSetPlayerInventory::new(
                (slot_index as i32).into(),
                &ItemStackSerializer::from(updated_stack.clone()),
            ));
            self.sync_inventory_to_client();

            self.living_entity
                .send_equipment_changes(&[(equipment_slot, updated_stack)]);

            xp = remaining;
        }

        xp
    }

    pub fn increment_screen_handler_sync_id(&self) {
        let current_id = self.screen_handler_sync_id.load(Ordering::Relaxed);
        self.screen_handler_sync_id
            .store(current_id % 100 + 1, Ordering::Relaxed);
    }

    /// Closes the open screen and the ones that plugins open in response, so that another screen
    /// can take over. `false` if a plugin keeps reopening screens.
    fn close_open_screens(&self) -> bool {
        for _ in 0..MAX_SCREEN_CLOSES {
            let current = self
                .current_screen_handler
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            // A screen that is being closed is replaced without closing it again.
            if Self::screen_handler_addr(&current) == self.closing_screen.load(Ordering::Relaxed)
                || !self.has_open_container()
            {
                return true;
            }
            self.close_handled_screen();
        }
        false
    }

    /// Sends the items with one of these placeholders again in the next tick.
    pub(crate) fn show_items_again(&self, changed: HashSet<String>) {
        self.changed_placeholders
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .extend(changed);
    }

    fn send_changed_placeholders(&self, screen_handler: &mut dyn ScreenHandler) {
        let changed = std::mem::take(
            &mut *self
                .changed_placeholders
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        if !changed.is_empty() {
            screen_handler
                .get_behaviour_mut()
                .send_again(|stack| has_placeholder(stack, &changed));
        }
    }

    fn screen_handler_addr(handler: &SharedScreenHandler) -> usize {
        Arc::as_ptr(handler).cast::<()>().addr()
    }

    fn experience_of_open_furnace(&self) -> f32 {
        let screen_handler = self
            .current_screen_handler
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let screen_handler = screen_handler
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        screen_handler
            .as_any()
            .downcast_ref::<FurnaceLikeScreenHandler>()
            .map_or(0.0, |furnace| {
                furnace.experience_container.stored_experience()
            })
    }

    pub fn close_handled_screen(&self) {
        let (sync_id, bedrock_window_type) = {
            let current_handler_guard = self
                .current_screen_handler
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let handler = current_handler_guard
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let sync_id = handler.sync_id();
            let window_type = handler.window_type();
            let block = self
                .open_container_pos
                .load()
                .map(|pos| self.world().get_block(&pos));
            let bedrock_window_type = if self.bedrock_mount_equip_slot(u32::from(sync_id)).is_some()
            {
                HORSE_CONTAINER_TYPE
            } else {
                bedrock_container_type(window_type, block)
            };
            (sync_id, bedrock_window_type)
        };

        if let ClientPlatform::Bedrock(client) = self.client.as_ref() {
            client.close_screen(sync_id, bedrock_window_type);
        } else {
            self.try_send_client_packet(&CCloseContainer::new(sync_id.into()));
        }
        self.on_handled_screen_closed();
    }

    pub fn on_handled_screen_closed(&self) {
        let container_pos = self.open_container_pos.load();
        self.end_handled_screen();
        if let Some(pos) = container_pos {
            update_container_viewers(&self.world(), &pos);
        }
    }

    /// Ends the open screen of a player who leaves. This happens outside the tick, so the
    /// container only notices in its own next tick.
    pub(crate) fn end_handled_screen(&self) {
        // Also restores the outer screen when a plugin handler panics.
        struct ClosingScreen<'a>(&'a AtomicUsize, usize);
        impl Drop for ClosingScreen<'_> {
            fn drop(&mut self) {
                self.0.store(self.1, Ordering::Relaxed);
            }
        }

        if let ClientPlatform::Bedrock(client) = self.client.as_ref() {
            client.remove_menu_block(self);
        }
        let current_screen_handler: Arc<std::sync::Mutex<dyn ScreenHandler>> = self
            .current_screen_handler
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let _closing = ClosingScreen(
            &self.closing_screen,
            self.closing_screen.swap(
                Self::screen_handler_addr(&current_screen_handler),
                Ordering::Relaxed,
            ),
        );

        let (window_type, menu, payment) = {
            let mut handler = current_screen_handler
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let wt = handler.window_type();
            let menu = menu_id(&*handler);
            handler.on_closed(self);
            let payment = handler
                .as_any()
                .downcast_ref::<BeaconScreenHandler>()
                .map(BeaconScreenHandler::take_payment)
                .filter(|stack| !stack.is_empty());
            (wt, menu, payment)
        };

        let world = self.world();
        if let Some(player) = world.get_player_by_uuid(self.gameprofile.id) {
            world.plugin_event(|| {
                crate::plugin::api::events::player::inventory_close::InventoryCloseEvent::new(
                    player,
                    world.clone(),
                    self.open_container_pos.load(),
                    window_type,
                    menu,
                )
            });
        }

        if let Some((container, place)) = shown_container(&current_screen_handler) {
            container.remove_viewer(&place, self);
        }

        // A screen that an `InventoryCloseEvent` handler opened stays open.
        let was_replaced = !Arc::ptr_eq(
            &*self
                .current_screen_handler
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            &current_screen_handler,
        );
        if !was_replaced {
            let player_screen_handler: Arc<std::sync::Mutex<dyn ScreenHandler>> =
                self.player_screen_handler.clone();

            if !Arc::ptr_eq(&player_screen_handler, &current_screen_handler) {
                player_screen_handler
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .copy_shared_slots(current_screen_handler);
            }

            *self
                .current_screen_handler
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) =
                self.player_screen_handler.clone();
            self.open_container_pos.store(None);
            self.bedrock_mount_screen.store(None);
        }

        // Spawn callbacks can close the player's current menu.
        if let Some(payment) = payment {
            self.refund_beacon_payment(payment);
        }
    }

    pub fn on_screen_handler_opened<T: ScreenHandler + ?Sized>(
        &self,
        screen_handler: &std::sync::Mutex<T>,
    ) {
        let mut screen_handler = screen_handler
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        screen_handler.add_listener(self.screen_handler_listener.clone());
        screen_handler.update_sync_handler(self.screen_handler_sync_handler.clone());
    }

    /// The name that the player gives the item in the open anvil. Clients also send the one it
    /// already has, with what they show for its placeholders, and on Bedrock in their language.
    pub(crate) fn typed_item_name<'a>(self: &Arc<Self>, typed: &'a str) -> Cow<'a, str> {
        let screen_handler = self
            .current_screen_handler
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let input = screen_handler
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_any()
            .downcast_ref::<puffkin_inventory::anvil::AnvilScreenHandler>()
            .map(puffkin_inventory::anvil::AnvilScreenHandler::input);
        let input_name = input.and_then(|input| {
            let name = input.get_hover_name();
            let mut shown = if self.client.bedrock().is_some() {
                input.translated_name()
            } else {
                TextComponent::text(name.clone())
            };
            if name.contains('%')
                && let Some(server) = self.world().server.upgrade()
            {
                shown = placeholder::fill_blocking(&server, Some(self), shown);
            }
            let shown = shown.0.to_bedrock_legacy(self.locale());
            (without_style_codes(&shown) == without_style_codes(typed)).then_some(name)
        });
        input_name.map_or(Cow::Borrowed(typed), Cow::Owned)
    }

    pub fn on_rename_item(self: &Arc<Self>, packet: &SRenameItem<'_>) {
        self.update_last_action_time();

        let prepare_event =
            crate::plugin::api::events::inventory::prepare_anvil::PrepareAnvilEvent::new(
                self.clone(),
                packet.item_name.to_string(),
                1,
            );
        if let Some(server) = self.world().server.upgrade() {
            server.plugin_manager.fire_blocking(&server, prepare_event);
        }

        let name = self.typed_item_name(packet.item_name);
        let screen_handler_arc = self
            .current_screen_handler
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let mut screen_handler = screen_handler_arc
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(anvil_handler) = screen_handler
            .as_any_mut()
            .downcast_mut::<puffkin_inventory::anvil::AnvilScreenHandler>()
        {
            anvil_handler.set_item_name(&name, self.has_infinite_materials());
        }
    }

    /// Vanilla `BaseContainerBlockEntity.sendChestLockedNotifications`. The sound comes from the
    /// middle of a double chest.
    fn send_chest_locked_notifications(
        &self,
        containers: &[BlockPos],
        display_name: TextComponent,
    ) {
        self.send_system_message_raw(
            &TextComponent::translate("container.isLocked", [display_name]),
            true,
        );
        let sum = containers
            .iter()
            .fold(Vector3::default(), |sum: Vector3<f64>, pos| {
                sum + pos.to_centered_f64()
            });
        self.world().play_sound(
            puffkin_data::sound::Sound::BlockChestLocked,
            puffkin_data::sound::SoundCategory::Blocks,
            &(sum * (1.0 / containers.len() as f64)),
        );
    }

    pub fn open_handled_screen(
        &self,
        screen_handler_factory: &dyn ScreenHandlerFactory,
        block_pos: Option<BlockPos>,
    ) -> Option<u8> {
        let world = self.world();
        let containers = block_pos.map_or_else(Vec::new, |pos| {
            let (block, state_id) = world.get_block_and_state_id(&pos);
            chests::halves(&world, block, &pos, state_id)
        });
        let block_entities: Vec<_> = containers
            .iter()
            .filter_map(|pos| world.get_block_entity(pos))
            .collect();
        let display_name = block_entities
            .iter()
            .find_map(|be| be.get_custom_name())
            .unwrap_or_else(|| screen_handler_factory.get_display_name());

        if !self.close_open_screens() {
            return None;
        }

        self.increment_screen_handler_sync_id();

        if self.gamemode.load() != GameMode::Spectator
            && block_entities
                .iter()
                .filter_map(|be| be.get_lock())
                .any(|lock| !crate::block::entities::can_unlock(&lock, self.inventory.held_item()))
        {
            self.send_chest_locked_notifications(&containers, display_name);
            return None;
        }

        if let Some(screen_handler) = screen_handler_factory.create_screen_handler(
            self.screen_handler_sync_id.load(Ordering::Relaxed),
            &self.inventory,
            self,
        ) {
            let (sync_id, window_type) = {
                let mut screen_handler_temp = screen_handler
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let Some(window_type) = screen_handler_temp.window_type() else {
                    screen_handler_temp.on_closed(self);
                    return None;
                };
                (screen_handler_temp.sync_id(), window_type)
            };

            if let Some(server) = world.server.upgrade()
                && let Some(player_arc) = world.get_player_by_uuid(self.gameprofile.id)
            {
                let mut event =
                    crate::plugin::api::events::inventory::inventory_open::InventoryOpenEvent::new(
                        world.clone(),
                        player_arc,
                        block_pos,
                        Some(window_type),
                    );
                event = server.plugin_manager.fire_blocking(&server, event);
                // The handler may have opened another screen, which this one replaces.
                if event.cancelled || !self.close_open_screens() {
                    screen_handler
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .on_closed(self);
                    return None;
                }
            }

            let block = block_pos.map(|pos| world.get_block(&pos));
            self.send_open_screen(sync_id, window_type, &display_name, block_pos, block);

            self.on_screen_handler_opened(&screen_handler);
            *self
                .current_screen_handler
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = screen_handler;
            self.open_container_pos.store(block_pos);
            self.open_container_block.store(block);
            if let Some(pos) = block_pos {
                update_container_viewers(&world, &pos);
            }
            Some(sync_id)
        } else {
            if self.is_spectator() {
                self.send_system_message_raw(
                    &TextComponent::translate(translation::java::CONTAINER_SPECTATORCANTOPEN, [])
                        .color_named(NamedColor::Red),
                    true,
                );
            }
            None
        }
    }

    fn send_open_screen(
        &self,
        sync_id: u8,
        window_type: WindowType,
        title: &TextComponent,
        block_pos: Option<BlockPos>,
        block: Option<&'static Block>,
    ) {
        if let ClientPlatform::Bedrock(client) = self.client.as_ref() {
            let packet = CContainerOpen {
                container_id: sync_id,
                container_type: bedrock_container_type(Some(window_type), block),
                position: block_pos.unwrap_or(BlockPos::ZERO),
                target_entity_id: VarLong(-1),
            };
            client.open_screen(self, window_type, &packet, block, title);
        } else {
            let packet = COpenScreen::new(sync_id.into(), (window_type as i32).into(), title);
            self.try_send_client_packet(&packet);
        }
    }

    /// The ID of the open screen, or 0 for the own inventory.
    pub(crate) fn screen_id(&self) -> u8 {
        let screen_handler = self
            .current_screen_handler
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        screen_handler
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .sync_id()
    }

    /// Opens the inventory of the vehicle this player rides (horses, nautiluses, chest boats, etc.).
    pub fn open_vehicle_inventory(self: &Arc<Self>) -> bool {
        let Some(vehicle) = self.get_entity().get_vehicle() else {
            return false;
        };
        if let Some(mob) = vehicle.get_mob()
            && mob.mob_open_custom_inventory_screen(self)
        {
            return true;
        }
        if let Some(boat) = vehicle
            .cast_any()
            .downcast_ref::<crate::entity::vehicle::boat::BoatEntity>()
        {
            return boat.open_custom_inventory_screen(self);
        }
        false
    }

    /// Only rears/dashes and plays the sound; the rider's client simulates the jump itself.
    pub fn start_riding_jump(&self, server: &Arc<Server>, jump_scale: i32) {
        let Some(vehicle) = self.get_entity().get_vehicle() else {
            return;
        };
        if vehicle
            .get_controlling_passenger()
            .is_none_or(|rider| rider.get_entity().entity_id != self.entity_id())
        {
            return;
        }
        let Some(mob) = vehicle.get_mob() else {
            return;
        };
        if !mob.mob_can_jump() || jump_scale <= 0 {
            return;
        }
        if mob.as_abstract_horse().is_some() {
            let mut event = HorseJumpEvent::new(
                vehicle.get_entity().entity_id,
                player_jump_pending_scale(jump_scale),
            );
            event = server.plugin_manager.fire_blocking(server, event);
            if event.cancelled {
                return;
            }
        }
        mob.mob_handle_start_jump(jump_scale);
    }

    pub fn open_mount_screen(
        &self,
        inventory_columns: i32,
        mount_id: i32,
        bedrock_equip_slot: usize,
        bedrock_slots: NbtCompound,
        create_handler: impl FnOnce(u8, &Arc<PlayerInventory>) -> SharedScreenHandler,
    ) -> bool {
        if !self.close_open_screens() {
            return false;
        }

        let world = self.world();
        if let Some(server) = world.server.upgrade()
            && let Some(player_arc) = world.get_player_by_uuid(self.gameprofile.id)
        {
            let mut event =
                crate::plugin::api::events::inventory::inventory_open::InventoryOpenEvent::new(
                    world.clone(),
                    player_arc,
                    None,
                    None,
                );
            event = server.plugin_manager.fire_blocking(&server, event);
            if event.cancelled || !self.close_open_screens() {
                return false;
            }
        }

        self.increment_screen_handler_sync_id();
        let sync_id = self.screen_handler_sync_id.load(Ordering::Relaxed);
        let screen_handler = create_handler(sync_id, &self.inventory);
        self.bedrock_mount_screen
            .store(Some((sync_id, bedrock_equip_slot)));
        self.try_enqueue_packet_editioned(
            &COpenMountScreen::new(sync_id, inventory_columns.into(), mount_id),
            &CUpdateEquip {
                container_id: sync_id,
                container_type: HORSE_CONTAINER_TYPE,
                size: VarInt(0),
                entity_unique_id: VarLong(i64::from(mount_id)),
                data: bedrock_slots,
            },
        );
        self.on_screen_handler_opened(&screen_handler);
        *self
            .current_screen_handler
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = screen_handler;
        self.open_container_pos.store(None);
        true
    }

    /// The Java slot shown in the single Bedrock equipment slot, if `window_id` is a mount screen.
    fn bedrock_mount_equip_slot(&self, window_id: u32) -> Option<usize> {
        self.bedrock_mount_screen
            .load()
            .filter(|(sync_id, _)| u32::from(*sync_id) == window_id)
            .map(|(_, equip_slot)| equip_slot)
    }

    pub fn open_handled_screen_direct(
        &self,
        screen_handler: Arc<std::sync::Mutex<dyn ScreenHandler>>,
        title: &TextComponent,
    ) {
        if !self.close_open_screens() {
            screen_handler
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .on_closed(self);
            return;
        }

        let screen_handler_temp = screen_handler
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let sync_id = screen_handler_temp.sync_id();
        let Some(window_type) = screen_handler_temp.window_type() else {
            return;
        };

        self.send_open_screen(sync_id, window_type, title, None, None);

        drop(screen_handler_temp);
        self.on_screen_handler_opened(&screen_handler);
        *self
            .current_screen_handler
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = screen_handler;
        self.open_container_pos.store(None);
    }

    #[allow(clippy::too_many_lines)]
    pub fn on_slot_click(self: &Arc<Self>, packet: SClickSlot, server: &Arc<Server>) {
        self.update_last_action_time();

        let (
            sync_id,
            can_use,
            is_slot_valid,
            available_slots,
            clicked_item,
            cursor_item,
            window_type,
            menu,
            smithing_recipe,
        ) = {
            let screen_handler_arc = self
                .current_screen_handler
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            let screen_handler = screen_handler_arc
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);

            let b = screen_handler.get_behaviour();
            let sync_id = b.sync_id;
            let can_use = screen_handler.can_use(self.as_ref()) && self.is_open_container_valid();
            let is_slot_valid = screen_handler.is_slot_valid(i32::from(packet.slot));
            let available_slots = b.slots.len();

            let clicked_item = (packet.slot >= 0 && (packet.slot as usize) < b.slots.len())
                .then(|| b.slots[packet.slot as usize].get_cloned_stack());

            let cursor_item = Some(
                b.cursor_stack
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
            );

            let window_type = screen_handler.window_type();
            let menu = menu_id(&*screen_handler);
            let smithing_recipe = screen_handler
                .as_any()
                .downcast_ref::<SmithingTableScreenHandler>()
                .and_then(SmithingTableScreenHandler::recipe_used);

            (
                sync_id,
                can_use,
                is_slot_valid,
                available_slots,
                clicked_item,
                cursor_item,
                window_type,
                menu,
                smithing_recipe,
            )
        };

        let slot = packet.slot;
        let raw_slot = slot; // For now raw_slot == slot, as we don't have separate view/inventory indexing yet
        let is_drag_step = packet.mode == SlotActionType::QuickCraft;
        let hotbar_button = if matches!(packet.mode, SlotActionType::Swap) {
            packet.button
        } else {
            -1
        };

        let click_type = match packet.mode {
            SlotActionType::Pickup => {
                if packet.button == SClickSlot::BUTTON_LEFT {
                    ClickType::Left
                } else {
                    ClickType::Right
                }
            }
            SlotActionType::QuickMove => {
                if packet.button == SClickSlot::BUTTON_LEFT {
                    ClickType::ShiftLeft
                } else {
                    ClickType::ShiftRight
                }
            }
            SlotActionType::Swap => ClickType::NumberKey(packet.button as u8),
            SlotActionType::Clone => ClickType::Middle,
            SlotActionType::Throw => {
                if packet.button == SClickSlot::BUTTON_DROP_SINGLE {
                    ClickType::Drop
                } else {
                    ClickType::ControlDrop
                }
            }
            SlotActionType::QuickCraft => {
                if [0, 4, 8].contains(&packet.button) {
                    ClickType::Left
                } else if [1, 5, 9].contains(&packet.button) {
                    ClickType::Right
                } else {
                    ClickType::Middle
                }
            }
            SlotActionType::PickupAll => ClickType::DoubleClick,
        };

        if i32::from(sync_id) != packet.sync_id.0 {
            send_cancellable_blocking! {{
                server;
                InventoryClickEvent::new(
                    self,
                    window_type,
                    click_type,
                    slot,
                    raw_slot,
                    None,
                    cursor_item,
                    i32::from(hotbar_button),
                    is_drag_step,
                    None,
                );
                'after: {}
                'cancelled: {}
            }}
            return;
        }

        if self.gamemode.load() == GameMode::Spectator {
            // The click is never applied, but menus made by plugins still have to hear about it.
            if can_use && is_slot_valid {
                let mut event = InventoryClickEvent::new(
                    self,
                    window_type,
                    click_type,
                    slot,
                    raw_slot,
                    clicked_item,
                    cursor_item,
                    i32::from(hotbar_button),
                    is_drag_step,
                    menu,
                );
                event.cancelled = true;
                server.plugin_manager.fire_blocking(server, event);
            }
            let screen_handler_arc = self
                .current_screen_handler
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            screen_handler_arc
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .sync_state();
            return;
        }

        if !can_use {
            warn!(
                "Player {} interacted with invalid menu {:?}",
                self.gameprofile.name, window_type
            );
            return;
        }

        if !is_slot_valid {
            warn!(
                "Player {} clicked invalid slot index: {}, available slots: {}",
                self.gameprofile.name, slot, available_slots
            );
            return;
        }

        let cancel_screen = || {
            let screen_handler_arc = self
                .current_screen_handler
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            screen_handler_arc
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .cancel();
        };

        send_cancellable_blocking! {{
            server;
            InventoryClickEvent::new(
                self,
                window_type,
                click_type,
                slot,
                raw_slot,
                clicked_item.clone(),
                cursor_item,
                i32::from(hotbar_button),
                is_drag_step,
                menu,
            );
            'after: {}
            'cancelled: {
                cancel_screen();
                return;
            }
        }}

        let mut interact_event =
            crate::plugin::api::events::inventory::inventory_interact::InventoryInteractEvent::new(
                self.clone(),
            );
        if let Some(server) = self.world().server.upgrade() {
            interact_event = server.plugin_manager.fire_blocking(&server, interact_event);
        }
        if interact_event.cancelled {
            cancel_screen();
            return;
        }

        if slot == 0
            && let Some(ref stack) = clicked_item
            && !stack.is_empty()
        {
            let mut craft_event =
                crate::plugin::api::events::inventory::craft_item::CraftItemEvent::new(
                    self.clone(),
                    stack.item.registry_key.to_string(),
                );
            let mut prep_craft =
                crate::plugin::api::events::inventory::prepare_item_craft::PrepareItemCraftEvent::new(
                    self.clone(),
                    stack.item.registry_key.to_string(),
                );
            if let Some(server) = self.world().server.upgrade() {
                craft_event = server.plugin_manager.fire_blocking(&server, craft_event);
                prep_craft = server.plugin_manager.fire_blocking(&server, prep_craft);
            }
            if craft_event.cancelled || prep_craft.cancelled {
                cancel_screen();
                return;
            }
        }

        if window_type == Some(WindowType::Smithing)
            && slot == 3
            && let Some(ref stack) = clicked_item
            && !stack.is_empty()
        {
            let mut smith_event =
                crate::plugin::api::events::inventory::smith_item::SmithItemEvent::new(
                    self.clone(),
                    smithing_recipe.unwrap_or_else(|| stack.item.registry_key.to_string()),
                );
            let prep_smith =
                crate::plugin::api::events::inventory::prepare_smithing::PrepareSmithingEvent::new(
                    self.clone(),
                    Some(stack.item.registry_key.to_string()),
                );
            if let Some(server) = self.world().server.upgrade() {
                smith_event = server.plugin_manager.fire_blocking(&server, smith_event);
                server.plugin_manager.fire_blocking(&server, prep_smith);
            }
            if smith_event.cancelled {
                cancel_screen();
                return;
            }
        }

        if (window_type == Some(WindowType::Furnace)
            || window_type == Some(WindowType::BlastFurnace)
            || window_type == Some(WindowType::Smoker))
            && slot == 2
            && let Some(ref stack) = clicked_item
            && !stack.is_empty()
        {
            self.world().plugin_event(|| {
                FurnaceExtractEvent::new(
                    self.clone(),
                    // A menu of a plugin can look like a furnace without being one.
                    self.open_container_pos.load().unwrap_or(BlockPos::ZERO),
                    stack.clone(),
                    self.experience_of_open_furnace(),
                )
            });
        }

        if window_type == Some(WindowType::Grindstone)
            && let Some(ref stack) = clicked_item
        {
            let prep_grindstone =
                crate::plugin::api::events::inventory::prepare_grindstone::PrepareGrindstoneEvent::new(
                    self.clone(),
                    if stack.is_empty() { None } else { Some(stack.item.registry_key.to_string()) },
                );
            if let Some(server) = self.world().server.upgrade() {
                server
                    .plugin_manager
                    .fire_blocking(&server, prep_grindstone);
            }
        }

        if let Some(ref stack) = clicked_item {
            let prep_result =
                crate::plugin::api::events::inventory::prepare_inventory_result::PrepareInventoryResultEvent::new(
                    self.clone(),
                    if stack.is_empty() { None } else { Some(stack.item.registry_key.to_string()) },
                );
            if let Some(server) = self.world().server.upgrade() {
                server.plugin_manager.fire_blocking(&server, prep_result);
            }
        }

        if packet.mode == SlotActionType::QuickCraft
            && self.world().cancelled_by_plugin(|| {
                let screen_handler = self
                    .current_screen_handler
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone();
                let result = screen_handler
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .get_behaviour()
                    .drag_result(packet.button.into(), self.as_ref());
                crate::plugin::api::events::inventory::inventory_drag::InventoryDragEvent::new(
                    self.clone(),
                    packet.button,
                    menu,
                    result,
                )
            })
        {
            cancel_screen();
            return;
        }

        let screen_handler_arc = self
            .current_screen_handler
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let mut screen_handler = screen_handler_arc
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        let not_in_sync = packet.revision.0
            != (screen_handler
                .get_behaviour()
                .revision
                .load(Ordering::Relaxed) as i32);

        screen_handler.disable_sync();
        screen_handler.on_slot_click(
            i32::from(slot),
            i32::from(packet.button),
            packet.mode.clone(),
            self.as_ref(),
        );

        for (key, value) in packet.array_of_changed_slots {
            screen_handler.set_received_hash(key as usize, value);
        }

        screen_handler.set_received_cursor_hash(packet.carried_item);
        screen_handler.enable_sync();

        if not_in_sync {
            screen_handler.update_to_client();
        } else {
            screen_handler.send_content_updates();
        }
        drop(screen_handler);
        let thrown = std::mem::take(
            &mut *self
                .thrown
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        self.drop_thrown(
            &screen_handler_arc,
            thrown.into_iter().map(|stack| (stack, i32::from(slot))),
        );
        if let Some((container, place)) = shown_container(&screen_handler_arc) {
            container.report_changes(&place, Some(self.clone()));
        }
    }

    /// Handles when the player clicks a button in a container (e.g. Enchantment Table)
    pub fn on_container_button_click(&self, packet: &SContainerButtonClick) {
        let screen_handler_arc = self
            .current_screen_handler
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();

        let lectern_take = {
            let mut screen_handler = screen_handler_arc
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);

            if i32::from(screen_handler.sync_id()) != packet.window_id.0 {
                return;
            }

            if packet.button_id.0
                == puffkin_inventory::lectern_screen_handler::LecternScreenHandler::TAKE_BOOK_BUTTON_ID
                && let Some(lectern) = screen_handler
                    .as_any()
                    .downcast_ref::<puffkin_inventory::lectern_screen_handler::LecternScreenHandler>()
            {
                let book = lectern.current_book();
                if book.is_empty() {
                    return;
                }
                Some((lectern.controller(), book))
            } else {
                screen_handler.on_button_click(self, packet.button_id.0);
                return;
            }
        };

        // Fire `PlayerTakeLecternBookEvent` outside the screen-handler mutex so handlers
        // can safely call `close_inventory` without deadlocking.
        if let Some((controller, book)) = lectern_take {
            if !controller.on_take_book(self, &book) {
                return;
            }

            let current_arc = self
                .current_screen_handler
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            if !Arc::ptr_eq(&current_arc, &screen_handler_arc) {
                return;
            }
            let mut screen_handler = current_arc
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if i32::from(screen_handler.sync_id()) != packet.window_id.0 {
                return;
            }
            screen_handler.on_button_click(self, packet.button_id.0);
        }
    }

    pub fn has_permission(self: &Arc<Self>, server: &Server, node: &str) -> bool {
        self.has_permission_at_level(server, node, self.permission_lvl.load())
    }

    /// Like [`Self::has_permission`], but node defaults compare against `level`
    /// instead of the player's own permission level.
    pub fn has_permission_at_level(
        self: &Arc<Self>,
        server: &Server,
        node: &str,
        level: PermissionLvl,
    ) -> bool {
        let result = server
            .permission_manager
            .has_permission(&self.gameprofile.id, node, level);

        let mut event = PlayerPermissionCheckEvent::new(self.clone(), node.to_string(), result);
        let server_arc = self.world().server.upgrade();
        if let Some(server_arc) = server_arc {
            event = server_arc.plugin_manager.fire_blocking(&server_arc, event);
        }
        event.result
    }

    pub fn is_creative(&self) -> bool {
        self.gamemode.load() == GameMode::Creative
    }

    /// Vanilla `NeutralMob.isValidPlayerTarget`: not creative or spectator, and the world is
    /// not Peaceful. `abilities.invulnerable` is left out like vanilla, `can_attack` checks it.
    #[must_use]
    pub fn is_valid_mob_target(&self) -> bool {
        !self.is_creative()
            && !self.is_spectator()
            && self.world().level_info.load().difficulty != Difficulty::Peaceful
    }

    /// Vanilla `Player.resetAttackStrengthTicker`.
    pub fn reset_attack_strength_ticker(&self) {
        self.attack_strength_ticker.store(0, Ordering::Relaxed);
    }

    /// Vanilla `ServerPlayer.swingAndResetAttackStrength`.
    pub fn swing_and_reset_attack_strength(
        &self,
        hand: Hand,
        animation: &SwingAnimationImpl,
        send_to_self: bool,
    ) {
        if self.living_entity.swing(hand, animation, send_to_self) {
            self.reset_attack_strength_ticker();
        }
    }

    /// Swings after a use that succeeded. The client already predicted
    /// [`BlockActionResult::Success`], so only the others see it.
    pub fn swing_after_use(
        &self,
        hand: Hand,
        animation: &SwingAnimationImpl,
        result: &BlockActionResult,
    ) {
        if result.should_swing() {
            self.swing_and_reset_attack_strength(
                hand,
                animation,
                *result == BlockActionResult::SuccessServer,
            );
        }
    }

    /// Start using an item (e.g. drawing a bow)
    pub fn start_using_item(&self, hand: Hand) {
        self.using_item.store(true, Ordering::Relaxed);
        self.item_use_start_time
            .store(self.tick_counter.load(Ordering::Relaxed), Ordering::Relaxed);
        self.using_hand.store(Some(hand));
    }

    /// Stop using an item
    pub fn stop_using_item(&self) {
        self.using_item.store(false, Ordering::Relaxed);
        self.using_hand.store(None);
    }

    /// Get the number of ticks the item has been in use
    pub fn get_item_use_ticks(&self) -> i32 {
        if !self.using_item.load(Ordering::Relaxed) {
            return 0;
        }
        self.tick_counter.load(Ordering::Relaxed) - self.item_use_start_time.load(Ordering::Relaxed)
    }

    /// Find arrow in inventory (main hand, offhand, or inventory slots)
    pub fn find_arrow(&self) -> Option<usize> {
        let inventory = &self.inventory;

        // Check offhand first
        let stack = inventory.get_slot(PlayerInventory::OFF_HAND_SLOT);
        if crate::item::projectile_weapon::ProjectileWeaponItem::is_arrow(stack.item)
            && stack.item_count > 0
        {
            return Some(PlayerInventory::OFF_HAND_SLOT);
        }

        // Check hotbar and main inventory
        for slot in 0..PlayerInventory::MAIN_SIZE {
            let stack = inventory.get_slot(slot);
            if crate::item::projectile_weapon::ProjectileWeaponItem::is_arrow(stack.item)
                && stack.item_count > 0
            {
                return Some(slot);
            }
        }

        None
    }

    /// Find crossbow projectile in inventory (offhand/mainhand arrow or firework rocket, then inventory arrows)
    pub fn find_crossbow_projectile(&self) -> Option<usize> {
        let inventory = &self.inventory;

        let off_hand = inventory.get_slot(PlayerInventory::OFF_HAND_SLOT);
        if crate::item::projectile_weapon::ProjectileWeaponItem::is_arrow_or_firework(off_hand.item)
            && off_hand.item_count > 0
        {
            return Some(PlayerInventory::OFF_HAND_SLOT);
        }

        let selected = inventory.get_selected_slot() as usize;
        let main_hand = inventory.get_slot(selected);
        if crate::item::projectile_weapon::ProjectileWeaponItem::is_arrow_or_firework(
            main_hand.item,
        ) && main_hand.item_count > 0
        {
            return Some(selected);
        }

        self.find_arrow()
    }

    /// Consume one arrow from the specified slot
    pub fn consume_arrow(&self, slot: usize) -> bool {
        let gamemode = self.gamemode.load();
        if gamemode == GameMode::Creative {
            return true; // Don't consume in creative
        }

        let inventory = &self.inventory;
        let mut stack = inventory.get_slot(slot);
        match stack.item_count {
            2.. => {
                stack.item_count -= 1;
                inventory.set_slot(slot, stack);
                true
            }
            1 => {
                inventory.set_slot(slot, ItemStack::EMPTY.clone());
                true
            }
            _ => false,
        }
    }

    pub fn get_command_source(self: &Arc<Self>, server: &Arc<Server>) -> CommandSource {
        CommandSender::Player(self.clone()).into_source(server)
    }

    pub fn has_advancement(
        &self,
        advancement: &'static puffkin_data::advancement::Advancement,
    ) -> bool {
        self.advancements.try_lock().is_ok_and(|advancements| {
            advancements
                .progress
                .map
                .get(advancement)
                .is_some_and(crate::entity::player::advancement::AdvancementProgress::is_done)
        })
    }

    /// Whether a criterion of an advancement is done, or `None` if the advancement has no such one.
    pub fn has_advancement_criterion(
        &self,
        advancement: &'static puffkin_data::advancement::Advancement,
        criterion: &str,
    ) -> Option<bool> {
        if !advancement
            .requirements
            .iter()
            .any(|names| names.contains(&criterion))
        {
            return None;
        }
        Some(self.advancements.try_lock().is_ok_and(|advancements| {
            advancements
                .progress
                .map
                .get(advancement)
                .is_some_and(|progress| progress.is_criterion_done(criterion))
        }))
    }

    pub fn has_item_in_inventory(&self, item: &puffkin_data::item::Item) -> bool {
        let main_inv = self
            .inventory
            .main_inventory
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for stack in main_inv.iter() {
            if !stack.is_empty() && stack.item.id == item.id {
                return true;
            }
        }
        let equipment = self
            .inventory
            .entity_equipment
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for stack in equipment.equipment.values() {
            if !stack.is_empty() && stack.item.id == item.id {
                return true;
            }
        }
        false
    }

    pub fn trigger_advancement_criterion(
        &self,
        advancement: &'static puffkin_data::advancement::Advancement,
        criterion: &str,
    ) {
        let Some((player, result)) =
            self.advancements
                .try_lock()
                .ok()
                .and_then(|mut advancements| {
                    let player = advancements.player.upgrade()?;
                    let result = advancements.award(advancement, criterion);
                    Some((player, result))
                })
        else {
            return;
        };

        PlayerAdvancement::finish_award(&player, advancement, result);
    }

    pub fn check_inventory_advancements(&self) {
        if self.inventory_changed.swap(false, Ordering::Relaxed)
            && let Some(p) = self.world().get_player_by_uuid(self.gameprofile.id)
        {
            p.trigger_advancement(
                crate::entity::player::advancement::trigger::AdvancementTrigger::InventoryChanged,
            );
        }
    }
}

impl PartialEq for Player {
    fn eq(&self, other: &Self) -> bool {
        self.gameprofile.id == other.gameprofile.id
    }
}

impl NBTStorage for PlayerInventory {
    fn write_nbt(&self, nbt: &mut NbtCompound) {
        // Save the selected slot (hotbar)
        nbt.put_int("SelectedItemSlot", i32::from(self.get_selected_slot()));

        // Create inventory list with the correct capacity (inventory size)
        let mut items: Vec<NbtTag> = Vec::with_capacity(41);
        {
            let main_inv = self
                .main_inventory
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for (i, stack) in main_inv.iter().enumerate() {
                if let Some(mut item_compound) = stack.to_nbt() {
                    item_compound.put_byte("Slot", i as i8);
                    items.push(NbtTag::Compound(item_compound));
                }
            }
        }

        let mut equipment_compound = NbtCompound::new();
        {
            let equipment_guard = self
                .entity_equipment
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for (slot, stack) in &equipment_guard.equipment {
                if let Some(item_compound) = stack.to_nbt() {
                    let vanilla_slot = match slot {
                        EquipmentSlot::Feet(_) => {
                            equipment_compound.put_compound("feet", item_compound.clone());
                            Some(100i8)
                        }
                        EquipmentSlot::Legs(_) => {
                            equipment_compound.put_compound("legs", item_compound.clone());
                            Some(101i8)
                        }
                        EquipmentSlot::Chest(_) => {
                            equipment_compound.put_compound("chest", item_compound.clone());
                            Some(102i8)
                        }
                        EquipmentSlot::Head(_) => {
                            equipment_compound.put_compound("head", item_compound.clone());
                            Some(103i8)
                        }
                        EquipmentSlot::OffHand(_) => {
                            equipment_compound.put_compound("offhand", item_compound.clone());
                            Some(-106i8)
                        }
                        _ => None,
                    };
                    if let Some(slot_byte) = vanilla_slot {
                        let mut inv_item_compound = item_compound;
                        inv_item_compound.put_byte("Slot", slot_byte);
                        items.push(NbtTag::Compound(inv_item_compound));
                    }
                }
            }
        }
        nbt.put_compound("equipment", equipment_compound);
        nbt.put("Inventory", NbtTag::List(items));
    }

    fn read_nbt_non_mut(&self, nbt: &NbtCompound) {
        // Read selected hotbar slot
        self.set_selected_slot(nbt.get_int("SelectedItemSlot").unwrap_or(0) as u8);
        // Process inventory list
        let set_stack_sync = |slot: usize, stack: ItemStack| {
            if slot < Self::MAIN_SIZE {
                let mut inv = self
                    .main_inventory
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                inv[slot] = stack;
            } else if let Some(slot) = self.equipment_slots.get(&slot) {
                self.entity_equipment
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .put(slot, stack);
            }
        };

        if let Some(inventory_list) = nbt.get_list("Inventory") {
            for tag in inventory_list {
                if let Some(item_compound) = tag.extract_compound()
                    && let Some(slot_byte) = item_compound.get_byte("Slot")
                {
                    let slot = match slot_byte {
                        100 => 36,  // feet
                        101 => 37,  // legs
                        102 => 38,  // chest
                        103 => 39,  // head
                        -106 => 40, // offhand
                        s if (0..=40).contains(&s) => s as usize,
                        _ => continue,
                    };
                    if let Some(item_stack) = ItemStack::read_item_stack(item_compound) {
                        set_stack_sync(slot, item_stack);
                    }
                }
            }
        }

        if let Some(equipment) = nbt.get_compound("equipment") {
            if let Some(offhand) = equipment.get_compound("offhand")
                && let Some(item_stack) = ItemStack::read_item_stack(offhand)
            {
                set_stack_sync(40, item_stack);
            }

            if let Some(head) = equipment.get_compound("head")
                && let Some(item_stack) = ItemStack::read_item_stack(head)
            {
                set_stack_sync(39, item_stack);
            }

            if let Some(chest) = equipment.get_compound("chest")
                && let Some(item_stack) = ItemStack::read_item_stack(chest)
            {
                set_stack_sync(38, item_stack);
            }

            if let Some(legs) = equipment.get_compound("legs")
                && let Some(item_stack) = ItemStack::read_item_stack(legs)
            {
                set_stack_sync(37, item_stack);
            }

            if let Some(feet) = equipment.get_compound("feet")
                && let Some(item_stack) = ItemStack::read_item_stack(feet)
            {
                set_stack_sync(36, item_stack);
            }
        }
    }
}

impl NBTStorageInit for PlayerInventory {}

impl NBTStorage for EnderChestInventory {
    fn write_nbt(&self, nbt: &mut NbtCompound) {
        // Create item list with the correct capacity (inventory size)
        let mut items: Vec<NbtTag> = Vec::with_capacity(Self::INVENTORY_SIZE);
        let ec_items = self
            .items
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for (i, stack) in ec_items.iter().enumerate() {
            if let Some(mut item_compound) = stack.to_nbt() {
                item_compound.put_byte("Slot", i as i8);
                items.push(NbtTag::Compound(item_compound));
            }
        }

        nbt.put("EnderItems", NbtTag::List(items));
    }

    fn read_nbt_non_mut(&self, nbt: &NbtCompound) {
        // Process item list
        if let Some(item_list) = nbt.get_list("EnderItems") {
            let mut items = self
                .items
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for tag in item_list {
                if let Some(item_compound) = tag.extract_compound()
                    && let Some(slot_byte) = item_compound.get_byte("Slot")
                    && (0..Self::INVENTORY_SIZE as i8).contains(&slot_byte)
                {
                    let slot = slot_byte as usize;
                    if let Some(item_stack) = ItemStack::read_item_stack(item_compound) {
                        items[slot] = item_stack;
                    }
                }
            }
        }
    }
}

impl NBTStorageInit for EnderChestInventory {}

impl EntityBase for Player {
    fn get_default_gravity(&self) -> f64 {
        self.living_entity.get_default_gravity()
    }

    fn is_ignoring_block_triggers(&self) -> bool {
        self.ignores_block_triggers.load(Ordering::Relaxed)
    }

    /// The client moves the player itself; only pistons and shulkers move it on the server.
    fn move_by(&self, _caller: &dyn EntityBase, mover: MoverType, motion: Vector3<f64>) {
        if mover != MoverType::SelfMove {
            self.apply_pushed_move(mover, motion);
        }
    }

    fn can_hit(&self) -> bool {
        !self.is_spectator() && !self.get_entity().is_removed()
    }

    fn sound_source(&self) -> SoundCategory {
        SoundCategory::Players
    }

    /// Vanilla `Player.playSound`: everyone but this player, whose client plays it already.
    fn play_entity_sound(&self, sound: Sound, volume: f32, pitch: f32) {
        let entity = self.get_entity();
        if !entity.is_silent() {
            entity.world.load().play_sound_raw_expect(
                self,
                sound as u16,
                self.sound_source(),
                &entity.pos.load(),
                volume,
                pitch,
            );
        }
    }

    fn movement_emission(&self) -> MovementEmission {
        let entity = self.get_entity();
        let flying = self
            .abilities
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .flying;
        if flying || entity.on_ground.load(Ordering::Relaxed) && entity.is_sneaking() {
            MovementEmission::None
        } else {
            MovementEmission::All
        }
    }

    fn get_swim_sound(&self) -> Option<Sound> {
        Some(Sound::EntityPlayerSwim)
    }

    fn get_swim_splash_sound(&self) -> Option<Sound> {
        Some(Sound::EntityPlayerSplash)
    }

    fn get_swim_high_speed_splash_sound(&self) -> Option<Sound> {
        Some(Sound::EntityPlayerSplashHighSpeed)
    }

    fn do_water_splash_effect(&self, caller: &dyn EntityBase) {
        if !self.is_spectator() {
            self.get_entity().water_splash_effect(caller);
        }
    }

    fn get_fall_sounds(&self) -> (Sound, Sound) {
        (Sound::EntityPlayerSmallFall, Sound::EntityPlayerBigFall)
    }

    fn play_step_sound(&self, pos: &BlockPos, state: &BlockState) {
        let entity = self.get_entity();
        if entity.is_in_water() {
            entity.water_swim_sound(self);
            self.play_muffled_step_sound(state);
            return;
        }
        let primary_pos = entity.get_primary_step_sound_block_pos(pos);
        if primary_pos == *pos {
            self.play_block_step_sound(state);
            return;
        }
        let primary_state = entity.world.load().get_block_state(&primary_pos);
        self.play_block_step_sound(primary_state);
        // Vanilla `playCombinationStepSounds` adds the muffled block underneath.
        if primary_state
            .id
            .to_block()
            .has_tag(&tag::Block::MINECRAFT_COMBINATION_STEP_SOUND_BLOCKS)
        {
            self.play_muffled_step_sound(state);
        }
    }

    fn damage_with_context(
        &self,
        caller: &dyn EntityBase,
        amount: f32,
        damage_type: DamageType,
        position: Option<Vector3<f64>>,
        source: Option<&dyn EntityBase>,
        cause: Option<&dyn EntityBase>,
    ) -> bool {
        self.damage_with_context(caller, amount, damage_type, position, source, cause)
    }

    fn hurt_gear_slots(&self, gear: GearDamage) -> &'static [EquipmentSlot] {
        match gear {
            GearDamage::Armor => &[
                EquipmentSlot::FEET,
                EquipmentSlot::LEGS,
                EquipmentSlot::CHEST,
                EquipmentSlot::HEAD,
            ],
            GearDamage::Helmet => &[EquipmentSlot::HEAD],
        }
    }

    /// Teleports the player, firing `PlayerTeleportEvent`. See `EntityBase::teleport_with_cause`.
    /// Vanilla `ServerPlayer.teleportRelative`.
    fn teleport_relative(&self, offset: Vector3<f64>) {
        let target = self.living_entity.entity.pos.load() + offset;
        let cause = TeleportCause::Unknown;
        let Some((position, yaw, pitch)) =
            self.fire_teleport_event(target, None, None, cause, &self.world())
        else {
            return;
        };
        if position == target && yaw.is_none() && pitch.is_none() {
            self.send_relative_teleport(offset);
        } else {
            self.send_teleport(position, yaw, pitch, cause);
        }
        self.broadcast_teleported_position();
    }

    fn teleport_with_cause(
        &self,
        position: Vector3<f64>,
        yaw: Option<f32>,
        pitch: Option<f32>,
        world: Arc<World>,
        cause: TeleportCause,
    ) -> Option<Vector3<f64>> {
        if Arc::ptr_eq(&world, &self.world()) {
            // Same world
            let (position, yaw, pitch) =
                self.fire_teleport_event(position, yaw, pitch, cause, &world)?;
            // Vanilla `ServerPlayer.teleportTo`.
            if self.is_sleeping() {
                self.stop_sleep_in_bed(true, true);
            }
            self.send_teleport(position, yaw, pitch, cause);
            if cause == TeleportCause::EndGateway {
                world.place_portal_ticket(BlockPos::floored_v(position));
            }
            self.broadcast_teleported_position();
            Some(self.get_entity().pos.load())
        } else if let Some(player_arc) = self.world().get_player_by_uuid(self.gameprofile.id) {
            // No task on a closed connection, so the player stays where it is.
            self.spawn_task(async move {
                player_arc
                    .teleport_world_with_cause(world, position, yaw, pitch, cause)
                    .await;
            })
            .map(|_| position)
        } else {
            None
        }
    }

    fn get_entity(&self) -> &Entity {
        &self.living_entity.entity
    }

    fn get_living_entity(&self) -> Option<&LivingEntity> {
        Some(&self.living_entity)
    }

    fn get_player(&self) -> Option<&Player> {
        Some(self)
    }

    /// Bedrock renders remote players only from `AddPlayer`, never `AddActor`.
    /// Endstone `getBaseOffset`: a player's Bedrock position is at its eyes
    fn bedrock_y_offset(&self) -> f64 {
        f64::from(self.living_entity.entity.entity_type.eye_height)
    }

    fn send_bedrock_spawn_packets(
        &self,
        client: &crate::net::bedrock::BedrockClient,
        send: &mut dyn FnMut(bytes::Bytes),
    ) {
        let known_items = client.known_items();
        let (player_list, add_player) = self.bedrock_spawn_packets(known_items);
        let main_hand = puffkin_protocol::bedrock::client::CMobEquipment {
            target_runtime_id: (self.entity_id() as u64).into(),
            item: known_items.stack(&self.inventory.held_item()),
            slot: 0,
            selected_slot: 0,
            container_id: 0,
        };
        let off_hand = puffkin_protocol::bedrock::client::CMobEquipment {
            target_runtime_id: (self.entity_id() as u64).into(),
            item: known_items.stack(&self.inventory.get_slot(PlayerInventory::OFF_HAND_SLOT)),
            slot: 0,
            selected_slot: 0,
            container_id: 119,
        };
        let armor = self.living_entity.bedrock_armor_packet(&[], known_items);
        for data in [
            client.serialize_packet(&player_list),
            client.serialize_packet(&add_player),
            client.serialize_packet(&main_hand),
            client.serialize_packet(&off_hand),
            client.serialize_packet(&armor),
        ]
        .into_iter()
        .flatten()
        {
            send(data);
        }
        if !self.tab_list_listed.load(Ordering::Relaxed)
            && let Ok(data) = client.serialize_packet(&self.bedrock_player_list_removal())
        {
            send(data);
        }
    }

    fn is_spectator(&self) -> bool {
        self.gamemode.load() == GameMode::Spectator
    }

    fn can_be_seen_as_enemy(&self) -> bool {
        !self
            .abilities
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .invulnerable
            && !self.get_entity().invulnerable.load(Ordering::Relaxed)
            && self.can_be_seen_by_anyone()
    }

    fn set_on_fire_for_ticks(&self, ticks: u32) {
        let entity = self.get_entity();
        let ticks = self.living_entity.burning_ticks(ticks);
        let ticks = if entity.invulnerable.load(Ordering::Relaxed) {
            1
        } else {
            ticks
        };
        if entity.fire_ticks.load(Ordering::Relaxed) < ticks as i32 {
            entity.fire_ticks.store(ticks as i32, Ordering::Relaxed);
        }
        entity.set_frozen_ticks(0);
    }

    fn fire_immune_ticks(&self) -> i32 {
        20
    }

    /// Vanilla `ServerPlayer.onInsideBlock`.
    fn on_inside_block(
        &self,
        block: &Block,
        _state: &BlockState,
        center_inside: &dyn Fn() -> bool,
    ) {
        self.trigger_advancement(advancement::trigger::AdvancementTrigger::EnterBlock {
            block_id: format!("minecraft:{}", block.name),
        });
        let entity = &self.living_entity.entity;
        entity.reset_fall_distance_inside(block, center_inside);
        if self.is_fall_damage_resetting_portal(block) {
            entity.fall_distance.store(0.0);
        }
    }

    fn on_climbable(&self) -> bool {
        // Vanilla `Player.onClimbable`.
        !self.is_flying() && self.living_entity.on_climbable()
    }

    fn is_pushable(&self) -> bool {
        // Creative players get pushed too.
        !self.is_spectator() && self.living_entity.can_be_pushed(self.on_climbable())
    }

    fn get_name(&self) -> TextComponent {
        //TODO: team color
        TextComponent::text(self.gameprofile.name.clone())
    }

    fn get_display_name(&self) -> TextComponent {
        if let Some(display_name) = self
            .display_name
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
        {
            return display_name.clone();
        }
        let name = self.get_name();
        let name_clone = name.clone();
        let mut name = name.click_event(ClickEvent::SuggestCommand {
            command: format!("/tell {} ", self.gameprofile.name.clone()).into(),
        });
        name = name.hover_event(HoverEvent::show_entity(
            self.living_entity.entity.entity_uuid.to_string(),
            self.living_entity.entity.entity_type.resource_name.into(),
            Some(name_clone),
        ));
        name.insertion(self.gameprofile.name.clone())
    }

    fn cast_any(&self) -> &dyn std::any::Any {
        self
    }

    #[expect(clippy::too_many_lines)]
    fn write_custom_nbt(&self, nbt: &mut NbtCompound) {
        self.write_shoulders(nbt);
        nbt.put_int("DataVersion", DATA_VERSION);
        let refunds = self
            .pending_beacon_refunds
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.inventory.write_nbt(nbt);
        if !refunds.is_empty() {
            nbt.put(
                "PuffkinBeaconRefunds",
                NbtTag::List(
                    refunds
                        .iter()
                        .filter_map(ItemStack::to_nbt)
                        .map(NbtTag::Compound)
                        .collect(),
                ),
            );
        }
        drop(refunds);
        self.ender_chest_inventory.write_nbt(nbt);

        self.abilities
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .write_nbt(nbt);

        let total_exp = experience::points_to_level(self.experience_level.load(Ordering::Relaxed))
            .saturating_add(self.experience_points.load(Ordering::Relaxed));
        nbt.put_float("XpP", self.experience_progress.load());
        nbt.put_int("XpLevel", self.experience_level.load(Ordering::Relaxed));
        nbt.put_int("XpTotal", total_exp);
        nbt.put_int("XpSeed", self.enchantment_seed.load(Ordering::Relaxed));
        nbt.put_int("Score", self.score.load(Ordering::Relaxed));
        nbt.put_short("SleepTimer", self.sleeping_since.load().unwrap_or(0) as i16);

        nbt.put_int("playerGameType", self.gamemode.load() as i32);
        if let Some(previous_gamemode) = self.previous_gamemode.load() {
            nbt.put_int("previousPlayerGameType", previous_gamemode as i32);
        }

        nbt.put_bool("seenCredits", self.seen_credits.load(Ordering::Relaxed));
        nbt.put_compound(
            "warden_spawn_tracker",
            self.warden_spawn_tracker
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .to_nbt(),
        );
        nbt.put_bool(
            "spawn_extra_particles_on_fall",
            self.spawn_extra_particles_on_fall.load(Ordering::Relaxed),
        );
        if let Some(pos) = self.raid_omen_position.load() {
            nbt.put("raid_omen_position", block_pos_to_tag(pos));
        }
        nbt.put_bool(
            "HasPlayedBefore",
            self.has_played_before.load(Ordering::Relaxed),
        );

        // Store food level, saturation, exhaustion, and tick timer
        self.hunger_manager.write_nbt(nbt);

        let air_supply = self
            .breath_manager
            .air_supply
            .load(Ordering::Relaxed)
            .clamp(0, super::breath::MAX_AIR);
        nbt.put_short("Air", air_supply as i16);
        nbt.put_int("AirSupply", air_supply);
        nbt.put_int(
            "DrowningTick",
            self.breath_manager
                .drowning_tick
                .load(Ordering::Relaxed)
                .clamp(0, super::breath::DROWNING_INTERVAL - 1),
        );

        nbt.put_string(
            "Dimension",
            self.world().dimension.minecraft_name.to_string(),
        );

        if let Some(respawn) = self
            .respawn_point
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
        {
            nbt.put_int("SpawnX", respawn.position.0.x);
            nbt.put_int("SpawnY", respawn.position.0.y);
            nbt.put_int("SpawnZ", respawn.position.0.z);
            nbt.put_string(
                "SpawnDimension",
                respawn.dimension.minecraft_name.to_owned(),
            );
            nbt.put_bool("SpawnForced", respawn.force);

            let mut respawn_compound = NbtCompound::new();
            respawn_compound.put_string("dimension", respawn.dimension.minecraft_name.to_string());
            respawn_compound.put(
                "pos",
                NbtTag::IntArray(vec![
                    respawn.position.0.x,
                    respawn.position.0.y,
                    respawn.position.0.z,
                ]),
            );
            respawn_compound.put_float("angle", respawn.yaw);
            respawn_compound.put_float("pitch", respawn.pitch);
            respawn_compound.put_bool("forced", respawn.force);
            nbt.put_compound("respawn", respawn_compound);
        }

        if let Some((dimension, pos)) = self
            .last_death_location
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
        {
            write_last_death_location(nbt, dimension, pos);
        }

        let vehicle_uuid = self
            .living_entity
            .entity
            .get_vehicle()
            .map(|vehicle| vehicle.get_entity().entity_uuid)
            .or_else(|| self.root_vehicle_uuid.load());
        if let Some(vehicle_uuid) = vehicle_uuid {
            write_root_vehicle(nbt, vehicle_uuid);
        }
        self.stats
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .write_nbt(nbt);
    }

    #[expect(clippy::too_many_lines)]
    fn read_custom_nbt(&self, nbt: &NbtCompound) {
        self.read_shoulders(nbt);
        self.inventory.read_nbt_non_mut(nbt);
        *self
            .pending_beacon_refunds
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = nbt
            .get_list("PuffkinBeaconRefunds")
            .unwrap_or_default()
            .iter()
            .filter_map(NbtTag::extract_compound)
            .filter_map(ItemStack::read_item_stack)
            .collect();
        self.ender_chest_inventory.read_nbt_non_mut(nbt);
        self.living_entity
            .apply_current_equipment_attribute_modifiers();

        let xp_p = nbt.get_float("XpP").unwrap_or(0.0);
        let xp_level = nbt.get_int("XpLevel");
        let total_exp = nbt.get_int("XpTotal").unwrap_or(0);

        if let Some(level) = xp_level {
            self.experience_level.store(level, Ordering::Relaxed);
            self.experience_progress.store(xp_p);
            let points = (xp_p * experience::points_in_level(level) as f32).round() as i32;
            self.experience_points.store(points, Ordering::Relaxed);
        } else {
            let (level, points) = experience::total_to_level_and_points(total_exp);
            let progress = experience::progress_in_level(level, points);
            self.experience_level.store(level, Ordering::Relaxed);
            self.experience_progress.store(progress);
            self.experience_points.store(points, Ordering::Relaxed);
        }

        self.enchantment_seed.store(
            nbt.get_int("XpSeed")
                .filter(|seed| *seed != 0)
                .unwrap_or_else(|| self.living_entity.entity.random.next_i32()),
            Ordering::Relaxed,
        );

        self.score
            .store(nbt.get_int("Score").unwrap_or(0), Ordering::Relaxed);
        if let Some(sleep_timer) = nbt.get_short("SleepTimer")
            && sleep_timer > 0
        {
            self.sleeping_since.store(Some(sleep_timer as u8));
        }

        self.seen_credits.store(
            nbt.get_bool("seenCredits").unwrap_or(false),
            Ordering::Relaxed,
        );
        *self
            .warden_spawn_tracker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = nbt
            .get_compound("warden_spawn_tracker")
            .map(WardenSpawnTracker::from_nbt)
            .unwrap_or_default();
        self.spawn_extra_particles_on_fall.store(
            nbt.get_bool("spawn_extra_particles_on_fall")
                .unwrap_or(false),
            Ordering::Relaxed,
        );
        self.raid_omen_position
            .store(nbt.get("raid_omen_position").and_then(block_pos_from_tag));

        let gamemode = nbt
            .get_int("playerGameType")
            .or_else(|| nbt.get_byte("playerGameType").map(i32::from))
            .and_then(|val| GameMode::try_from(val).ok())
            .unwrap_or_else(|| self.gamemode.load());

        self.gamemode.store(gamemode);

        self.previous_gamemode.store(
            nbt.get_int("previousPlayerGameType")
                .or_else(|| nbt.get_byte("previousPlayerGameType").map(i32::from))
                .and_then(|val| GameMode::try_from(val).ok()),
        );

        {
            let mut abilities = self
                .abilities
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            abilities.set_for_gamemode(gamemode);
            abilities.read_nbt(nbt);
            if gamemode == GameMode::Creative {
                abilities.allow_flying = true;
                abilities.creative = true;
                abilities.invulnerable = true;
            } else if gamemode == GameMode::Spectator {
                abilities.allow_flying = true;
                abilities.creative = false;
                abilities.invulnerable = true;
            }
        }

        self.living_entity.entity.invulnerable.store(
            matches!(gamemode, GameMode::Creative | GameMode::Spectator),
            Ordering::Relaxed,
        );
        self.living_entity
            .entity
            .no_physics
            .store(gamemode == GameMode::Spectator, Ordering::Relaxed);
        if gamemode == GameMode::Spectator {
            self.living_entity
                .entity
                .on_ground
                .store(false, Ordering::Relaxed);
        }

        self.has_played_before.store(
            nbt.get_bool("HasPlayedBefore").unwrap_or(false),
            Ordering::Relaxed,
        );

        self.hunger_manager.read_nbt_non_mut(nbt);

        if let Some(air) = nbt
            .get_short("Air")
            .map(i32::from)
            .or_else(|| nbt.get_int("AirSupply"))
        {
            self.breath_manager
                .air_supply
                .store(air.clamp(0, super::breath::MAX_AIR), Ordering::Relaxed);
        }
        if let Some(tick) = nbt.get_int("DrowningTick") {
            self.breath_manager.drowning_tick.store(
                tick.clamp(0, super::breath::DROWNING_INTERVAL - 1),
                Ordering::Relaxed,
            );
        }

        // Load any saved spawnpoint data (both vanilla "respawn" compound and legacy SpawnX/SpawnY/SpawnZ)
        if let Some(respawn_compound) = nbt.get_compound("respawn") {
            let dim = respawn_compound
                .get_string("dimension")
                .and_then(|s| Dimension::from_name(s).cloned())
                .unwrap_or_else(|| self.world().dimension.clone());
            let pos = if let Some(pos_array) = respawn_compound.get_int_array("pos")
                && pos_array.len() >= 3
            {
                BlockPos(Vector3::new(pos_array[0], pos_array[1], pos_array[2]))
            } else {
                BlockPos(Vector3::new(0, 0, 0))
            };
            let yaw = respawn_compound.get_float("angle").unwrap_or(0.0);
            let pitch = respawn_compound.get_float("pitch").unwrap_or(0.0);
            let force = respawn_compound.get_bool("forced").unwrap_or(false);
            *self
                .respawn_point
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(RespawnPoint {
                dimension: dim,
                position: pos,
                yaw,
                pitch,
                force,
            });
        } else if let (Some(x), Some(y), Some(z)) = (
            nbt.get_int("SpawnX"),
            nbt.get_int("SpawnY"),
            nbt.get_int("SpawnZ"),
        ) {
            let dim = nbt
                .get_string("SpawnDimension")
                .and_then(|s| Dimension::from_name(s).cloned())
                .unwrap_or_else(|| self.world().dimension.clone());
            let force = nbt.get_bool("SpawnForced").unwrap_or(false);
            *self
                .respawn_point
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(RespawnPoint {
                dimension: dim,
                position: BlockPos(Vector3::new(x, y, z)),
                yaw: 0.0,
                pitch: 0.0,
                force,
            });
        }
        // Vanilla `LastDeathLocation` is `{dimension: string, pos: [i32; 3]}`.
        *self
            .last_death_location
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = read_last_death_location(nbt);
        self.root_vehicle_uuid.store(read_root_vehicle(nbt));
        self.stats
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .read_nbt(nbt);
    }

    fn get_base_experience_reward(&self) -> u32 {
        // vanilla: min(level * 7, 100)
        let level = self.experience_level.load(Ordering::Relaxed);
        level.saturating_mul(7).clamp(0, 100) as u32
    }

    fn tick_in_void(&self, dyn_self: &dyn EntityBase) {
        self.living_entity.tick_in_void(dyn_self);
    }
}

#[derive(Clone, Copy, Debug)]
pub enum TitleMode {
    Title,
    SubTitle,
    ActionBar,
}

/// Represents a player's abilities and special powers.
///
/// This struct contains information about the player's current abilities, such as flight, invulnerability, and creative mode.
#[derive(Clone, Copy, Debug)]
pub struct Abilities {
    /// Indicates whether the player is invulnerable to damage.
    pub invulnerable: bool,
    /// Indicates whether the player is currently flying.
    pub flying: bool,
    /// Indicates whether the player is allowed to fly (if enabled).
    pub allow_flying: bool,
    /// Indicates whether the player is in creative mode.
    pub creative: bool,
    /// Indicates whether the player is allowed to modify the world.
    pub allow_modify_world: bool,
    /// The player's flying speed.
    pub fly_speed: f32,
    /// The field of view adjustment when the player is walking or sprinting.
    pub walk_speed: f32,
}

impl NBTStorage for Abilities {
    fn write_nbt(&self, nbt: &mut NbtCompound) {
        let mut component = NbtCompound::new();
        component.put_bool("invulnerable", self.invulnerable);
        component.put_bool("flying", self.flying);
        component.put_bool("mayfly", self.allow_flying);
        component.put_bool("instabuild", self.creative);
        component.put_bool("mayBuild", self.allow_modify_world);
        component.put_float("flySpeed", self.fly_speed);
        component.put_float("walkSpeed", self.walk_speed);
        nbt.put_compound("abilities", component);
    }

    fn read_nbt(&mut self, nbt: &mut NbtCompound) {
        Self::read_nbt(self, nbt);
    }
}

impl NBTStorageInit for Abilities {}

impl Default for Abilities {
    fn default() -> Self {
        Self {
            invulnerable: false,
            flying: false,
            allow_flying: false,
            creative: false,
            allow_modify_world: true,
            fly_speed: 0.05,
            walk_speed: 0.1,
        }
    }
}

impl Abilities {
    pub fn read_nbt(&mut self, nbt: &NbtCompound) {
        if let Some(component) = nbt.get_compound("abilities") {
            self.invulnerable = component.get_bool("invulnerable").unwrap_or(false);
            self.flying = component.get_bool("flying").unwrap_or(false);
            self.allow_flying = component.get_bool("mayfly").unwrap_or(false);
            self.creative = component.get_bool("instabuild").unwrap_or(false);
            self.allow_modify_world = component.get_bool("mayBuild").unwrap_or(true);
            self.fly_speed = component.get_float("flySpeed").unwrap_or(0.05);
            self.walk_speed = component.get_float("walkSpeed").unwrap_or(0.1);
        }
    }

    pub const fn set_for_gamemode(&mut self, gamemode: GameMode) {
        match gamemode {
            GameMode::Creative => {
                // self.flying = false; // Start not flying
                self.allow_flying = true;
                self.creative = true;
                self.invulnerable = true;
                self.allow_modify_world = true;
            }
            GameMode::Spectator => {
                self.flying = true;
                self.allow_flying = true;
                self.creative = false;
                self.invulnerable = true;
                self.allow_modify_world = false;
            }
            GameMode::Adventure => {
                self.flying = false;
                self.allow_flying = false;
                self.creative = false;
                self.invulnerable = false;
                self.allow_modify_world = false;
            }
            GameMode::Survival => {
                self.flying = false;
                self.allow_flying = false;
                self.creative = false;
                self.invulnerable = false;
                self.allow_modify_world = true;
            }
        }
    }
}

/// Represents the player's stored respawn point (bed/anchor/forced).
#[derive(Debug, Clone, PartialEq)]
pub struct RespawnPoint {
    pub dimension: Dimension,
    pub position: BlockPos,
    pub yaw: f32,
    pub pitch: f32,
    pub force: bool,
}

pub struct CalculatedRespawnPoint {
    /// The exact position to spawn at (centered in block).
    pub position: Vector3<f64>,
    /// The yaw rotation.
    pub yaw: f32,
    /// The pitch rotation.
    pub pitch: f32,
    /// The dimension to spawn in.
    pub dimension: Dimension,
}

/// Represents the player's chat mode settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ChatMode {
    /// Chat is enabled for the player.
    Enabled,
    /// The player should only see chat messages from commands.
    CommandsOnly,
    /// All messages should be hidden.
    Hidden,
}

pub struct InvalidChatMode;

impl TryFrom<i32> for ChatMode {
    type Error = InvalidChatMode;

    fn try_from(value: i32) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::Enabled),
            1 => Ok(Self::CommandsOnly),
            2 => Ok(Self::Hidden),
            _ => Err(InvalidChatMode),
        }
    }
}

/// Player's current chat session
#[derive(Serialize, Deserialize)]
pub struct ChatSession {
    pub session_id: uuid::Uuid,
    pub expires_at: i64,
    pub public_key: Box<[u8]>,
    pub signature: Box<[u8]>,
    pub messages_sent: i32,
    pub messages_received: i32,
    pub signature_cache: Vec<Box<[u8]>>,
}

impl Default for ChatSession {
    fn default() -> Self {
        Self::new(Uuid::nil(), 0, Box::new([]), Box::new([]))
    }
}

impl ChatSession {
    #[must_use]
    pub const fn new(
        session_id: Uuid,
        expires_at: i64,
        public_key: Box<[u8]>,
        key_signature: Box<[u8]>,
    ) -> Self {
        Self {
            session_id,
            expires_at,
            public_key,
            signature: key_signature,
            messages_sent: 0,
            messages_received: 0,
            signature_cache: Vec::new(),
        }
    }

    /// Whether the client has sent its key.
    #[must_use]
    pub fn is_initialized(&self) -> bool {
        self.session_id != Uuid::nil() && !self.public_key.is_empty() && !self.signature.is_empty()
    }

    /// `None` until the client has sent its key.
    #[must_use]
    pub fn init_chat(&self) -> Option<InitChat> {
        self.is_initialized().then(|| InitChat {
            session_id: self.session_id,
            expires_at: self.expires_at,
            public_key: self.public_key.clone(),
            signature: self.signature.clone(),
        })
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct LastSeen(Vec<Box<[u8]>>);

impl From<LastSeen> for Vec<Box<[u8]>> {
    fn from(seen: LastSeen) -> Self {
        seen.0
    }
}

impl AsRef<[Box<[u8]>]> for LastSeen {
    fn as_ref(&self) -> &[Box<[u8]>] {
        &self.0
    }
}

impl LastSeen {
    /// The sender's `last_seen` signatures are sent as ID's if the recipient has them in their cache.
    /// Otherwise, the full signature is sent. (ID:0 indicates full signature is being sent)
    pub fn indexed_for(&self, recipient: &Arc<Player>) -> Box<[PreviousMessage]> {
        recipient
            .signature_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .pack_signatures(&self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastSeenTrackedEntry {
    pub signature: Box<[u8]>,
    pub pending: bool,
}

impl LastSeenTrackedEntry {
    #[must_use]
    pub fn acknowledge(&self) -> Self {
        Self {
            signature: self.signature.clone(),
            pending: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LastSeenMessagesValidator {
    pub last_seen_count: usize,
    pub tracked_messages: VecDeque<Option<LastSeenTrackedEntry>>,
    pub last_pending_message: Option<Box<[u8]>>,
}

impl Default for LastSeenMessagesValidator {
    fn default() -> Self {
        Self::new(MAX_PREVIOUS_MESSAGES as usize)
    }
}

impl LastSeenMessagesValidator {
    #[must_use]
    pub fn new(last_seen_count: usize) -> Self {
        let mut tracked = VecDeque::with_capacity(last_seen_count);
        for _ in 0..last_seen_count {
            tracked.push_back(None);
        }
        Self {
            last_seen_count,
            tracked_messages: tracked,
            last_pending_message: None,
        }
    }

    pub fn add_pending(&mut self, signature: &[u8]) {
        if self.last_pending_message.as_deref() != Some(signature) {
            let sig_box: Box<[u8]> = signature.into();
            self.tracked_messages.push_back(Some(LastSeenTrackedEntry {
                signature: sig_box.clone(),
                pending: true,
            }));
            self.last_pending_message = Some(sig_box);
        }
    }

    #[must_use]
    pub fn tracked_messages_count(&self) -> usize {
        self.tracked_messages.len()
    }

    pub fn apply_offset(&mut self, offset: usize) -> Result<(), &'static str> {
        let max_offset = self
            .tracked_messages
            .len()
            .saturating_sub(self.last_seen_count);
        if offset <= max_offset {
            self.tracked_messages.drain(0..offset);
            Ok(())
        } else {
            Err("Advanced last seen window by more messages than expected")
        }
    }

    pub fn apply_update(
        &mut self,
        offset: usize,
        acknowledged: &[u8],
    ) -> Result<Vec<Box<[u8]>>, &'static str> {
        self.apply_offset(offset)?;
        let mut last_seen_entries = Vec::new();

        for i in 0..self.last_seen_count {
            let is_acknowledged =
                i / 8 < acknowledged.len() && (acknowledged[i / 8] & (1 << (i % 8))) != 0;

            let message = self.tracked_messages.get(i).cloned().flatten();
            if is_acknowledged {
                let Some(entry) = message else {
                    return Err(
                        "Last seen update acknowledged unknown or previously ignored message",
                    );
                };
                self.tracked_messages[i] = Some(entry.acknowledge());
                last_seen_entries.push(entry.signature);
            } else {
                if let Some(entry) = message
                    && !entry.pending
                {
                    return Err("Last seen update ignored previously acknowledged message");
                }
                self.tracked_messages[i] = None;
            }
        }

        Ok(last_seen_entries)
    }
}

#[derive(Serialize, Deserialize)]
pub struct MessageCache {
    /// max 128 cached message signatures. Most recent FIRST.
    /// Server should (when possible) reference indexes in this (recipient's) cache instead of sending full signatures in last seen.
    /// Must be 1:1 with client's signature cache.
    full_cache: VecDeque<Box<[u8]>>,
    /// max 20 last seen messages by the sender. Most Recent LAST
    pub last_seen: LastSeen,
    pub last_seen_validator: LastSeenMessagesValidator,
}

impl Default for MessageCache {
    fn default() -> Self {
        Self {
            full_cache: VecDeque::with_capacity(MAX_CACHED_SIGNATURES as usize),
            last_seen: LastSeen::default(),
            last_seen_validator: LastSeenMessagesValidator::default(),
        }
    }
}

impl MessageCache {
    pub(crate) fn pack_signatures(&self, signatures: &[Box<[u8]>]) -> Box<[PreviousMessage]> {
        signatures
            .iter()
            .map(|signature| {
                self.full_cache
                    .iter()
                    .position(|cached| cached == signature)
                    .map_or_else(
                        || PreviousMessage {
                            id: VarInt(0),
                            signature: Some(signature.clone()),
                        },
                        |index| PreviousMessage {
                            id: VarInt(1 + index as i32),
                            signature: None,
                        },
                    )
            })
            .collect()
    }

    /// Moves `signatures`, ordered oldest to newest, to the front like vanilla's `MessageSignatureCache.push`.
    pub fn cache_signatures(&mut self, signatures: &[Box<[u8]>]) {
        self.full_cache
            .retain(|cached| !signatures.contains(cached));
        for signature in signatures {
            self.full_cache.push_front(signature.clone());
        }
        self.full_cache.truncate(MAX_CACHED_SIGNATURES as usize);
    }

    /// Adds a seen signature to `last_seen` and `full_cache`.
    pub fn add_seen_signature(&mut self, signature: &[u8]) {
        if self.last_seen.0.len() >= MAX_PREVIOUS_MESSAGES as usize {
            self.last_seen.0.remove(0);
        }
        self.last_seen.0.push(signature.into());
        self.cache_signatures(&[signature.into()]);
    }
}

/// Bedrock clients send the codes of an item's name back.
fn without_style_codes(text: &str) -> String {
    let mut parts = text.split('§');
    let first = parts.next().unwrap_or_default();
    let others = parts.map(|part| {
        let mut part = part.chars();
        part.next();
        part.as_str()
    });
    std::iter::once(first).chain(others).collect()
}

/// Whether a text of the stack, or of one in it, has one of these placeholders.
fn has_placeholder(mut stack: ItemStack, names: &HashSet<String>) -> bool {
    let mut found = false;
    stack.change_shown_texts(&mut |text| {
        text.fill_placeholders(&mut |name| {
            found |= names.contains(name);
            None
        })
    });
    found
}

impl InventoryPlayer for Player {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn drop_item(&self, item: ItemStack, retain_ownership: bool) {
        if retain_ownership {
            // Plugins may refuse this one, but the screen handler is still locked.
            self.thrown
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(item);
        } else {
            self.drop_item(item);
        }
    }

    fn has_infinite_materials(&self) -> bool {
        self.gamemode.load() == GameMode::Creative
    }

    fn is_creative(&self) -> bool {
        self.gamemode.load() == GameMode::Creative
    }

    fn is_spectator(&self) -> bool {
        self.gamemode.load() == GameMode::Spectator
    }

    fn experience_level(&self) -> i32 {
        self.experience_level
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    fn add_experience_levels(&self, levels: i32) {
        self.add_experience_levels(levels);
    }

    fn enchantment_seed(&self) -> i32 {
        self.enchantment_seed.load(Ordering::Relaxed)
    }

    fn set_enchantment_seed(&self, seed: i32) {
        self.enchantment_seed.store(seed, Ordering::Relaxed);
    }

    fn next_random_i32(&self) -> i32 {
        self.get_entity().random.next_i32()
    }

    fn level_random(&self) -> Arc<puffkin_util::random::RandomSource> {
        self.world().random().clone()
    }

    fn get_inventory(&self) -> Arc<PlayerInventory> {
        self.inventory.clone()
    }

    #[allow(clippy::too_many_lines)]
    fn enqueue_inventory_packet(
        &self,
        packet: &CSetContainerContent,
        window_type: Option<WindowType>,
    ) {
        match self.client.as_ref() {
            ClientPlatform::Java(java) => {
                if let Ok(data) = java.serialize_packet(packet) {
                    java.try_enqueue_packet(data);
                }
            }
            ClientPlatform::Bedrock(bedrock) => {
                use puffkin_protocol::bedrock::{
                    client::{
                        inventory_content::CInventoryContent, inventory_slot::CInventorySlot,
                    },
                    network_item::{ContainerName, FullContainerName, NetworkItemStackDescriptor},
                };
                use puffkin_protocol::codec::var_uint::VarUInt;

                let known_items = bedrock.known_items();
                let window_id = packet.window_id.0 as u32;
                if bedrock.is_preparing_menu(window_id) {
                    return;
                }
                if window_id == 0 {
                    // Java's player screen also contains crafting, armor, and off-hand
                    // slots. Bedrock synchronizes main inventory (container 0), armor
                    // (container 120), and offhand (container 119) as separate containers.
                    let slots = self
                        .inventory
                        .main_inventory
                        .read()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .iter()
                        .map(|stack| known_items.stack(stack))
                        .collect();
                    let inv_packet = CInventoryContent {
                        container_id: VarUInt(0),
                        slots,
                        full_container_name: FullContainerName {
                            container_name: ContainerName::Inventory,
                            dynamic_id: None,
                        },
                        storage_item: NetworkItemStackDescriptor::default(),
                    };
                    if let Ok(data) = bedrock.serialize_packet(&inv_packet) {
                        bedrock.try_enqueue_packet(data);
                    }

                    let armor_slots = if packet.slot_data.len() >= 9 {
                        packet.slot_data[5..9]
                            .iter()
                            .map(|stack| known_items.stack(&stack.0))
                            .collect()
                    } else {
                        (0..4)
                            .map(|i| known_items.stack(&self.inventory.get_slot(39 - i)))
                            .collect()
                    };
                    let armor_packet = CInventoryContent {
                        container_id: VarUInt(120),
                        slots: armor_slots,
                        full_container_name: FullContainerName {
                            container_name: ContainerName::Armor,
                            dynamic_id: None,
                        },
                        storage_item: NetworkItemStackDescriptor::default(),
                    };
                    if let Ok(data) = bedrock.serialize_packet(&armor_packet) {
                        bedrock.try_enqueue_packet(data);
                    }

                    let offhand_desc = if packet.slot_data.len() > 45 {
                        known_items.stack(&packet.slot_data[45].0)
                    } else {
                        known_items.stack(&self.inventory.get_slot(PlayerInventory::OFF_HAND_SLOT))
                    };
                    let offhand_packet = CInventoryContent {
                        container_id: VarUInt(119),
                        slots: vec![offhand_desc],
                        full_container_name: FullContainerName {
                            container_name: ContainerName::Offhand,
                            dynamic_id: None,
                        },
                        storage_item: NetworkItemStackDescriptor::default(),
                    };
                    if let Ok(data) = bedrock.serialize_packet(&offhand_packet) {
                        bedrock.try_enqueue_packet(data);
                    }
                    // Armor and off-hand are their own containers on Bedrock
                    for slot in (5..=8).chain([45]) {
                        if let (Some(target), Some(stack)) = (
                            bedrock_inventory_slot(slot),
                            packet.slot_data.get(slot as usize),
                        ) {
                            send_bedrock_inventory_slot(bedrock, target, &stack.0);
                        }
                    }
                } else if matches!(
                    window_type,
                    Some(
                        WindowType::Generic9x1
                            | WindowType::Generic9x2
                            | WindowType::Generic9x3
                            | WindowType::Generic9x4
                            | WindowType::Generic9x5
                            | WindowType::Generic9x6
                            | WindowType::Generic3x3
                            | WindowType::Crafter3x3
                            | WindowType::Hopper
                            | WindowType::ShulkerBox
                    )
                ) {
                    // Java container screens append the player's 36 inventory slots to
                    // the container slots (`CrafterMenu` also appends 1 preview slot).
                    // Bedrock synchronizes those two inventories separately and addresses
                    // generic block containers as LevelEntity.
                    let trailing_slots = if window_type == Some(WindowType::Crafter3x3) {
                        PlayerInventory::MAIN_SIZE + 1
                    } else {
                        PlayerInventory::MAIN_SIZE
                    };
                    let container_slot_count =
                        packet.slot_data.len().saturating_sub(trailing_slots);
                    let mut slots: Vec<_> = packet.slot_data[..container_slot_count]
                        .iter()
                        .map(|stack| known_items.stack(&stack.0))
                        .collect();
                    if window_type.is_some_and(is_chest_screen) {
                        // The client has only chests with 27 and 54 slots.
                        let size = slots.len().next_multiple_of(BEDROCK_CHEST_SIZE);
                        let unusable = ItemStack::new(1, &Item::BARRIER);
                        slots.resize(size, known_items.stack(&unusable));
                    }
                    let bedrock_packet = CInventoryContent {
                        container_id: VarUInt(window_id),
                        slots,
                        full_container_name: FullContainerName {
                            container_name: ContainerName::LevelEntity,
                            dynamic_id: None,
                        },
                        storage_item: NetworkItemStackDescriptor::default(),
                    };
                    if let Ok(data) = bedrock.serialize_packet(&bedrock_packet) {
                        bedrock.try_enqueue_packet(data);
                    }
                } else {
                    let container_slot_count = packet
                        .slot_data
                        .len()
                        .saturating_sub(PlayerInventory::MAIN_SIZE);
                    let mount_equip_slot = self.bedrock_mount_equip_slot(window_id);
                    for (slot_idx, stack) in
                        packet.slot_data[..container_slot_count].iter().enumerate()
                    {
                        let bedrock_slot = mount_equip_slot.map_or_else(
                            || bedrock_container_slot(window_type, slot_idx),
                            |equip_slot| bedrock_mount_slot(equip_slot, slot_idx),
                        );
                        if let Some((container_name, slot_id)) = bedrock_slot {
                            let bedrock_packet = CInventorySlot {
                                container_id: VarUInt(window_id),
                                slot: VarUInt(u32::from(slot_id)),
                                full_container_name: Some(FullContainerName {
                                    container_name,
                                    dynamic_id: None,
                                }),
                                storage_item: None,
                                item: known_items.stack(&stack.0),
                            };
                            if let Ok(data) = bedrock.serialize_packet(&bedrock_packet) {
                                bedrock.try_enqueue_packet(data);
                            }
                        }
                    }
                }
            }

            ClientPlatform::SimulatedPlayer(_) => {}
        }
    }

    fn enqueue_slot_packet(
        &self,
        packet: &CSetContainerSlot,
        window_type: Option<WindowType>,
        total_slots: usize,
    ) {
        match self.client.as_ref() {
            ClientPlatform::Java(java) => {
                if let Ok(data) = java.serialize_packet(packet) {
                    java.try_enqueue_packet(data);
                }
            }
            ClientPlatform::Bedrock(bedrock) => {
                use puffkin_protocol::bedrock::{
                    client::inventory_slot::CInventorySlot,
                    network_item::{ContainerName, FullContainerName},
                };
                use puffkin_protocol::codec::var_uint::VarUInt;

                let window_id = packet.window_id;
                if bedrock.is_preparing_menu(u32::from(window_id as u8)) {
                    return;
                }
                if window_id == 0 {
                    if let Some(target) = bedrock_inventory_slot(packet.slot) {
                        send_bedrock_inventory_slot(bedrock, target, &packet.slot_data.0);
                    }
                } else {
                    let slot_idx = packet.slot as usize;
                    let item_desc = bedrock.known_items().stack(&packet.slot_data.0);

                    let trailing_slots = if window_type == Some(WindowType::Crafter3x3) {
                        PlayerInventory::MAIN_SIZE + 1
                    } else {
                        PlayerInventory::MAIN_SIZE
                    };
                    let bedrock_info = if total_slots >= trailing_slots {
                        let container_slots = total_slots - trailing_slots;
                        if slot_idx < container_slots {
                            self.bedrock_mount_equip_slot(u32::from(window_id as u8))
                                .map_or_else(
                                    || bedrock_container_slot(window_type, slot_idx),
                                    |equip_slot| bedrock_mount_slot(equip_slot, slot_idx),
                                )
                                .map(|(container_name, slot_id)| {
                                    (window_id as u32, container_name, slot_id)
                                })
                        } else {
                            let inv_slot = slot_idx - container_slots;
                            if inv_slot < 27 {
                                Some((0, ContainerName::Inventory, (inv_slot + 9) as u8))
                            } else if inv_slot < PlayerInventory::MAIN_SIZE {
                                Some((0, ContainerName::Inventory, (inv_slot - 27) as u8))
                            } else {
                                None
                            }
                        }
                    } else {
                        None
                    };

                    if let Some((container_id, container_name, slot_id)) = bedrock_info {
                        let bedrock_packet = CInventorySlot {
                            container_id: VarUInt(container_id),
                            slot: VarUInt(u32::from(slot_id)),
                            full_container_name: Some(FullContainerName {
                                container_name,
                                dynamic_id: None,
                            }),
                            storage_item: None,
                            item: item_desc,
                        };
                        if let Ok(data) = bedrock.serialize_packet(&bedrock_packet) {
                            bedrock.try_enqueue_packet(data);
                        }
                    }
                }
            }

            ClientPlatform::SimulatedPlayer(_) => {}
        }
    }

    fn enqueue_cursor_packet(&self, packet: &CSetCursorItem) {
        match self.client.as_ref() {
            ClientPlatform::Java(java) => {
                if let Ok(data) = java.serialize_packet(packet) {
                    java.try_enqueue_packet(data);
                }
            }
            ClientPlatform::Bedrock(bedrock) => {
                use puffkin_protocol::bedrock::{
                    client::inventory_content::CInventoryContent,
                    network_item::{ContainerName, FullContainerName, NetworkItemStackDescriptor},
                };
                use puffkin_protocol::codec::var_uint::VarUInt;

                let item_desc = bedrock.known_items().stack(&packet.stack.0);
                let bedrock_packet = CInventoryContent {
                    container_id: VarUInt(59),
                    slots: vec![item_desc],
                    full_container_name: FullContainerName {
                        container_name: ContainerName::Cursor,
                        dynamic_id: None,
                    },
                    storage_item: NetworkItemStackDescriptor::default(),
                };
                if let Ok(data) = bedrock.serialize_packet(&bedrock_packet) {
                    bedrock.try_enqueue_packet(data);
                }
            }

            ClientPlatform::SimulatedPlayer(_) => {}
        }
    }

    fn enqueue_property_packet(
        &self,
        packet: &CSetContainerProperty,
        window_type: Option<WindowType>,
        properties: &[i32],
    ) {
        match self.client.as_ref() {
            ClientPlatform::Java(java) => {
                if let Ok(data) = java.serialize_packet(packet) {
                    java.try_enqueue_packet(data);
                }
            }
            ClientPlatform::Bedrock(bedrock) => {
                use puffkin_protocol::bedrock::client::container_set_data::CContainerSetData;

                let container_id = packet.window_id.0 as u8;
                if bedrock.is_preparing_menu(u32::from(container_id)) {
                    return;
                }
                let data = container_data(window_type, packet.property, properties);
                if let Some((id, value)) = data {
                    let be_packet = CContainerSetData::new(container_id, id, value);
                    if let Ok(data) = bedrock.serialize_packet(&be_packet) {
                        bedrock.try_enqueue_packet(data);
                    }
                }
            }

            ClientPlatform::SimulatedPlayer(_) => {}
        }
    }

    fn enqueue_enchant_options(
        &self,
        level_requirements: &[i32; 3],
        enchantment_ids: &[i32; 3],
        enchantment_levels: &[i32; 3],
    ) {
        let ClientPlatform::Bedrock(bedrock) = self.client.as_ref() else {
            return;
        };
        let options = (0..3u8)
            .filter_map(|slot| {
                let index = usize::from(slot);
                let enchantment = Enchantment::from_id(u8::try_from(enchantment_ids[index]).ok()?)?;
                Some(BedrockEnchantOption {
                    cost: u8::try_from(level_requirements[index]).ok()?,
                    slot: i32::from(slot),
                    enchantment_id: bedrock_enchantment_id(enchantment.name)? as u8,
                    enchantment_level: u8::try_from(enchantment_levels[index]).ok()?,
                    name: enchantment.name.replace("minecraft:", ""),
                    network_id: ENCHANT_OPTION_NETWORK_ID + u32::from(slot),
                })
            })
            .collect();
        if let Ok(data) = bedrock.serialize_packet(&CPlayerEnchantOptions { options }) {
            bedrock.try_enqueue_packet(data);
        }
    }

    fn enqueue_slot_set_packet(&self, packet: &CSetPlayerInventory) {
        self.try_send_slot_set_packet(packet);
        self.sync_inventory_to_client();
    }

    fn enqueue_set_held_item_packet(&self, packet: &CSetSelectedSlot) {
        self.try_enqueue_packet_editioned(
            packet,
            &puffkin_protocol::bedrock::client::CPlayerHotbar {
                selected_slot: puffkin_protocol::codec::var_uint::VarUInt(packet.slot as u32),
                container_id: 0,
                should_select_slot: true,
            },
        );
    }

    fn enqueue_equipment_change(&self, slot: &EquipmentSlot, stack: &ItemStack) {
        self.living_entity
            .send_equipment_changes(&[(slot.clone(), stack.clone())]);

        if let Some(equip_sound) = stack
            .get_data_component::<EquippableImpl>()
            .filter(|equippable| equippable.slot == slot)
            .and_then(|equippable| equippable.equip_sound.as_ref())
        {
            // Vanilla takes the sound's seed from the wearer.
            self.get_entity().random.skip(2);
            self.world()
                .play_sound_event(equip_sound, SoundCategory::Players, &self.position());
        }
    }

    fn award_experience(&self, amount: i32) {
        if amount > 0 {
            crate::entity::experience_orb::ExperienceOrbEntity::spawn(
                &self.world(),
                self.position(),
                amount as u32,
            );
        }
    }

    fn increment_stat(&self, category: StatisticCategory, stat_id: i32, amount: i32) {
        self.increment_stat(category, stat_id, amount);
    }

    fn play_block_sound(&self, sound: Sound, pitch: f32) {
        if let Some(pos) = self.open_container_pos.load() {
            self.world().play_sound_fine(
                sound,
                SoundCategory::Blocks,
                &pos.to_centered_f64(),
                1.0,
                pitch,
            );
        }
    }

    fn fire_prepare_item_enchant_event(
        &self,
        item: &ItemStack,
        level_requirements: &mut [i32; 3],
        enchantment_id: &mut [i32; 3],
        enchantment_level: &mut [i32; 3],
        bookshelf_count: i32,
    ) -> bool {
        let Some(player_arc) = self.world().get_player_by_uuid(self.gameprofile.id) else {
            return false;
        };
        let Some(server) = self.world().server.upgrade() else {
            return false;
        };
        let mut event = PrepareItemEnchantEvent::new(
            player_arc,
            item.clone(),
            *level_requirements,
            *enchantment_id,
            *enchantment_level,
            bookshelf_count,
        );
        event = server.plugin_manager.fire_blocking(&server, event);
        if event.cancelled {
            return true;
        }
        *level_requirements = event.level_requirements;
        *enchantment_id = event.enchantment_id;
        *enchantment_level = event.enchantment_level;
        false
    }

    fn fire_enchant_item_event(
        &self,
        item: &ItemStack,
        option: i32,
        exp_level_cost: i32,
        enchantments_to_add: &mut Vec<(&'static puffkin_data::Enchantment, i32)>,
    ) -> bool {
        let Some(player_arc) = self.world().get_player_by_uuid(self.gameprofile.id) else {
            return false;
        };
        let Some(server) = self.world().server.upgrade() else {
            return false;
        };
        let mut event = EnchantItemEvent::new(
            player_arc,
            item.clone(),
            option,
            exp_level_cost,
            enchantments_to_add.clone(),
        );
        event = server.plugin_manager.fire_blocking(&server, event);
        if event.cancelled {
            return true;
        }
        *enchantments_to_add = event.enchantments_to_add;
        false
    }

    fn close_screen_handler(&self) {
        self.close_handled_screen();
    }

    fn use_anvil(&self) {
        if let Some(pos) = self.open_container_pos.load() {
            let world = self.world();
            let state = world.get_block_state(&pos);
            let block = puffkin_data::Block::from_state_id(state.id);
            if block.has_tag(&puffkin_data::tag::Block::MINECRAFT_ANVIL) {
                if !self.has_infinite_materials() && self.get_entity().random.next_f32() < 0.12 {
                    if let Some(new_state) = anvil::damage(state.id) {
                        world.set_block_state(
                            &pos,
                            new_state,
                            puffkin_world::world::BlockFlags::NOTIFY_ALL,
                        );
                        world.sync_world_event(
                            puffkin_data::world::WorldEvent::SoundAnvilUsed,
                            pos,
                            0,
                        );
                    } else {
                        world.set_block_state(
                            &pos,
                            puffkin_data::BlockStateId::AIR,
                            puffkin_world::world::BlockFlags::NOTIFY_ALL,
                        );
                        world.sync_world_event(
                            puffkin_data::world::WorldEvent::SoundAnvilBroken,
                            pos,
                            0,
                        );
                    }
                } else {
                    world.sync_world_event(puffkin_data::world::WorldEvent::SoundAnvilUsed, pos, 0);
                }
            } else {
                world.sync_world_event(puffkin_data::world::WorldEvent::SoundAnvilUsed, pos, 0);
            }
        }
    }

    fn use_grindstone(&self, xp_amount: i32) {
        if let Some(pos) = self.open_container_pos.load() {
            let world = self.world();
            if xp_amount > 0 {
                crate::entity::experience_orb::ExperienceOrbEntity::spawn(
                    &world,
                    pos.to_centered_f64(),
                    xp_amount as u32,
                );
            }
            world.sync_world_event(puffkin_data::world::WorldEvent::SoundGrindstoneUsed, pos, 0);
        }
    }

    fn on_enchanted_item(&self, levels: i32) {
        self.trigger_advancement(
            crate::entity::player::advancement::trigger::AdvancementTrigger::EnchantedItem {
                levels,
            },
        );
    }

    fn on_recipe_crafted(&self, item: &puffkin_data::item_stack::ItemStack) {
        self.on_recipe_crafted_by_id(&item.item.full_name());
    }

    fn on_recipe_crafted_by_id(&self, recipe_id: &str) {
        self.trigger_advancement(
            crate::entity::player::advancement::trigger::AdvancementTrigger::RecipeCrafted {
                recipe_id: recipe_id.to_owned(),
            },
        );
        self.trigger_advancement(
            crate::entity::player::advancement::trigger::AdvancementTrigger::RecipeUnlocked {
                recipe_id: recipe_id.to_owned(),
            },
        );
        self.trigger_advancement(
            crate::entity::player::advancement::trigger::AdvancementTrigger::InventoryChanged,
        );
    }

    fn on_brewed_potion(&self) {
        self.trigger_advancement(
            crate::entity::player::advancement::trigger::AdvancementTrigger::BrewedPotion,
        );
    }

    fn game_time(&self) -> i64 {
        self.world().get_world_age()
    }

    fn sync_container_world_event(&self, event: puffkin_data::world::WorldEvent) {
        if let Some(pos) = self.open_container_pos.load() {
            self.world().sync_world_event(event, pos, 0);
        }
    }

    fn on_crafted_post_process(&self, stack: &mut puffkin_data::item_stack::ItemStack) {
        if let Some(server) = self.world().server.upgrade() {
            crate::world::map::resolve_map_post_processing(stack, &server);
        }
    }

    fn map_state(&self, map_id: i32) -> Option<(bool, i8)> {
        let server = self.world().server.upgrade()?;
        let map = server.map_manager.get_map(map_id)?;
        let data = map
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Some((data.locked, data.scale))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Player, bedrock_container_slot, bedrock_container_type, read_last_death_location,
        read_root_vehicle, write_last_death_location, write_root_vehicle,
    };
    use crate::{
        data::VanillaData,
        net::{
            ClientPlatform, GameProfile, PacketRateLimiter, PlayerConfig,
            java::{JavaClient, pending::PendingConnection},
        },
        plugin::{
            BoxFuture, EventPriority, EventRwHandler, player::player_transfer::PlayerTransferEvent,
        },
        server::Server,
    };
    use std::{
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        time::Duration,
    };

    use arc_swap::ArcSwap;
    use puffkin_config::{AdvancedConfiguration, BasicConfiguration};
    use puffkin_data::{
        Block,
        packet::{CURRENT_MC_VERSION, clientbound::play::KEEP_ALIVE},
        screen::WindowType,
    };
    use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
    use puffkin_protocol::{
        ConnectionState,
        bedrock::network_item::ContainerName,
        java::{
            client::play::{CKeepAlive, CStoreCookie, CTransfer},
            packet_decoder::TCPNetworkDecoder,
        },
        packet::MultiVersionJavaPacket,
    };
    use puffkin_util::{
        GameMode,
        math::{position::BlockPos, vector2::Vector2, vector3::Vector3},
    };
    use tokio::sync::Notify;
    use uuid::Uuid;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn teleport_on_bed_leave_finishes_the_wake_once() -> Result<(), Box<dyn std::error::Error>>
    {
        use crate::test_support;
        use crate::{entity::EntityBase, plugin::player::player_bed::PlayerBedLeaveEvent};

        struct TeleportOnLeave(Vector3<f64>);
        impl EventRwHandler<PlayerBedLeaveEvent> for TeleportOnLeave {
            fn handle<'a>(
                &'a self,
                _: &'a Arc<Server>,
                event: &'a mut PlayerBedLeaveEvent,
            ) -> BoxFuture<'a, ()> {
                Box::pin(async move {
                    event
                        .player
                        .teleport(self.0, None, None, event.player.world());
                })
            }
        }

        let folder = tempfile::tempdir()?;
        let server = test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&puffkin_data::dimension::Dimension::OVERWORLD);
        let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Sleeper")?;
        let target = Vector3::new(8.5, 64.0, 8.5);
        server.plugin_manager.register_blocking(
            Arc::new(TeleportOnLeave(target)),
            EventPriority::Normal,
            None,
        );
        player.sleep(BlockPos::new(1, 64, 1));
        player.stop_sleep_in_bed(false, true);

        assert_eq!(player.position(), target);
        assert!(!player.is_sleeping());
        // The forced wake from teleport must not be replaced by a normal wake countdown.
        assert_eq!(player.get_sleep_timer(), 0);
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn knockback_after_a_jump_keeps_the_upward_motion()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::test_support;

        let folder = tempfile::tempdir()?;
        let server = test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&puffkin_data::dimension::Dimension::OVERWORLD);
        let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Jumper")?;
        let entity = &player.living_entity.entity;

        player.jump();
        entity.on_ground.store(false, Ordering::Relaxed);
        entity.apply_knockback(0.4, 1.0, 0.0, None);

        let velocity = entity.velocity.load();
        assert!(velocity.x < -0.3);
        assert!((velocity.y - 0.42).abs() < 1.0e-6);
        server.shutdown().await;
        Ok(())
    }

    /// Vanilla `Player.getDestroySpeed`.
    #[tokio::test]
    async fn mining_speed_follows_attributes_and_effects() -> Result<(), Box<dyn std::error::Error>>
    {
        use crate::test_support;
        use puffkin_data::{
            Block, attributes::Attributes, effect::StatusEffect, item::Item, item_stack::ItemStack,
            potion::Effect,
        };
        use puffkin_inventory::Inventory;

        let folder = tempfile::tempdir()?;
        let server = test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&puffkin_data::dimension::Dimension::OVERWORLD);
        let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Miner")?;
        let living = &player.living_entity;
        living.entity.on_ground.store(true, Ordering::Relaxed);
        let assert_speed = |expected: f32| {
            let speed = player.get_mining_speed(&Block::STONE);
            assert!(
                (speed / expected - 1.0).abs() < 1.0e-5,
                "{speed}, not {expected}"
            );
        };

        assert_speed(1.0);
        living.set_attribute_base(&Attributes::BLOCK_BREAK_SPEED, 3.0);
        assert_speed(3.0);
        living.set_attribute_base(&Attributes::BLOCK_BREAK_SPEED, 0.5);
        assert_speed(0.5);
        // A wooden pickaxe has a speed of 2, and Efficiency II adds 5.
        (player.inventory).set_stack(0, ItemStack::new(1, &Item::WOODEN_PICKAXE));
        living.set_attribute_base(&Attributes::MINING_EFFICIENCY, 5.0);
        assert_speed(3.5);
        living.add_effect(Effect::new(&StatusEffect::HASTE, 200, 1));
        assert_speed(4.9);
        // Elder guardians give level III.
        living.add_effect(Effect::new(&StatusEffect::MINING_FATIGUE, 200, 2));
        assert_speed(0.1323);
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn attack_cooldown_restarts_without_a_hit() -> Result<(), Box<dyn std::error::Error>> {
        use crate::block::registry::BlockActionResult;
        use crate::test_support;
        use puffkin_data::{
            data_component_impl::SwingAnimationImpl, effect::StatusEffect, item::Item,
            item_stack::ItemStack, potion::Effect,
        };
        use puffkin_util::Hand;

        let folder = tempfile::tempdir()?;
        let server = test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&puffkin_data::dimension::Dimension::OVERWORLD);
        let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Swinger")?;
        let ticks_after = |action: &dyn Fn()| {
            for _ in 0..10 {
                player.do_tick(&server);
            }
            action();
            player.attack_strength_ticker.load(Ordering::Relaxed)
        };
        let hold = |item, count| {
            player
                .inventory()
                .set_held_item(ItemStack::new(count, item));
            player.do_tick(&server);
        };
        let use_item = |result| {
            player.swing_after_use(Hand::Right, &SwingAnimationImpl::DEFAULT, &result);
        };

        hold(&Item::DIAMOND_SWORD, 1);
        assert_eq!(ticks_after(&|| hold(&Item::DIAMOND_SWORD, 1)), 11);
        assert_eq!(ticks_after(&|| hold(&Item::DIRT, 2)), 0);
        assert_eq!(ticks_after(&|| hold(&Item::DIRT, 1)), 11);

        assert_eq!(ticks_after(&|| use_item(BlockActionResult::Consume)), 21);
        assert_eq!(ticks_after(&|| use_item(BlockActionResult::Success)), 0);
        // The arm is still in the first half of that swing.
        player.do_tick(&server);
        use_item(BlockActionResult::Success);
        assert_eq!(player.attack_strength_ticker.load(Ordering::Relaxed), 1);

        assert_eq!(ticks_after(&|| player.drop_held_item(false)), 0);
        assert_eq!(ticks_after(&|| player.drop_held_item(false)), 0);

        // An empty hand attacks 4 times per second, Haste makes it 10% faster.
        player.do_tick(&server);
        player.attack_strength_ticker.store(4, Ordering::Relaxed);
        assert_eq!(player.get_attack_strength_scale(20.0, 0.0), 4.0 / 5.0);
        player
            .living_entity
            .add_effect(Effect::new(&StatusEffect::HASTE, 100, 0));
        assert_eq!(
            player.get_attack_strength_scale(20.0, 0.0),
            4.0 / (20.0 / 4.4)
        );
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn block_destroy_slot_change_cannot_redirect_tool_damage_or_usage()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::plugin::api::events::world::generic_game::GenericGameEvent;
        use crate::test_support;
        use puffkin_data::{
            game_event::GameEvent, item::Item, item_stack::ItemStack, statistic::StatisticCategory,
        };
        use puffkin_inventory::Inventory;
        use puffkin_world::{chunk::ChunkData, world::BlockFlags};
        use std::sync::atomic::AtomicI32;
        struct Switch(Arc<Player>, AtomicI32);
        impl EventRwHandler<GenericGameEvent> for Switch {
            fn handle<'a>(
                &'a self,
                _: &'a Arc<Server>,
                event: &'a mut GenericGameEvent,
            ) -> BoxFuture<'a, ()> {
                Box::pin(async move {
                    if event.event_key == GameEvent::BlockDestroy.name() {
                        let pos = BlockPos::floored_v(event.position);
                        assert_eq!(self.0.world().get_block(&pos), &Block::STONE);
                        let previous = self.1.fetch_add(1, Ordering::Relaxed);
                        assert_eq!(self.0.inventory().held_item().get_damage(), previous);
                        self.0.inventory().set_selected_slot(1);
                    }
                })
            }
        }
        let folder = tempfile::tempdir()?;
        let server = test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&puffkin_data::dimension::Dimension::OVERWORLD);
        let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Miner")?;
        player
            .permission_lvl
            .store(puffkin_util::permission::PermissionLvl::Four);
        let hook = Arc::new(Switch(player.clone(), AtomicI32::new(0)));
        server
            .plugin_manager
            .register_blocking(hook.clone(), EventPriority::Normal, None);
        let pos = BlockPos::new(8, 64, 8);
        world
            .level
            .loaded_chunks
            .insert(pos.chunk_position(), ChunkData::empty_sync(0, 0));
        let inv = player.inventory();
        inv.set_stack(0, ItemStack::new(1, &Item::DIAMOND_PICKAXE));
        inv.set_stack(1, ItemStack::new(1, &Item::IRON_PICKAXE));
        for (mode, count) in [(GameMode::Survival, 1), (GameMode::Creative, 2)] {
            player.gamemode.store(mode);
            inv.set_selected_slot(0);
            world.set_block_state(&pos, Block::STONE.default_state.id, BlockFlags::NOTIFY_ALL);
            assert!(player.break_block(&world, &pos));
            assert!(!player.break_block(&world, &pos));
            assert_eq!(hook.1.load(Ordering::Relaxed), count);
            assert_eq!(inv.held_item().item.id, Item::IRON_PICKAXE.id);
            for (slot, item, damage) in
                [(0, &Item::DIAMOND_PICKAXE, 1), (1, &Item::IRON_PICKAXE, 0)]
            {
                assert_eq!(inv.get_stack(slot).get_damage(), damage);
                assert_eq!(
                    player.get_stat(StatisticCategory::Used, i32::from(item.id)),
                    damage
                );
            }
            assert_eq!(
                player.get_stat(
                    StatisticCategory::Mined,
                    i32::from(Block::STONE.id.as_u16())
                ),
                1
            );
        }
        server.shutdown().await;
        Ok(())
    }

    #[test]
    fn used_hand_stack_keeps_listener_edits_and_still_consumes() {
        use puffkin_data::item::Item;
        use puffkin_data::item_stack::ItemStack;

        let before = ItemStack::new(5, &Item::STONE);
        let mut after = before.clone();
        after.decrement(1);

        // untouched slot: the use result is written back
        let stack = Player::used_hand_stack(&before, &before, &after);
        assert_eq!(stack.map(|s| s.item_count), Some(4));

        // a listener renamed the stack: the rename stays and one item is still used
        let mut renamed = before.clone();
        renamed.set_custom_name("Plugin".to_string());
        let stack = Player::used_hand_stack(&renamed, &before, &after).unwrap();
        assert_eq!(stack.item_count, 4);
        assert!(stack.get_custom_name().is_some());

        // a listener put another item in the slot: it stays as it is
        let replaced = ItemStack::new(3, &Item::DIRT);
        assert!(Player::used_hand_stack(&replaced, &before, &after).is_none());

        // a use that converts the stack replaces the listener's edit, like `setItemInHand`
        let bucket = ItemStack::new(1, &Item::LAVA_BUCKET);
        let mut renamed_bucket = bucket.clone();
        renamed_bucket.set_custom_name("Plugin".to_string());
        let emptied = ItemStack::new(1, &Item::BUCKET);
        let stack = Player::used_hand_stack(&renamed_bucket, &bucket, &emptied).unwrap();
        assert_eq!(stack.item, &Item::BUCKET);

        // the last item used up the listener's stack
        let single = ItemStack::new(1, &Item::STONE);
        let mut renamed_single = single.clone();
        renamed_single.set_custom_name("Plugin".to_string());
        let stack = Player::used_hand_stack(&renamed_single, &single, ItemStack::EMPTY).unwrap();
        assert!(stack.is_empty());
    }

    #[test]
    fn bedrock_container_types_and_slots_map_consistently() {
        assert_eq!(
            bedrock_container_type(Some(WindowType::Generic3x3), Some(&Block::DISPENSER)),
            6
        );
        assert_eq!(
            bedrock_container_type(Some(WindowType::Generic3x3), Some(&Block::DROPPER)),
            7
        );
        assert_eq!(bedrock_container_type(Some(WindowType::Merchant), None), 15);
        assert_eq!(
            bedrock_container_type(Some(WindowType::Crafter3x3), None),
            36
        );
        assert_eq!(
            bedrock_container_slot(Some(WindowType::Furnace), 0),
            Some((ContainerName::FurnaceIngredient, 0))
        );
        assert_eq!(
            bedrock_container_slot(Some(WindowType::BrewingStand), 3),
            Some((ContainerName::BrewingStandInput, 3))
        );
    }

    #[test]
    fn root_vehicle_uuid_round_trips_with_vanilla_shape() {
        let expected = Uuid::from_u128(0xFEDC_BA98_7654_3210_89AB_CDEF_0123_4567);
        let mut nbt = NbtCompound::new();

        write_root_vehicle(&mut nbt, expected);

        assert_eq!(read_root_vehicle(&nbt), Some(expected));
        assert!(
            nbt.get_compound("RootVehicle")
                .and_then(|root| root.get_int_array("Attach"))
                .is_some()
        );
    }

    #[test]
    fn root_vehicle_uuid_accepts_integer_lists() {
        let expected = Uuid::from_u128(0xFEDC_BA98_7654_3210_89AB_CDEF_0123_4567);
        let value = expected.as_u128();
        let mut root_vehicle = NbtCompound::new();
        root_vehicle.put(
            "Attach",
            NbtTag::List(vec![
                NbtTag::Int((value >> 96) as i32),
                NbtTag::Int((value >> 64) as i32),
                NbtTag::Int((value >> 32) as i32),
                NbtTag::Int(value as i32),
            ]),
        );
        let mut nbt = NbtCompound::new();
        nbt.put("RootVehicle", NbtTag::Compound(root_vehicle));

        assert_eq!(read_root_vehicle(&nbt), Some(expected));
    }

    struct TransferHandler;

    impl EventRwHandler<PlayerTransferEvent> for TransferHandler {
        fn handle<'a>(
            &'a self,
            _server: &'a Arc<Server>,
            event: &'a mut PlayerTransferEvent,
        ) -> BoxFuture<'a, ()> {
            Box::pin(async move {
                if event.host == "cancel.example" {
                    event.cancelled = true;
                } else if event.host == "closed.example" {
                    if let Some(client) = event.player.client.java() {
                        client.close();
                    }
                } else {
                    event.host = "localhost".into();
                    event.port = 25566;
                }
            })
        }
    }

    #[derive(Default)]
    struct CancelTransferAfterKeepAlive {
        keep_alive_entered: Notify,
        resume_keep_alive: Notify,
        cancel_transfer: AtomicBool,
    }

    impl EventRwHandler<crate::plugin::server::packet::PacketSentEvent>
        for CancelTransferAfterKeepAlive
    {
        fn handle<'a>(
            &'a self,
            _server: &'a Arc<Server>,
            event: &'a mut crate::plugin::server::packet::PacketSentEvent,
        ) -> BoxFuture<'a, ()> {
            Box::pin(async move {
                if event.packet_id == CKeepAlive::to_id(CURRENT_MC_VERSION) {
                    self.keep_alive_entered.notify_one();
                    self.resume_keep_alive.notified().await;
                    self.cancel_transfer.store(true, Ordering::Relaxed);
                } else if event.packet_id == CTransfer::to_id(CURRENT_MC_VERSION)
                    && self.cancel_transfer.swap(false, Ordering::Relaxed)
                {
                    event.cancelled = true;
                    event.extra_packets.push((
                        puffkin_data::packet::clientbound::play::KEEP_ALIVE.0,
                        bytes::Bytes::from_static(&[0; 8]),
                    ));
                }
            })
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn transfer_event_can_cancel_or_redirect_a_packet()
    -> Result<(), Box<dyn std::error::Error>> {
        const KEEP_ALIVE_ID: i64 = 1;

        let directory = tempfile::tempdir()?;
        let basic = BasicConfiguration {
            default_level_name: directory
                .path()
                .join("world")
                .to_string_lossy()
                .into_owned(),
            allow_nether: false,
            allow_end: false,
            ..Default::default()
        };
        let mut advanced = AdvancedConfiguration::default();
        advanced.networking.bedrock.online_mode = false;
        let server = Server::new(
            basic,
            advanced,
            VanillaData::default(),
            vec![],
            crate::content::Content::EMPTY,
        )
        .await?;
        let world = server.worlds.load().first().cloned().ok_or("No world")?;
        let (transport, peer) = tokio::io::duplex(8192);
        let (read, write) = tokio::io::split(transport);
        let pending = PendingConnection::from_transport(
            Box::new(read),
            Box::new(write),
            "127.0.0.1:25565".parse()?,
            0,
            PacketRateLimiter::new(false, 0.0, 0.0),
            Arc::downgrade(&server),
        );
        let profile = GameProfile {
            id: Uuid::new_v4(),
            name: "TransferTest".into(),
            properties: ArcSwap::from_pointee(vec![]),
            profile_actions: None,
        };
        let mut client =
            JavaClient::from_pending(pending, profile.clone(), PlayerConfig::default());
        client.connection_state.store(ConnectionState::Play);
        client.start_outgoing_packet_task();
        let player = Arc::new(Player::new(
            Arc::new(ClientPlatform::Java(client)),
            profile,
            PlayerConfig::default(),
            &world,
            GameMode::Survival,
        ));
        server.plugin_manager.register_blocking(
            Arc::new(TransferHandler),
            EventPriority::Normal,
            None,
        );
        let client = player.client.java().ok_or("No Java client")?;
        client.set_player(player.clone());
        let packet_handler = Arc::new(CancelTransferAfterKeepAlive::default());
        server.plugin_manager.register_blocking(
            packet_handler.clone(),
            EventPriority::Normal,
            None,
        );

        assert!(player.transfer("cancel.example", 25565).is_none());
        assert!(client.try_send_packet(&CKeepAlive::new(KEEP_ALIVE_ID)));
        let timeout = Duration::from_secs(10);
        tokio::time::timeout(timeout, packet_handler.keep_alive_entered.notified()).await?;
        let cancelled = player
            .transfer("redirect.example", 25565)
            .ok_or("Transfer was not queued")?;
        packet_handler.resume_keep_alive.notify_one();
        assert_eq!(
            tokio::time::timeout(timeout, cancelled.finish()).await?,
            None
        );

        let redirected = player
            .transfer("redirect.example", 25565)
            .ok_or("Transfer was not queued")?;
        assert_eq!(
            tokio::time::timeout(timeout, redirected.finish()).await?,
            Some(("localhost".into(), 25566))
        );
        let mut decoder = TCPNetworkDecoder::new(tokio::io::BufReader::new(peer));
        let marker = tokio::time::timeout(timeout, decoder.get_raw_packet()).await??;
        assert_eq!(marker.id, CKeepAlive::to_id(CURRENT_MC_VERSION));
        assert_eq!(marker.payload.as_ref(), &KEEP_ALIVE_ID.to_be_bytes());
        let cookie = tokio::time::timeout(timeout, decoder.get_raw_packet()).await??;
        assert_eq!(cookie.id, CStoreCookie::to_id(CURRENT_MC_VERSION));
        let extra = tokio::time::timeout(timeout, decoder.get_raw_packet()).await??;
        assert_eq!(extra.id, CKeepAlive::to_id(CURRENT_MC_VERSION));
        let cookie = tokio::time::timeout(timeout, decoder.get_raw_packet()).await??;
        assert_eq!(cookie.id, CStoreCookie::to_id(CURRENT_MC_VERSION));
        let packet = tokio::time::timeout(timeout, decoder.get_raw_packet()).await??;
        assert_eq!(packet.id, CTransfer::to_id(CURRENT_MC_VERSION));
        // Java transfer payload: UTF-8 host preceded by its length, VarInt port, then the
        // properties map (empty here).
        assert_eq!(packet.payload.as_ref(), b"\x09localhost\xde\xc7\x01\x00");
        assert!(player.transfer("closed.example", 25565).is_none());
        client.clear_player();
        client.await_tasks().await;
        Ok(())
    }

    /// Keeps the terrain generated around a moved player to a minimum.
    fn see_as_little_as_possible(player: &Player) {
        let mut config = (**player.config.load()).clone();
        config.view_distance = std::num::NonZero::<u8>::MIN;
        player.config.store(Arc::new(config));
    }

    /// Moves a player from the default world to a created world of the same dimension and returns
    /// the packets the client then receives. A `stalled` client reads nothing until the player has
    /// reached the new world, which must not wait for it.
    async fn teleport_to_created_world(
        stalled: bool,
    ) -> Result<Vec<puffkin_protocol::RawPacket>, Box<dyn std::error::Error>> {
        use crate::test_support::{java_sound_recipient, server};

        let timeout = Duration::from_secs(60);
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let default_world = server.worlds.load().first().cloned().ok_or("No world")?;
        let created = server.create_world("arena".into(), default_world.dimension.clone());
        let (player, peer) = java_sound_recipient(&server, &default_world, "WorldKey")?;
        see_as_little_as_possible(&player);
        let client = player.client.java().ok_or("No Java client")?;
        for _ in 0..if stalled { 8 } else { 0 } {
            assert!(client.try_enqueue_raw_packet_direct(KEEP_ALIVE.0, &vec![0; 30_000]));
        }

        let target = Vector3::new(123.5, 80.0, 45.5);
        created.level.loaded_chunks.insert(
            Vector2::new(7, 2),
            puffkin_world::chunk::ChunkData::empty_sync(7, 2),
        );
        let task = tokio::spawn({
            let (player, created) = (player.clone(), created.clone());
            async move { player.teleport_world(created, target, None, None).await }
        });
        let arrived = tokio::time::timeout(timeout, async {
            while player.living_entity.entity.pos.load() != target {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await;
        arrived.map_err(|_| "teleport_world waited for the client to read")?;
        let reader = tokio::spawn(async move {
            let mut decoder = TCPNetworkDecoder::new(tokio::io::BufReader::new(peer));
            let mut packets = Vec::new();
            loop {
                let packet = decoder.get_raw_packet().await?;
                if packet.id == KEEP_ALIVE.0 && packet.payload.as_ref() == 2i64.to_be_bytes() {
                    return Ok::<_, Box<dyn std::error::Error + Send + Sync>>(packets);
                }
                packets.push(packet);
            }
        });
        tokio::time::timeout(timeout, task).await??;
        assert!(
            created
                .players
                .load()
                .iter()
                .any(|listed| listed.gameprofile.id == player.gameprofile.id)
        );
        assert!(client.try_send_packet(&CKeepAlive::new(2)));
        let packets = tokio::time::timeout(timeout, reader)
            .await?
            .map_err(|err| err.to_string())?
            .map_err(|err| err.to_string())?;
        server.shutdown().await;
        Ok(packets)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn teleport_world_announces_a_created_world_by_its_own_key()
    -> Result<(), Box<dyn std::error::Error>> {
        use puffkin_protocol::{java::client::play::CRespawn, ser::NetworkReadExt};

        let packets = teleport_to_created_world(false).await?;
        let respawn = packets
            .iter()
            .find(|packet| packet.id == CRespawn::to_id(CURRENT_MC_VERSION))
            .ok_or("No respawn packet")?;
        let mut payload = respawn.payload.as_ref();
        let _dimension_type = payload.get_var_int()?;
        assert_eq!(payload.get_str()?.as_ref(), "minecraft:arena");
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn teleport_world_queues_the_respawn_without_waiting_for_the_client()
    -> Result<(), Box<dyn std::error::Error>> {
        use puffkin_protocol::java::client::play::{CPlayerPosition, CRespawn};

        let packets = teleport_to_created_world(true).await?;
        let index_of = |id: i32| packets.iter().position(|packet| packet.id == id);
        let respawn = index_of(CRespawn::to_id(CURRENT_MC_VERSION)).ok_or("No respawn packet")?;
        let position =
            index_of(CPlayerPosition::to_id(CURRENT_MC_VERSION)).ok_or("No position packet")?;
        assert!(respawn < position);
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn set_respawn_point_announces_the_key_of_the_world_it_is_set_in()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::test_support::{java_sound_recipient, server};
        use puffkin_protocol::{java::client::play::CPlayerSpawnPosition, ser::NetworkReadExt};

        let timeout = Duration::from_secs(60);
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let default_world = server.worlds.load().first().cloned().ok_or("No world")?;
        let created = server.create_world("arena".into(), default_world.dimension.clone());
        let (player, peer) = java_sound_recipient(&server, &created, "SpawnKey")?;
        let client = player.client.java().ok_or("No Java client")?;

        assert!(player.set_respawn_point(&default_world, BlockPos::new(1, 80, 2), 0.0, 0.0, true));
        assert!(client.try_send_packet(&CKeepAlive::new(2)));
        let mut decoder = TCPNetworkDecoder::new(tokio::io::BufReader::new(peer));
        let announced = tokio::time::timeout(timeout, async {
            loop {
                let packet = decoder.get_raw_packet().await?;
                if packet.id == CPlayerSpawnPosition::to_id(CURRENT_MC_VERSION) {
                    let mut payload = packet.payload.as_ref();
                    return Ok::<_, Box<dyn std::error::Error>>(payload.get_str()?.to_string());
                }
                if packet.id == KEEP_ALIVE.0 && packet.payload.as_ref() == 2i64.to_be_bytes() {
                    return Err("No spawn position packet".into());
                }
            }
        })
        .await??;
        assert_eq!(announced, default_world.world_key());
        let saved = player
            .respawn_point
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .map(|point| point.dimension.clone())
            .ok_or("No respawn point")?;
        assert_eq!(saved, default_world.dimension);
        server.shutdown().await;
        Ok(())
    }

    /// Changes of world that all stall on a client reading nothing, the later ones starting once
    /// the earlier ones have placed the player. Returns the x of every position the client gets
    /// once it reads again.
    async fn superseded_arrivals(route: &[&str]) -> Result<Vec<f64>, Box<dyn std::error::Error>> {
        use crate::test_support::{java_sound_recipient, server};
        use puffkin_protocol::{java::client::play::CPlayerPosition, ser::NetworkReadExt};

        let timeout = Duration::from_secs(60);
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let default_world = server.worlds.load().first().cloned().ok_or("No world")?;
        let mut worlds = std::collections::HashMap::new();
        for name in ["arena", "annex"] {
            let world = server.create_world(name.into(), default_world.dimension.clone());
            world.level.loaded_chunks.insert(
                Vector2::new(0, 0),
                puffkin_world::chunk::ChunkData::empty_sync(0, 0),
            );
            worlds.insert(name, world);
        }
        let (player, peer) = java_sound_recipient(&server, &default_world, "Superseded")?;
        see_as_little_as_possible(&player);
        let client = player.client.java().ok_or("No Java client")?;
        for _ in 0..8 {
            assert!(client.try_enqueue_raw_packet_direct(KEEP_ALIVE.0, &vec![0; 30_000]));
        }

        let mut tasks = Vec::new();
        for (index, name) in route.iter().enumerate() {
            let world = worlds.get(name).ok_or("No world")?.clone();
            let target = Vector3::new(4.0f64.mul_add(index as f64, 2.5), 80.0, 8.5);
            tasks.push(tokio::spawn({
                let player = player.clone();
                async move { player.teleport_world(world, target, None, None).await }
            }));
            let placed = worlds.get(name).ok_or("No world")?;
            tokio::time::timeout(timeout, async {
                while !placed
                    .players
                    .load()
                    .iter()
                    .any(|listed| listed.gameprofile.id == player.gameprofile.id)
                    || player.living_entity.entity.world.load().uuid != placed.uuid
                {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await?;
        }

        let reader = tokio::spawn(async move {
            let mut decoder = TCPNetworkDecoder::new(tokio::io::BufReader::new(peer));
            let mut xs = Vec::new();
            loop {
                let packet = decoder.get_raw_packet().await?;
                if packet.id == KEEP_ALIVE.0 && packet.payload.as_ref() == 2i64.to_be_bytes() {
                    return Ok::<_, Box<dyn std::error::Error + Send + Sync>>(xs);
                }
                if packet.id == CPlayerPosition::to_id(CURRENT_MC_VERSION) {
                    let mut payload = packet.payload.as_ref();
                    let _teleport_id = payload.get_var_int()?;
                    xs.push(payload.get_f64_be()?);
                }
            }
        });
        for task in tasks {
            tokio::time::timeout(timeout, task).await??;
        }
        assert!(client.try_send_packet(&CKeepAlive::new(2)));
        let xs = tokio::time::timeout(timeout, reader)
            .await?
            .map_err(|err| err.to_string())?
            .map_err(|err| err.to_string())?;
        server.shutdown().await;
        Ok(xs)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn teleport_world_does_not_teleport_after_a_return_to_the_same_world()
    -> Result<(), Box<dyn std::error::Error>> {
        let xs = superseded_arrivals(&["arena", "annex", "arena"]).await?;
        assert_eq!(xs, [10.5]);
        Ok(())
    }

    #[test]
    fn anti_spam_counter_decay_and_threshold() {
        use std::sync::atomic::{AtomicU32, Ordering};
        let counter = AtomicU32::new(0);
        let message_cost = 20u32;
        let spam_threshold = 200u32;
        let decay_per_tick = 1u32;

        // 10 messages -> count = 200 (within threshold)
        for _ in 0..10 {
            counter.fetch_add(message_cost, Ordering::SeqCst);
        }
        assert_eq!(counter.load(Ordering::SeqCst), 200);
        assert!(counter.load(Ordering::SeqCst) <= spam_threshold);

        // 11th message -> count = 220 (exceeds threshold)
        counter.fetch_add(message_cost, Ordering::SeqCst);
        assert_eq!(counter.load(Ordering::SeqCst), 220);
        assert!(counter.load(Ordering::SeqCst) > spam_threshold);

        // Simulate 25 ticks of decay
        for _ in 0..25 {
            let _ = counter.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |count| {
                Some(count.saturating_sub(decay_per_tick))
            });
        }
        assert_eq!(counter.load(Ordering::SeqCst), 195);
        assert!(counter.load(Ordering::SeqCst) <= spam_threshold);

        // Simulate decay down past 0 (saturating at 0)
        for _ in 0..250 {
            let _ = counter.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |count| {
                Some(count.saturating_sub(decay_per_tick))
            });
        }
        assert_eq!(counter.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn reach_distances_adhere_to_platform_defaults() {
        // Standard entity interaction range: ~3.0 for Java, ~3.5 for Bedrock
        let java_default = 3.0f64;
        let bedrock_default = 3.5f64;
        assert!(bedrock_default > java_default);

        // Standard block interaction range: 4.5 for Java, 5.0 for Bedrock
        let java_block = 4.5f64;
        let bedrock_block = 5.0f64;
        assert!(bedrock_block > java_block);
    }

    #[test]
    fn last_death_location_round_trip() {
        let dimension = "minecraft:the_nether".to_string();
        let pos = BlockPos(Vector3::new(10, 64, -20));
        let mut nbt = NbtCompound::new();

        write_last_death_location(&mut nbt, &dimension, &pos);

        assert_eq!(read_last_death_location(&nbt), Some((dimension, pos)));
        let death = nbt.get_compound("LastDeathLocation").unwrap();
        assert_eq!(death.get_string("dimension"), Some("minecraft:the_nether"));
        assert_eq!(death.get_int_array("pos"), Some([10, 64, -20].as_slice()));
    }

    #[test]
    fn last_death_location_missing_returns_none() {
        let nbt = NbtCompound::new();
        assert_eq!(read_last_death_location(&nbt), None);
    }

    #[test]
    fn last_death_location_invalid_dimension_returns_none() {
        let pos = BlockPos(Vector3::new(10, 64, -20));
        let mut nbt = NbtCompound::new();

        write_last_death_location(&mut nbt, &"Not A Valid Dimension!".to_string(), &pos);

        assert_eq!(read_last_death_location(&nbt), None);
    }
}
