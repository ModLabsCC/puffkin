//! Which areas a player is in.

use std::{
    collections::VecDeque,
    sync::{Arc, MutexGuard, PoisonError, Weak},
};

use puffkin_data::{
    damage::DamageType,
    entity::EntityType,
    tag::{self, Taggable},
};
use puffkin_util::math::vector3::Vector3;

use super::Player;
use crate::{
    entity::EntityBase,
    plugin::api::events::player::PlayerCrossAreaEvent,
    server::Server,
    world::{
        World,
        areas::{Area, rule},
    },
};

/// What a player was in when the server last looked.
#[derive(Default)]
pub(super) struct AreaVisit {
    world: Weak<World>,
    position: Vector3<f64>,
    version: u32,
    areas: Vec<Arc<Area>>,
    /// Events for the plugins, in the order in which they happened.
    crossed: VecDeque<PlayerCrossAreaEvent>,
    is_firing: bool,
}

impl Player {
    fn area_visit(&self) -> MutexGuard<'_, AreaVisit> {
        (self.area_visit.lock()).unwrap_or_else(PoisonError::into_inner)
    }

    /// The areas that the player is in, the one that decides first.
    #[must_use]
    pub fn areas(&self) -> Vec<Arc<Area>> {
        self.area_visit().areas.clone()
    }

    /// Looks for borders that the player crossed in any way, such as on foot, with a teleport or
    /// because an area is new.
    pub(super) fn tick_areas(&self) {
        let world = self.world();
        let position = self.position();
        let version = world.areas.version();
        let mut visit = self.area_visit();
        let is_same_world = std::ptr::eq(visit.world.as_ptr(), Arc::as_ptr(&world));
        if is_same_world && visit.position == position && visit.version == version {
            return;
        }
        visit.position = position;
        visit.version = version;
        let old_world = std::mem::replace(&mut visit.world, Arc::downgrade(&world));
        if visit.areas.is_empty() && world.areas.is_empty() {
            return;
        }
        let areas = world.areas.at(position);
        let before = std::mem::replace(&mut visit.areas, areas.clone());
        drop(visit);

        let has = |areas: &[Arc<Area>], area: &Area| {
            is_same_world && areas.iter().any(|other| other.is_same(area))
        };
        let left = before.iter().filter(|area| !has(&areas, area));
        let left = old_world
            .upgrade()
            .map(|world| self.crossed(&world, left, false));
        let entered = areas.iter().rev().filter(|area| !has(&before, area));
        let entered = self.crossed(&world, entered, true);
        let crossed: Vec<_> = left.into_iter().flatten().chain(entered).collect();
        if !crossed.is_empty()
            && let Some(server) = world.server.upgrade()
            && server.plugin_manager.has_handlers::<PlayerCrossAreaEvent>()
            && let Some(player) = world.get_player_by_uuid(self.gameprofile.id)
        {
            self.area_visit().crossed.extend(crossed);
            let events = server.clone();
            server.spawn_task(async move { player.fire_crossed_areas(&events).await });
        }
    }

    fn crossed<'a>(
        &self,
        world: &Arc<World>,
        areas: impl Iterator<Item = &'a Arc<Area>>,
        entered: bool,
    ) -> Vec<PlayerCrossAreaEvent> {
        // The player can be in the list of another world than the one of the area
        let Some(player) = self.world().get_player_by_uuid(self.gameprofile.id) else {
            return Vec::new();
        };
        areas
            .map(|area| PlayerCrossAreaEvent {
                player: player.clone(),
                world: world.clone(),
                area: area.clone(),
                entered,
            })
            .collect()
    }

    /// Tells the plugins that a player who leaves the server also leaves the areas.
    pub(crate) async fn leave_areas(self: &Arc<Self>, server: &Arc<Server>) {
        self.cross_last_borders();
        self.fire_crossed_areas(server).await;
    }

    fn cross_last_borders(self: &Arc<Self>) {
        let mut visit = self.area_visit();
        let areas = std::mem::take(&mut visit.areas);
        let Some(world) = visit.world.upgrade() else {
            return;
        };
        let left = areas.into_iter().map(|area| PlayerCrossAreaEvent {
            player: self.clone(),
            world: world.clone(),
            area,
            entered: false,
        });
        visit.crossed.extend(left);
    }

    /// Fires one event after the other, so that a slow plugin does not get them in another order.
    async fn fire_crossed_areas(&self, server: &Arc<Server>) {
        if std::mem::replace(&mut self.area_visit().is_firing, true) {
            return;
        }
        loop {
            let event = {
                let mut visit = self.area_visit();
                let event = visit.crossed.pop_front();
                visit.is_firing = event.is_some();
                event
            };
            let Some(event) = event else {
                return;
            };
            server.plugin_manager.fire(server, event).await;
        }
    }

    /// Whether no area forbids this player something at a position in their world.
    #[must_use]
    pub fn areas_allow(&self, rule: &str, position: Vector3<f64>) -> bool {
        self.world().areas_allow(rule, position, Some(self))
    }

    /// Whether an area protects the player from this damage.
    pub(super) fn is_safe_in_area(
        &self,
        damage_type: &DamageType,
        source: Option<&dyn EntityBase>,
        cause: Option<&dyn EntityBase>,
    ) -> bool {
        let world = self.world();
        if world.areas.is_empty()
            || damage_type.has_tag(&tag::DamageType::MINECRAFT_BYPASSES_INVULNERABILITY)
        {
            return false;
        }
        let forbids = |rule, position| !world.areas_allow(rule, position, None);
        let attacker = (cause.or(source).and_then(EntityBase::get_player))
            .filter(|attacker| attacker.entity_id() != self.entity_id());
        forbids(rule::DAMAGE, self.position())
            || attacker.is_some_and(|attacker| {
                forbids(rule::PVP, self.position()) || forbids(rule::PVP, attacker.position())
            })
    }

    /// Whether the player may hit an entity that belongs to what is built, such as a painting or a
    /// minecart. Everyone may hit the others.
    pub(super) fn may_break_entity(&self, entity: &dyn EntityBase) -> bool {
        let entity_type = entity.get_entity().entity_type;
        let is_built = entity.get_living_entity().is_none()
            && !entity_type.has_tag(&tag::EntityType::MINECRAFT_REDIRECTABLE_PROJECTILE);
        !(is_built || entity_type == &EntityType::ARMOR_STAND)
            || self.areas_allow(rule::BREAK, entity.get_entity().pos.load())
    }
}

