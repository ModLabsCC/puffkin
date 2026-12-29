use crate::{
    entity::{EntityBase, player::Player},
    server::Server,
};
use crossbeam::atomic::AtomicCell;
use puffkin_inventory::screen_handler::ScreenHandler;
use puffkin_nbt::compound::NbtCompound;
use puffkin_world::data::player_data::{PlayerDataError, PlayerDataStorage};
use std::sync::{Arc, Mutex, PoisonError, TryLockError};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::atomic::Ordering,
    time::{Duration, Instant},
};
use tracing::{debug, error};
use uuid::Uuid;

/// Helper for managing player data in the server context.
///
/// This struct provides server-wide access to the `PlayerDataStorage` and
/// convenience methods for player handling.
pub struct ServerPlayerData {
    storage: Arc<PlayerDataStorage>,
    save_interval: Duration,
    last_save: AtomicCell<Instant>,
    /// Periodic snapshots that still have to be written. Every save holds the lock while it
    /// writes, so an older snapshot cannot replace newer data.
    pending_snapshots: Arc<Mutex<BTreeMap<Uuid, NbtCompound>>>,
}

impl ServerPlayerData {
    /// Creates a new `ServerPlayerData` with specified configuration.
    pub fn new(data_path: impl Into<PathBuf>, save_interval: Duration, enabled: bool) -> Self {
        Self {
            storage: Arc::new(PlayerDataStorage::new(data_path, enabled)),
            save_interval,
            last_save: AtomicCell::new(Instant::now()),
            pending_snapshots: Arc::default(),
        }
    }

    #[must_use]
    pub fn storage(&self) -> &PlayerDataStorage {
        &self.storage
    }

    /// Handles a player leaving the server.
    ///
    /// This function saves player data when they disconnect.
    ///
    /// # Arguments
    ///
    /// * `player` - The player who left.
    ///
    /// # Returns
    ///
    /// A Result indicating success or the error that occurred.
    pub fn handle_player_leave(&self, player: &Arc<Player>) -> Result<(), PlayerDataError> {
        player
            .player_screen_handler
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .on_closed(player.as_ref());
        player.end_handled_screen();

        self.extract_data_and_save_player(player)
    }

    fn snapshot(player: &Player) -> NbtCompound {
        let has_position = player.has_played_before.load(Ordering::Acquire);
        let mut nbt = NbtCompound::new();
        player.write_nbt_without_id(&mut nbt);
        // A player who leaves before the join placed them starts at the world spawn next time.
        if !has_position {
            nbt.child_tags.remove("Pos");
        }
        nbt
    }

    /// Performs periodic maintenance tasks.
    ///
    /// This function is called synchronously on the server tick loop to check
    /// if it is time to save player data.
    pub fn tick(&self, server: &Server) {
        let now = Instant::now();

        // Only save players periodically based on save_interval
        let last_save = self.last_save.load();
        let should_save = now.duration_since(last_save) >= self.save_interval;

        if should_save && self.storage.is_save_enabled() {
            // Locked before the first snapshot, so a player who disconnects meanwhile saves after
            // it. While another save writes to disk, the next tick tries again.
            let mut pending = match self.pending_snapshots.try_lock() {
                Ok(pending) => pending,
                Err(TryLockError::Poisoned(error)) => error.into_inner(),
                Err(TryLockError::WouldBlock) => return,
            };
            self.last_save.store(now);
            // Snapshot all online players periodically across all worlds
            for world in server.worlds.load().iter() {
                for player in world.players.load().iter() {
                    if !player.client.should_persist_player_data() {
                        continue;
                    }
                    pending.insert(player.gameprofile.id, Self::snapshot(player));
                }
            }

            if pending.is_empty() {
                return;
            }
            drop(pending);

            let pending_snapshots = self.pending_snapshots.clone();
            let storage = self.storage.clone();
            // The tick runs on a simulation thread with no Tokio context, so use the
            // server's runtime handle instead of `tokio::task::spawn_blocking`.
            server.runtime.spawn_blocking(move || {
                loop {
                    let mut pending = pending_snapshots
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                    let Some((uuid, nbt)) = pending.pop_first() else {
                        break;
                    };
                    if let Err(e) = storage.save_player_data(&uuid, nbt) {
                        error!("Failed to save player data for {uuid}: {e}");
                    }
                    drop(pending);
                }
                debug!("Periodic player data save completed");
            });
        }
    }

