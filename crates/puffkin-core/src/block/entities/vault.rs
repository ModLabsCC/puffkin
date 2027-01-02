use crate::block::common::dispenser;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use puffkin_data::Block;
use puffkin_data::attributes::Attributes;
use puffkin_data::block_properties::{Facing, VaultLikeProperties, VaultState};
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::sound::{Sound, SoundCategory};
use puffkin_data::statistic::StatisticCategory;
use puffkin_data::world::WorldEvent;
use puffkin_nbt::compound::NbtCompound;
use puffkin_nbt::tag::NbtTag;
use puffkin_util::GameMode;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_world::world::BlockFlags;
use uuid::Uuid;

use super::{BlockEntity, BlockEntityChanges};
use crate::entity::EntityBase;
use crate::entity::player::Player;
use crate::plugin::api::events::block::{
    block_dispense_loot::BlockDispenseLootEvent, vault_display_item::VaultDisplayItemEvent,
};
use crate::world::World;
use crate::world::loot::{
    LootContextParameters, generate_loot_from_handle, generate_loot_with_random,
};

fn uuids_from_nbt(nbt: &NbtCompound, key: &str) -> Vec<Uuid> {
    nbt.get_list(key)
        .map(|list| list.iter().filter_map(NbtTag::extract_uuid).collect())
        .unwrap_or_default()
}

fn put_uuids(nbt: &mut NbtCompound, key: &str, uuids: &[Uuid]) {
    if !uuids.is_empty() {
        nbt.put_list(key, uuids.iter().copied().map(NbtTag::uuid).collect());
    }
}

fn item_from_nbt(nbt: &NbtCompound, key: &str) -> ItemStack {
    nbt.get_compound(key)
        .and_then(ItemStack::read_item_stack)
        .unwrap_or_else(|| ItemStack::EMPTY.clone())
}

struct VaultConfig {
    loot_table: String,
    activation_range: f64,
    deactivation_range: f64,
    key_item: ItemStack,
    override_loot_table_to_display: Option<String>,
}

impl Default for VaultConfig {
    fn default() -> Self {
        Self {
            loot_table: "minecraft:chests/trial_chambers/reward".to_owned(),
            activation_range: 4.0,
            deactivation_range: 4.5,
            key_item: ItemStack::new(1, &Item::TRIAL_KEY),
            override_loot_table_to_display: None,
        }
    }
}

impl VaultConfig {
    fn from_nbt(nbt: &NbtCompound) -> Self {
        let default = Self::default();
        let config = Self {
            loot_table: super::read_id(nbt, "loot_table").unwrap_or(default.loot_table),
            activation_range: nbt
                .get_numeric_double("activation_range")
                .unwrap_or(default.activation_range),
            deactivation_range: nbt
                .get_numeric_double("deactivation_range")
                .unwrap_or(default.deactivation_range),
            // A config without a key accepts none. Only a missing config uses the trial key.
            key_item: item_from_nbt(nbt, "key_item"),
            override_loot_table_to_display: super::read_id(nbt, "override_loot_table_to_display"),
        };
        if config.activation_range > config.deactivation_range {
            Self::default()
        } else {
            config
        }
    }

    fn to_nbt(&self) -> NbtCompound {
        // Vanilla's codecs leave out what matches the default.
        let default = Self::default();
        let mut nbt = NbtCompound::new();
        if self.loot_table != default.loot_table {
            nbt.put_string("loot_table", self.loot_table.clone());
        }
        if self.activation_range != default.activation_range {
            nbt.put_double("activation_range", self.activation_range);
        }
        if self.deactivation_range != default.deactivation_range {
            nbt.put_double("deactivation_range", self.deactivation_range);
        }
        if let Some(key_item) = self.key_item.to_nbt() {
            nbt.put_compound("key_item", key_item);
        }
        if let Some(loot_table) = &self.override_loot_table_to_display {
            nbt.put_string("override_loot_table_to_display", loot_table.clone());
        }
        nbt
    }
}