#[cfg(test)]
mod tests {
    use std::{
        collections::{BTreeMap, BTreeSet},
        error::Error,
        sync::Mutex,
        time::Duration,
    };

    use puffkin_data::dimension::Dimension;

    use super::*;
    use crate::{
        plugin::{BoxFuture, EventPriority, EventRwHandler},
        test_support::{java_sound_recipient, server, wait_until},
    };

    fn area(name: &str, low: f64, high: f64) -> Area {
        Area {
            owner: "test".to_owned(),
            name: name.to_owned(),
            low: Vector3::new(low, 0.0, low),
            high: Vector3::new(high, 100.0, high),
            corners: Vec::new(),
            order: 0,
            rules: BTreeMap::new(),
            members: BTreeSet::new(),
            permission: None,
            is_saved: false,
        }
    }

    #[derive(Default)]
    struct Crossings(Mutex<Vec<String>>);

    impl EventRwHandler<PlayerCrossAreaEvent> for Crossings {
        fn handle<'a>(
            &'a self,
            _server: &'a Arc<Server>,
            event: &'a mut PlayerCrossAreaEvent,
        ) -> BoxFuture<'a, ()> {
            Box::pin(async move {
                let sign = if event.entered { '+' } else { '-' };
                let mut crossings = self.0.lock().unwrap_or_else(PoisonError::into_inner);
                crossings.push(format!("{sign}{}", event.area.name));
            })
        }
    }

    impl Crossings {
        async fn next(&self, count: usize) -> Result<Vec<String>, &'static str> {
            let lock = || self.0.lock().unwrap_or_else(PoisonError::into_inner);
            wait_until(Duration::from_secs(10), || lock().len() >= count).await?;
            Ok(std::mem::take(&mut *lock()))
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_player_enters_from_the_outside_and_leaves_from_the_inside()
    -> Result<(), Box<dyn Error>> {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let crossings = Arc::new(Crossings::default());
        (server.plugin_manager).register_blocking(crossings.clone(), EventPriority::Normal, None);
        let (player, _peer) = java_sound_recipient(&server, &world, "player")?;
        let walk_to = |x: f64| {
            player.get_entity().set_pos(Vector3::new(x, 64.0, x));
            player.tick_areas();
        };

        world
            .areas
            .set([area("room", 4.0, 6.0), area("house", 0.0, 10.0)]);
        walk_to(5.0);
        assert_eq!(crossings.next(2).await?, ["+house", "+room"]);
        walk_to(4.5);
        walk_to(8.0);
        assert_eq!(crossings.next(1).await?, ["-room"]);

        // An area that changes is still the same one, and one that is new was not crossed on foot
        world
            .areas
            .set([area("house", 0.0, 12.0), area("roof", 7.0, 9.0)]);
        player.tick_areas();
        assert_eq!(crossings.next(1).await?, ["+roof"]);

        player.leave_areas(&server).await;
        assert_eq!(crossings.next(2).await?, ["-roof", "-house"]);
        world.level.shutdown().await;
        Ok(())
    }
}
