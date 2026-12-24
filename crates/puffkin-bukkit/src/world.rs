//! A world as the plugin thread uses it.

use std::sync::Arc;

use pumpkin_core::{
    entity::{EntityBase, player::Player},
    world::World,
};
use soulshale_abi::{Location, Status, Uuid, WorldHandle, status};
use soulshale_plugin_host::{
    GlobalWorlds, WorldCreator,
    api::{self, Error, Owned, Result, Subject},
};

use crate::{convert, server::GameServer};

/// The server's own functions lock what they touch, so a view can be made on any thread and
/// owns every world's blocks and entities.
pub struct WorldView {
    pub game: Arc<GameServer>,
    pub world: Arc<World>,
    handle: WorldHandle,
}

impl WorldView {
    pub const fn new(game: Arc<GameServer>, world: Arc<World>, handle: WorldHandle) -> Self {
        Self {
            game,
            world,
            handle,
        }
    }

    /// An entity of this world, players included.
    pub fn entity(&self, id: Uuid) -> Result<Arc<dyn EntityBase>> {
        let id = convert::uuid(id);
        if let Some(player) = self.find_player(id) {
            return Ok(player);
        }
        self.world
            .get_entity_by_uuid(id)
            .or_else(|| self.game.find_arriving(&self.world, id))
            .ok_or_else(|| Error::not_found("no such entity"))
    }

    /// Like [`Self::entity`], none for the nil UUID.
    pub fn optional_entity(&self, id: Uuid) -> Result<Option<Arc<dyn EntityBase>>> {
        (!id.is_nil()).then(|| self.entity(id)).transpose()
    }

    pub fn player(&self, id: Uuid) -> Result<Arc<Player>> {
        self.find_player(convert::uuid(id))
            .ok_or_else(|| Error::not_found("no such player"))
    }

    fn find_player(&self, id: uuid::Uuid) -> Option<Arc<Player>> {
        self.game
            .find_player(id)
            .filter(|player| Arc::ptr_eq(&player.world(), &self.world))
    }
}

impl Owned for WorldView {
    fn handle(&self) -> WorldHandle {
        self.handle
    }

    fn owns(&self, subject: &Subject) -> bool {
        match subject {
            Subject::World(world) | Subject::Block(world, _) => {
                (world.index, world.generation) == (self.handle.index, self.handle.generation)
            }
            Subject::Entity(entity) => self.entity(*entity).is_ok(),
            Subject::Any => true,
        }
    }
}

impl api::AiRead for WorldView {}
impl api::AiWrite for WorldView {}
impl api::BossBarsRead for WorldView {}
impl api::BossBarsWrite for WorldView {}
impl api::FakePlayersWorld for WorldView {}
impl api::LootRead for WorldView {}
impl api::MenuStorageWrite for WorldView {}
impl api::MenuTargetsRead for WorldView {}
impl api::MenuTargetsWrite for WorldView {}
impl api::RaidsRead for WorldView {}
impl api::RaidsWrite for WorldView {}
impl api::StructuresRead for WorldView {}
impl api::StructuresWrite for WorldView {}

/// All worlds, for calls that belong to none.
pub struct AllWorlds<'a>(pub &'a Arc<GameServer>);

impl GlobalWorlds for AllWorlds<'_> {
    fn lend(&mut self) {}

    fn with_world(
        &mut self,
        world: u32,
        f: &mut dyn FnMut(&mut dyn api::World) -> Status,
    ) -> Status {
        self.0
            .view(world)
            .map_or(status::NOT_FOUND, |mut world| f(&mut world))
    }

    fn open_world(&mut self, _: &WorldCreator<'_>, _: bool) -> std::result::Result<u32, Status> {
        Err(status::UNSUPPORTED)
    }

    fn entity_world(&mut self, entity: u128) -> Option<u32> {
        self.0.entity_world(entity)
    }

    fn move_player_now(&mut self, player: u128, to: &Location) -> std::result::Result<(), Status> {
        let player = soulshale_abi::Uuid::from_u128(player);
        self.0
            .player(player)
            .and_then(|player| self.0.move_player_now(&player, to))
            .map_err(|e| e.code)
    }
}