#[derive(Default)]
struct VaultServerData {
    /// In insertion order, because the oldest player is forgotten first.
    rewarded_players: Vec<Uuid>,
    state_updating_resumes_at: i64,
    items_to_eject: Vec<ItemStack>,
    last_insert_fail_timestamp: i64,
    total_ejections_needed: usize,
}

impl VaultServerData {
    const MAX_REWARD_PLAYERS: usize = 128;

    fn from_nbt(nbt: &NbtCompound) -> Self {
        Self {
            rewarded_players: uuids_from_nbt(nbt, "rewarded_players"),
            state_updating_resumes_at: nbt
                .get_numeric_long("state_updating_resumes_at")
                .unwrap_or_default(),
            items_to_eject: nbt
                .get_list("items_to_eject")
                .map(|list| {
                    list.iter()
                        .filter_map(NbtTag::extract_compound)
                        .filter_map(ItemStack::read_item_stack)
                        .collect()
                })
                .unwrap_or_default(),
            last_insert_fail_timestamp: 0,
            total_ejections_needed: nbt
                .get_numeric_int("total_ejections_needed")
                .and_then(|total| usize::try_from(total).ok())
                .unwrap_or_default(),
        }
    }

    fn to_nbt(&self) -> NbtCompound {
        let mut nbt = NbtCompound::new();
        put_uuids(&mut nbt, "rewarded_players", &self.rewarded_players);
        if self.state_updating_resumes_at != 0 {
            nbt.put_long("state_updating_resumes_at", self.state_updating_resumes_at);
        }
        if !self.items_to_eject.is_empty() {
            nbt.put_list(
                "items_to_eject",
                self.items_to_eject
                    .iter()
                    .filter_map(|item| item.to_nbt().map(NbtTag::Compound))
                    .collect(),
            );
        }
        if self.total_ejections_needed != 0 {
            nbt.put_int("total_ejections_needed", self.total_ejections_needed as i32);
        }
        nbt
    }

    fn add_to_rewarded_players(&mut self, player: Uuid) {
        if self.rewarded_players.contains(&player) {
            return;
        }
        self.rewarded_players.push(player);
        if self.rewarded_players.len() > Self::MAX_REWARD_PLAYERS {
            self.rewarded_players.remove(0);
        }
    }

    fn next_item_to_eject(&self) -> ItemStack {
        self.items_to_eject
            .last()
            .unwrap_or(ItemStack::EMPTY)
            .clone()
    }

    fn ejection_progress(&self) -> f32 {
        if self.total_ejections_needed == 1 {
            1.0
        } else {
            1.0 - (self.items_to_eject.len() as f32 - 1.0)
                / (self.total_ejections_needed as f32 - 1.0)
        }
    }
}

struct VaultSharedData {
    display_item: ItemStack,
    connected_players: Vec<Uuid>,
    connected_particles_range: f64,
}

impl VaultSharedData {
    fn from_nbt(nbt: &NbtCompound) -> Self {
        Self {
            display_item: item_from_nbt(nbt, "display_item"),
            connected_players: uuids_from_nbt(nbt, "connected_players"),
            connected_particles_range: nbt
                .get_numeric_double("connected_particles_range")
                .unwrap_or_else(|| VaultConfig::default().deactivation_range),
        }
    }

    fn to_nbt(&self) -> NbtCompound {
        let mut nbt = NbtCompound::new();
        if let Some(display_item) = self.display_item.to_nbt() {
            nbt.put_compound("display_item", display_item);
        }
        put_uuids(&mut nbt, "connected_players", &self.connected_players);
        if self.connected_particles_range != VaultConfig::default().deactivation_range {
            nbt.put_double("connected_particles_range", self.connected_particles_range);
        }
        nbt
    }
}

pub struct VaultBlockEntity {
    pub position: BlockPos,
    config: VaultConfig,
    server_data: Mutex<VaultServerData>,
    shared_data: Mutex<VaultSharedData>,
    inserting_key: AtomicBool,
    changes: BlockEntityChanges,
}

