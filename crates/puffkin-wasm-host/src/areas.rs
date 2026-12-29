use std::sync::Arc;

use puffkin_core::{
    plugin::{
        BoxFuture, DynEventHandler, EventPriority, Payload, QueuedEvent,
        events::player::PlayerCrossAreaEvent,
    },
    server::Server,
    world::areas::Area,
};
use wasmtime::component::Resource;

use crate::{
    events::{WasmPluginEventHandler, from_wasm_position, to_wasm_position},
    puffkin::plugin::{
        areas::{Area as WitArea, AreaCrossing, Host},
        common::Position,
        player::Player as WitPlayer,
        uuid::Uuid as WitUuid,
        world::World as WitWorld,
    },
    state::PluginHostState,
    uuid::UuidExt,
};

impl Host for PluginHostState {
    fn set_areas(
        &mut self,
        world: Resource<WitWorld>,
        areas: Vec<WitArea>,
    ) -> wasmtime::Result<Result<(), String>> {
        let owner = self.owner()?;
        let mut checked = Vec::with_capacity(areas.len());
        for area in areas {
            let mut area = from_wit_area(owner, area);
            if !area.fit() {
                return Ok(Err(area.name));
            }
            checked.push(area);
        }
        self.get(&world)?.areas.set(checked);
        Ok(Ok(()))
    }

    fn remove_area(&mut self, world: Resource<WitWorld>, name: String) -> wasmtime::Result<bool> {
        Ok(self.get(&world)?.areas.remove(self.owner()?, &name))
    }

    fn get_area(
        &mut self,
        world: Resource<WitWorld>,
        name: String,
    ) -> wasmtime::Result<Option<WitArea>> {
        let area = self.get(&world)?.areas.get(self.owner()?, &name);
        Ok(area.as_deref().map(to_wit_area))
    }

    fn get_areas(&mut self, world: Resource<WitWorld>) -> wasmtime::Result<Vec<WitArea>> {
        let areas = self.get(&world)?.areas.of(self.owner()?);
        Ok(areas.iter().map(|area| to_wit_area(area)).collect())
    }

    fn get_areas_at(
        &mut self,
        world: Resource<WitWorld>,
        position: Position,
    ) -> wasmtime::Result<Vec<WitArea>> {
        let owner = self.owner()?;
        let areas = (self.get(&world)?.areas).at(from_wasm_position(position));
        let areas = areas.iter().filter(|area| area.owner == owner);
        Ok(areas.map(|area| to_wit_area(area)).collect())
    }

    fn get_players(
        &mut self,
        world: Resource<WitWorld>,
        name: String,
    ) -> wasmtime::Result<Vec<Resource<WitPlayer>>> {
        let owner = self.owner()?.to_owned();
        let players = self.get(&world)?.players.load_full();
        let is_inside = |area: &Arc<Area>| area.owner == owner && area.name == name;
        (players.iter())
            .filter(|player| player.areas().iter().any(is_inside))
            .map(|player| self.add(player.clone()))
            .collect()
    }

    fn get_rule(
        &mut self,
        world: Resource<WitWorld>,
        position: Position,
        rule: String,
        player: Option<Resource<WitPlayer>>,
    ) -> wasmtime::Result<Option<bool>> {
        let player = player
            .map(|player| self.get(&player).cloned())
            .transpose()?;
        let position = from_wasm_position(position);
        Ok((self.get(&world)?).area_rule(&rule, position, player.as_deref()))
    }

    fn register_crossing_handler(
        &mut self,
        handler_id: u32,
        entering: bool,
    ) -> wasmtime::Result<()> {
        let Some(context) = self.active_context() else {
            return Ok(());
        };
        let name = PlayerCrossAreaEvent::get_name_static();
        let priority = EventPriority::Normal;
        let handler: Arc<dyn DynEventHandler> = Arc::new(CrossingHandler {
            handler: self.event_handler(&context, handler_id, name, priority, false)?,
            entering,
        });
        context.register_event_dyn(name, &handler);
        Ok(())
    }
}

impl PluginHostState {
    fn owner(&self) -> wasmtime::Result<&str> {
        let name = self.name.as_deref();
        name.ok_or_else(|| wasmtime::Error::msg("Plugin state uninitialized"))
    }

    pub(crate) fn add_crossing(
        &mut self,
        crossing: PlayerCrossAreaEvent,
    ) -> wasmtime::Result<AreaCrossing> {
        Ok(AreaCrossing {
            player: self.add(crossing.player)?,
            world: self.add(crossing.world)?,
            area: to_wit_area(&crossing.area),
            entered: crossing.entered,
        })
    }
}

fn from_wit_area(owner: &str, area: WitArea) -> Area {
    Area {
        owner: owner.to_owned(),
        name: area.name,
        low: from_wasm_position(area.low),
        high: from_wasm_position(area.high),
        corners: area.corners,
        order: area.order,
        rules: area.rules.into_iter().collect(),
        members: area.members.iter().map(WitUuid::from_wit).collect(),
        permission: area.permission,
        is_saved: area.is_saved,
    }
}

fn to_wit_area(area: &Area) -> WitArea {
    let area = area.clone();
    WitArea {
        name: area.name,
        low: to_wasm_position(area.low),
        high: to_wasm_position(area.high),
        corners: area.corners,
        order: area.order,
        rules: area.rules.into_iter().collect(),
        members: area.members.iter().map(WitUuid::to_wit).collect(),
        permission: area.permission,
        is_saved: area.is_saved,
    }
}

/// Is only called for the areas of its own plugin.
struct CrossingHandler {
    handler: WasmPluginEventHandler,
    entering: bool,
}

impl DynEventHandler for CrossingHandler {
    fn handle_dyn<'a>(&'a self, server: &'a Arc<Server>, event: QueuedEvent) -> BoxFuture<'a, ()> {
        let is_wanted = event
            .read::<PlayerCrossAreaEvent>()
            .is_some_and(|crossing| {
                crossing.entered == self.entering && crossing.area.owner == self.handler.source
            });
        if is_wanted {
            self.handler.handle_dyn(server, event)
        } else {
            Box::pin(std::future::ready(()))
        }
    }

    fn is_blocking(&self) -> bool {
        self.handler.is_blocking()
    }

    fn get_priority(&self) -> &EventPriority {
        self.handler.get_priority()
    }

    fn source(&self) -> Option<&str> {
        self.handler.source()
    }

    fn handler_id(&self) -> Option<u32> {
        self.handler.handler_id()
    }
}