    /// Saves all players' data immediately.
    ///
    /// This function immediately saves all online players' data to disk.
    /// Useful for server shutdown or backup operations.
    pub fn save_all_players(&self, server: &Server) -> Result<(), PlayerDataError> {
        let mut total_players = 0;
        let mut first_error = None;

        // Save players from all worlds
        for world in server.worlds.load().iter() {
            for player in world
                .players
                .load()
                .iter()
                .filter(|player| player.client.should_persist_player_data())
            {
                match self.extract_data_and_save_player(player) {
                    Ok(()) => total_players += 1,
                    Err(err) => {
                        error!(
                            "Failed to save player data for {}: {err}",
                            player.gameprofile.id
                        );
                        first_error.get_or_insert(err);
                    }
                }
            }
        }

        debug!("Saved data for {total_players} online players");
        first_error.map_or(Ok(()), Err)
    }

    /// Loads player data and applies it to a player.
    ///
    /// This function loads a player's data and applies it to their Player instance.
    /// For new players, it creates default data without errors.
    ///
    /// # Arguments
    ///
    /// * `player` - The player to load data for and apply to.
    ///
    /// # Returns
    ///
    /// A Result indicating success or the error that occurred.
    pub fn load_data(&self, uuid: &uuid::Uuid) -> Result<Option<NbtCompound>, PlayerDataError> {
        let result = self.storage.load_player_data(uuid);

        match result {
            Ok((should_load, data)) => {
                if !should_load {
                    // No data to load, continue with default data
                    return Ok(None);
                }
                Ok(Some(data))
            }
            Err(e) => {
                if self.storage.is_save_enabled() {
                    // Only log as error if player data saving is enabled
                    error!("Error loading player data for {uuid}: {e}");
                } else {
                    // Otherwise just log as info since it's expected
                    debug!("Not loading player data for {uuid} (saving disabled)");
                }
                // Continue with default data even if there's an error
                Ok(None)
            }
        }
    }

    /// Extracts and saves data from a player.
    ///
    /// This function extracts NBT data from a player and saves it to disk.
    ///
    /// # Arguments
    ///
    /// * `player` - The player to extract and save data for.
    ///
    /// # Returns
    ///
    /// A Result indicating success or the error that occurred.
    pub fn extract_data_and_save_player(&self, player: &Player) -> Result<(), PlayerDataError> {
        if !self.storage.is_save_enabled() || !player.client.should_persist_player_data() {
            return Ok(());
        }

        let uuid = player.gameprofile.id;
        let mut pending = self
            .pending_snapshots
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let nbt = Self::snapshot(player);
        pending.remove(&uuid);
        let result = self.storage.save_player_data(&uuid, nbt);
        drop(pending);
        result
    }
}

#[cfg(test)]
mod test {
    use crate::data::player_server::ServerPlayerData;
    use puffkin_data::dimension::Dimension;
    use puffkin_nbt::compound::NbtCompound;
    use puffkin_util::{GameMode, math::vector3::Vector3};
    use puffkin_world::data::player_data::{PlayerDataError, PlayerDataStorage};
    use std::time::Duration;
    use std::time::Instant;
    use tempfile::tempdir;
    use uuid::Uuid;

    #[tokio::test]
    async fn logout_in_a_disabled_dimension_joins_at_the_world_spawn()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempdir()?;
        let server = crate::test_support::server(&folder).await?;
        let uuid = Uuid::new_v4();
        let mut saved = NbtCompound::new();
        saved.put_string(
            "Dimension",
            Dimension::THE_NETHER.minecraft_name.to_string(),
        );
        saved.put_list("Pos", vec![100.0.into(), 50.0.into(), 100.0.into()]);
        saved.put_int("XpLevel", 17);
        server
            .player_data_storage
            .storage
            .save_player_data(&uuid, saved)?;