impl BlockEntity for VaultBlockEntity {
    fn resource_location(&self) -> &'static str {
        Self::ID
    }

    fn get_position(&self) -> BlockPos {
        self.position
    }

    fn is_ticking(&self) -> bool {
        true
    }

    fn tick(&self, world: &Arc<World>) {
        let Some(props) = self.properties(world) else {
            return;
        };
        let state = props.vault_state;
        let game_time = world.get_world_age();
        if game_time % Self::DISPLAY_CYCLE_TICK_RATE == 0 && state == VaultState::Active {
            self.cycle_display_item(world);
        }
        if game_time < self.server_data().state_updating_resumes_at {
            return;
        }
        let next_state = self.tick_and_get_next(world, state, game_time);
        if next_state != state {
            self.set_vault_state(world, next_state);
        }
    }

    fn from_nbt(nbt: &NbtCompound, position: BlockPos) -> Self
    where
        Self: Sized,
    {
        let empty = NbtCompound::new();
        Self {
            position,
            config: nbt
                .get_compound("config")
                .map_or_else(VaultConfig::default, VaultConfig::from_nbt),
            server_data: Mutex::new(VaultServerData::from_nbt(
                nbt.get_compound("server_data").unwrap_or(&empty),
            )),
            shared_data: Mutex::new(VaultSharedData::from_nbt(
                nbt.get_compound("shared_data").unwrap_or(&empty),
            )),
            inserting_key: AtomicBool::new(false),
            changes: BlockEntityChanges::new(),
        }
    }

    fn write_nbt(&self, nbt: &mut NbtCompound) {
        nbt.put_compound("config", self.config.to_nbt());
        nbt.put_compound("shared_data", self.shared_data().to_nbt());
        nbt.put_compound("server_data", self.server_data().to_nbt());
    }

    fn changes(&self) -> Option<&BlockEntityChanges> {
        Some(&self.changes)
    }

    fn chunk_data_nbt(&self) -> Option<NbtCompound> {
        let mut nbt = NbtCompound::new();
        nbt.put_compound("shared_data", self.shared_data().to_nbt());
        Some(nbt)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl VaultBlockEntity {
    pub const ID: &'static str = "minecraft:vault";
    const UNLOCKING_DELAY_TICKS: i64 = 14;
    const DISPLAY_CYCLE_TICK_RATE: i64 = 20;
    const INSERT_FAIL_SOUND_BUFFER_TICKS: i64 = 15;
    const UPDATE_CONNECTED_PLAYERS_TICK_RATE: i64 = 20;
    const DELAY_BETWEEN_EJECTIONS_TICKS: i64 = 20;
    const DELAY_BEFORE_FIRST_EJECTION_TICKS: i64 = 20;

    #[must_use]
    pub fn new(position: BlockPos) -> Self {
        Self::from_nbt(&NbtCompound::new(), position)
    }

    // Plugins can read the block entity from an event, so neither lock is held across world calls.
    fn server_data(&self) -> MutexGuard<'_, VaultServerData> {
        self.server_data
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn shared_data(&self) -> MutexGuard<'_, VaultSharedData> {
        self.shared_data
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn mark_dirty(&self) {
        self.changes.mark_unsaved();
    }

    fn mark_shared_data_changed(&self, world: &World) {
        self.mark_dirty();
        world.register_block_change(self.position, world.get_block_state_id(&self.position));
    }

    fn properties(&self, world: &World) -> Option<VaultLikeProperties> {
        let state_id = world.get_block_state_id(&self.position);
        (state_id.to_block().works_like(&Block::VAULT))
            .then(|| VaultLikeProperties::from_state_id(state_id))
    }

    fn tick_and_get_next(
        &self,
        world: &Arc<World>,
        state: VaultState,
        game_time: i64,
    ) -> VaultState {
        match state {
            VaultState::Inactive => self.update_state_for_connected_players(
                world,
                self.config.activation_range,
                game_time,
            ),
            VaultState::Active => self.update_state_for_connected_players(
                world,
                self.config.deactivation_range,
                game_time,
            ),
            VaultState::Unlocking => {
                self.server_data().state_updating_resumes_at =
                    game_time + Self::DELAY_BEFORE_FIRST_EJECTION_TICKS;
                self.mark_dirty();
                VaultState::Ejecting
            }
            VaultState::Ejecting => {
                let ejected = {
                    let mut server_data = self.server_data();
                    let progress = server_data.ejection_progress();
                    let item = server_data.items_to_eject.pop();
                    if item.is_some() {
                        server_data.state_updating_resumes_at =
                            game_time + Self::DELAY_BETWEEN_EJECTIONS_TICKS;
                    } else {
                        server_data.total_ejections_needed = 0;
                    }
                    item.map(|item| (item, progress, server_data.next_item_to_eject()))
                };
                self.mark_dirty();
                let Some((item, progress, next_item)) = ejected else {
                    return self.update_state_for_connected_players(
                        world,
                        self.config.deactivation_range,
                        game_time,
                    );
                };
                self.eject_result_item(world, item, progress);
                self.set_display_item(world, next_item);
                VaultState::Ejecting
            }
        }
    }

    fn update_state_for_connected_players(
        &self,
        world: &World,
        range: f64,
        game_time: i64,
    ) -> VaultState {
        let has_connected_players = self.update_connected_players_within_range(world, range);
        // Not marked dirty: an idle vault would rewrite its chunk every second, and losing this
        // pause only moves the next player check.
        self.server_data().state_updating_resumes_at =
            game_time + Self::UPDATE_CONNECTED_PLAYERS_TICK_RATE;
        if has_connected_players {
            VaultState::Active
        } else {
            VaultState::Inactive
        }
    }

    /// Returns whether any player is connected afterwards.
    fn update_connected_players_within_range(&self, world: &World, range: f64) -> bool {
        let position = self.position.to_f64();
        let connected_players: Vec<Uuid> = {
            let server_data = self.server_data();
            world
                .players
                .load()
                .iter()
                .filter(|player| {
                    let block_pos = player.get_entity().block_pos.load();
                    block_pos.to_f64().squared_distance_to_vec(&position) < range * range
                        && player.gamemode.load() != GameMode::Spectator
                        && !server_data
                            .rewarded_players
                            .contains(&player.gameprofile.id)
                })
                .map(|player| player.gameprofile.id)
                .collect()
        };
        let has_connected_players = !connected_players.is_empty();
        let changed = {
            let mut shared_data = self.shared_data();
            let changed = shared_data.connected_players != connected_players;
            shared_data.connected_players = connected_players;
            changed
        };
        if changed {
            self.mark_shared_data_changed(world);
        }
        has_connected_players
    }

    fn set_vault_state(&self, world: &Arc<World>, state: VaultState) {
        let Some(mut props) = self.properties(world) else {
            return;
        };
        let previous = std::mem::replace(&mut props.vault_state, state);
        world.set_block_state(
            &self.position,
            props.to_state_id(world.get_block(&self.position)),
            BlockFlags::NOTIFY_ALL,
        );

        let play_sound =
            |sound| world.play_block_sound(sound, SoundCategory::Blocks, self.position);
        let is_ominous = i32::from(props.ominous);
        if previous == VaultState::Ejecting {
            play_sound(Sound::BlockVaultCloseShutter);
        }
        match state {
            VaultState::Inactive => {
                self.set_display_item(world, ItemStack::EMPTY.clone());
                world.sync_world_event(
                    WorldEvent::AnimationVaultDeactivate,
                    self.position,
                    is_ominous,
                );
            }
            VaultState::Active => {
                let has_display_item = !self.shared_data().display_item.is_empty();
                if !has_display_item {
                    self.cycle_display_item(world);
                }
                world.sync_world_event(
                    WorldEvent::AnimationVaultActivate,
                    self.position,
                    is_ominous,
                );
            }
            VaultState::Unlocking => play_sound(Sound::BlockVaultInsertItem),
            VaultState::Ejecting => play_sound(Sound::BlockVaultOpenShutter),
        }
    }

    fn eject_result_item(&self, world: &Arc<World>, item: ItemStack, progress: f32) {
        dispenser::spawn_item(
            world,
            item,
            2.0,
            Facing::Up,
            self.position.to_centered_f64() + Vector3::new(0.0, 0.7, 0.0),
            0,
            |entity, item| world.fire_item_spawn_event(entity, item),
        );
        world.sync_world_event(WorldEvent::AnimationVaultEjectItem, self.position, 0);
        world.play_sound_fine(
            Sound::BlockVaultEjectItem,
            SoundCategory::Blocks,
            &self.position.to_centered_f64(),
            1.0,
            0.4f32.mul_add(progress, 0.8),
        );
    }

    fn set_display_item(&self, world: &World, item: ItemStack) {
        let mut shared_data = self.shared_data();
        if shared_data.display_item.are_equal(&item) {
            return;
        }
        shared_data.display_item = item;
        drop(shared_data);
        self.mark_shared_data_changed(world);
    }

    /// Vanilla `cycleDisplayItemFromLootTable` for an active vault.
    fn cycle_display_item(&self, world: &Arc<World>) {
        let mut item = if self.config.key_item.is_empty() {
            ItemStack::EMPTY.clone()
        } else {
            self.random_display_item(world)
        };
        if let Some(server) = world.server.upgrade() {
            let event = server.plugin_manager.fire_blocking(
                &server,
                VaultDisplayItemEvent::new(self.position, world.clone(), item),
            );
            if event.cancelled {
                return;
            }
            item = event.item;
        }
        self.set_display_item(world, item);
    }

    fn random_display_item(&self, world: &World) -> ItemStack {
        let loot_table = self
            .config
            .override_loot_table_to_display
            .as_ref()
            .unwrap_or(&self.config.loot_table);
        let params = LootContextParameters {
            world: Some(world),
            position: Some(self.position.to_centered_f64()),
            ..Default::default()
        };
        world
            .get_loot_table(loot_table)
            .and_then(|table| {
                let items = generate_loot_with_random(&table, world.random(), &params);
                world.random().choose(&items).cloned()
            })
            .unwrap_or_else(|| ItemStack::EMPTY.clone())
    }

    pub fn try_insert_key(&self, world: &Arc<World>, player: &Arc<Player>, stack: &mut ItemStack) {
        // Players act in parallel. A second key must not replace the rewards of the first.
        if self.inserting_key.swap(true, Ordering::Acquire) {
            return;
        }
        self.insert_key(world, player, stack);
        self.inserting_key.store(false, Ordering::Release);
    }

    fn insert_key(&self, world: &Arc<World>, player: &Arc<Player>, stack: &mut ItemStack) {
        let key_item = &self.config.key_item;
        let is_active = self
            .properties(world)
            .is_some_and(|props| props.vault_state == VaultState::Active);
        if !is_active || key_item.is_empty() {
            return;
        }
        if !stack.are_items_and_components_equal(key_item) || stack.item_count < key_item.item_count
        {
            self.play_insert_fail_sound(world, Sound::BlockVaultInsertItemFail);
            return;
        }
        let player_id = player.gameprofile.id;
        let already_rewarded = self.server_data().rewarded_players.contains(&player_id);
        if already_rewarded {
            self.play_insert_fail_sound(world, Sound::BlockVaultRejectRewardedPlayer);
            return;
        }
        let Some(items) = self.resolve_items_to_eject(world, player, stack) else {
            return;
        };

        player.increment_stat(StatisticCategory::Used, i32::from(stack.item.id), 1);
        stack.decrement_unless_creative(player.gamemode.load(), key_item.item_count);

        let display_item = {
            let mut server_data = self.server_data();
            server_data.total_ejections_needed = items.len();
            server_data.items_to_eject = items;
            server_data.state_updating_resumes_at =
                world.get_world_age() + Self::UNLOCKING_DELAY_TICKS;
            server_data.add_to_rewarded_players(player_id);
            server_data.next_item_to_eject()
        };
        self.mark_dirty();
        self.set_display_item(world, display_item);
        self.set_vault_state(world, VaultState::Unlocking);
        self.update_connected_players_within_range(world, self.config.deactivation_range);
    }

    /// `None` keeps the key: the loot table gave nothing or a plugin cancelled the rewards.
    fn resolve_items_to_eject(
        &self,
        world: &Arc<World>,
        player: &Arc<Player>,
        inserted: &ItemStack,
    ) -> Option<Vec<ItemStack>> {
        let table = world.get_loot_table(&self.config.loot_table)?;
        let params = LootContextParameters {
            world: Some(world),
            position: Some(self.position.to_centered_f64()),
            luck: player.living_entity.get_attribute_value(&Attributes::LUCK) as f32,
            this_entity: Some(player.as_ref() as &dyn EntityBase),
            tool: Some(inserted.clone()),
            ..Default::default()
        };
        let mut items = generate_loot_from_handle(&table, 0, &params);
        if items.is_empty() {
            return None;
        }
        if let Some(server) = world.server.upgrade() {
            let event = server.plugin_manager.fire_blocking(
                &server,
                BlockDispenseLootEvent::new(self.position, world.clone(), items),
            );
            if event.cancelled {
                return None;
            }
            items = event.items;
            items.retain(|item| !item.is_empty());
        }
        Some(items)
    }

    fn play_insert_fail_sound(&self, world: &World, sound: Sound) {
        let game_time = world.get_world_age();
        let mut server_data = self.server_data();
        if game_time < server_data.last_insert_fail_timestamp + Self::INSERT_FAIL_SOUND_BUFFER_TICKS
        {
            return;
        }
        server_data.last_insert_fail_timestamp = game_time;
        drop(server_data);
        world.play_block_sound(sound, SoundCategory::Blocks, self.position);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use puffkin_data::dimension::Dimension;
    use puffkin_data::entity::EntityType;
    use puffkin_world::chunk::ChunkData;

    use crate::test_support;

    #[test]
    fn rewarded_players_forget_the_oldest_past_the_limit() {
        let mut server_data = VaultServerData::default();
        for id in 0..=VaultServerData::MAX_REWARD_PLAYERS as u128 {
            server_data.add_to_rewarded_players(Uuid::from_u128(id));
        }

        let restored = VaultServerData::from_nbt(&server_data.to_nbt());
        assert_eq!(
            restored.rewarded_players.len(),
            VaultServerData::MAX_REWARD_PLAYERS
        );
        assert!(!restored.rewarded_players.contains(&Uuid::from_u128(0)));
        assert!(restored.rewarded_players.contains(&Uuid::from_u128(128)));
    }

    #[tokio::test]
    async fn unlocked_vault_ejects_one_reward_per_second() -> Result<(), Box<dyn std::error::Error>>
    {
        let folder = tempfile::tempdir()?;
        let server = test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let pos = BlockPos::new(8, 64, 8);
        world
            .level
            .loaded_chunks
            .insert(pos.chunk_position(), ChunkData::empty_sync(0, 0));
        let mut props = VaultLikeProperties::from_state_id(Block::VAULT.default_state.id);
        props.vault_state = VaultState::Unlocking;
        world.set_block_state(&pos, props.to_state_id(&Block::VAULT), BlockFlags::empty());

        let server_data = VaultServerData {
            items_to_eject: vec![
                ItemStack::new(1, &Item::EMERALD),
                ItemStack::new(2, &Item::DIAMOND),
            ],
            total_ejections_needed: 2,
            state_updating_resumes_at: 114,
            ..Default::default()
        };
        let mut saved = NbtCompound::new();
        saved.put_compound("server_data", server_data.to_nbt());
        let vault = VaultBlockEntity::from_nbt(&saved, pos);

        for (time, state, dropped) in [
            (113, VaultState::Unlocking, 0),
            (114, VaultState::Ejecting, 0),
            (133, VaultState::Ejecting, 0),
            (134, VaultState::Ejecting, 1),
            (154, VaultState::Ejecting, 2),
            (173, VaultState::Ejecting, 2),
            (174, VaultState::Inactive, 2),
        ] {
            world
                .level_time
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .world_age = time;
            vault.tick(&world);
            let current = vault.properties(&world).map(|props| props.vault_state);
            assert_eq!(current, Some(state), "tick {time}");
            let items = world
                .entities
                .load()
                .iter()
                .filter(|entity| entity.get_entity().entity_type == &EntityType::ITEM)
                .count();
            assert_eq!(items, dropped, "tick {time}");
        }
        assert_eq!(vault.server_data().total_ejections_needed, 0);
        server.shutdown().await;
        Ok(())
    }
}