        let (world, data) = server.load_player_world(&uuid).ok_or("missing world")?;
        let data = data.ok_or("missing player data")?;
        assert_eq!(world.dimension, Dimension::OVERWORLD);
        assert!(!data.has("Pos"));
        assert_eq!(data.get_int("XpLevel"), Some(17));
        server.shutdown().await;
        Ok(())
    }

    /// Vanilla `PlayerDataStorage.save` calls `Entity.saveWithoutId`.
    #[tokio::test]
    async fn player_files_have_no_entity_id() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempdir()?;
        let server = crate::test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let player = server
            .spawn_simulated_player_with_persistence(
                &world,
                "Saved",
                Vector3::new(0.5, 64.0, 0.5),
                GameMode::Survival,
                true,
            )
            .await?;
        let player = player.player();
        let players = &server.player_data_storage;
        players.extract_data_and_save_player(player)?;

        let uuid = player.gameprofile.id;
        let saved = players.load_data(&uuid)?.ok_or("missing player data")?;
        assert_eq!(saved.get_uuid("UUID"), Some(uuid));
        assert_eq!(saved.get_string("id"), None);
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test]
    async fn player_data_storage_new() {
        // Create a temporary directory for testing
        let temp_dir = tempdir().unwrap();
        let path = temp_dir.path().to_path_buf();

        let storage = PlayerDataStorage::new(path.clone(), true);

        assert_eq!(storage.get_data_path().as_path(), path.as_path());
        // Note: save_enabled might be configured differently in your actual code
    }

    #[tokio::test]
    async fn player_data_storage_get_player_data_path() {
        let temp_dir = tempdir().unwrap();
        let path = temp_dir.path().to_path_buf();

        let storage = PlayerDataStorage::new(path.clone(), true);

        let uuid = Uuid::new_v4();
        let expected_path = path.join(format!("{uuid}.dat"));

        assert_eq!(storage.get_player_data_path(&uuid), expected_path);
    }

    #[tokio::test]
    async fn player_data_storage_save_and_load() {
        let temp_dir = tempdir().unwrap();
        let path = temp_dir.path().to_path_buf();

        let storage = PlayerDataStorage::new(path, true); // Ensure saving is enabled for this test

        let uuid = Uuid::new_v4();

        // Create test data
        let mut nbt = NbtCompound::new();
        nbt.put_string("TestKey", "TestValue".to_string());
        nbt.put_int("TestInt", 42);

        // Save the data
        storage.save_player_data(&uuid, nbt).unwrap();

        // Load the data
        let (load_success, loaded_nbt) = storage.load_player_data(&uuid).unwrap();

        assert!(load_success);
        assert_eq!(loaded_nbt.get_string("TestKey").unwrap(), "TestValue");
        assert_eq!(loaded_nbt.get_int("TestInt").unwrap(), 42);
    }

    #[tokio::test]
    async fn player_data_storage_load_nonexistent() {
        let temp_dir = tempdir().unwrap();
        let path = temp_dir.path().to_path_buf();

        let storage = PlayerDataStorage::new(path, true); // Ensure saving is enabled for this test

        let uuid = Uuid::new_v4();

        // Try to load non-existent data
        let (load_success, empty_nbt) = storage.load_player_data(&uuid).unwrap();

        assert!(!load_success);
        assert_eq!(empty_nbt.child_tags.len(), 0);
    }

    #[tokio::test]
    async fn player_data_storage_disabled() {
        let temp_dir = tempdir().unwrap();
        let path = temp_dir.path().to_path_buf();

        let storage = PlayerDataStorage::new(path, false);

        let uuid = Uuid::new_v4();
        let mut nbt = NbtCompound::new();
        nbt.put_string("TestKey", "TestValue".to_string());

        // Save should succeed but do nothing
        let save_result = storage.save_player_data(&uuid, nbt);
        assert!(save_result.is_ok());

        // Load should return empty data
        let (load_success, empty_nbt) = storage.load_player_data(&uuid).unwrap();
        assert!(!load_success);
        assert_eq!(empty_nbt.child_tags.len(), 0);
    }

    #[tokio::test]
    async fn player_data_storage_loads_previous_save_when_data_file_is_corrupt() {
        let temp_dir = tempdir().unwrap();
        let path = temp_dir.path().to_path_buf();
        let storage = PlayerDataStorage::new(path.clone(), true);
        let uuid = Uuid::new_v4();

        for level in [1, 2] {
            let mut nbt = NbtCompound::new();
            nbt.put_int("level", level);
            storage.save_player_data(&uuid, nbt).unwrap();
        }
        std::fs::write(storage.get_player_data_path(&uuid), b"torn write").unwrap();

        let (success, loaded_data) = storage.load_player_data(&uuid).unwrap();
        assert!(success);
        assert_eq!(loaded_data.get_int("level").unwrap(), 1);
        assert!(!storage.get_player_data_path(&uuid).exists());

        let corrupted_copies = std::fs::read_dir(&path)
            .unwrap()
            .filter(|entry| {
                entry
                    .as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with(&format!("{uuid}_corrupted_"))
            })
            .count();
        assert_eq!(corrupted_copies, 1);

        // Saving after a fallback load must keep the readable `.dat_old` intact.
        let mut nbt = NbtCompound::new();
        nbt.put_int("level", 3);
        storage.save_player_data(&uuid, nbt).unwrap();
        std::fs::remove_file(storage.get_player_data_path(&uuid)).unwrap();
        let (success, fallback_data) = storage.load_player_data(&uuid).unwrap();
        assert!(success);
        assert_eq!(fallback_data.get_int("level").unwrap(), 1);
    }

    #[tokio::test]
    async fn player_data_storage_does_not_quarantine_on_io_error() {
        let temp_dir = tempdir().unwrap();
        let path = temp_dir.path().to_path_buf();
        let storage = PlayerDataStorage::new(path.clone(), true);
        let uuid = Uuid::new_v4();

        // A directory at the data path triggers an OS I/O error on read across all platforms.
        let data_path = storage.get_player_data_path(&uuid);
        std::fs::create_dir(&data_path).unwrap();

        assert!(matches!(
            storage.load_player_data(&uuid),
            Err(PlayerDataError::Io(_))
        ));
        assert!(data_path.exists());

        let corrupted_copies = std::fs::read_dir(&path)
            .unwrap()
            .filter(|entry| {
                entry
                    .as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with(&format!("{uuid}_corrupted_"))
            })
            .count();
        assert_eq!(corrupted_copies, 0);
    }

    #[tokio::test]
    async fn server_player_data_new() {
        let temp_dir = tempdir().unwrap();
        let path = temp_dir.path().to_path_buf();
        let save_interval = Duration::from_mins(5);

        let player_data = ServerPlayerData::new(path, save_interval, true);

        assert_eq!(player_data.save_interval, save_interval);
        assert!(
            Instant::now().duration_since(player_data.last_save.load()) < Duration::from_secs(1)
        );
    }

    #[tokio::test]
    async fn player_data_file_structure() {
        let temp_dir = tempdir().unwrap();
        let path = temp_dir.path().to_path_buf();

        let uuid = Uuid::new_v4();
        let storage = PlayerDataStorage::new(path, true);

        // Create and save player data
        let mut nbt = NbtCompound::new();
        nbt.put_string("name", "TestPlayer".to_string());
        nbt.put_int("level", 42);
        storage.save_player_data(&uuid, nbt).unwrap();

        // Verify the file exists
        let player_data_path = storage.get_player_data_path(&uuid);
        assert!(player_data_path.exists());

        // Load it again and verify content
        let (success, loaded_data) = storage.load_player_data(&uuid).unwrap();
        assert!(success);
        assert_eq!(loaded_data.get_string("name").unwrap(), "TestPlayer");
        assert_eq!(loaded_data.get_int("level").unwrap(), 42);
    }
}
