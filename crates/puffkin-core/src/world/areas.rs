//! Areas that plugins set up.
//!
//! The server itself checks who crosses their borders and what is allowed in them, so that no
//! plugin has to be called for every move.

use std::{
    cmp::Ordering as Order,
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::{
        Arc, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard,
        atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering},
    },
};

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
use puffkin_util::math::{position::BlockPos, vector2::Vector2, vector3::Vector3};
use puffkin_world::world_info::data_files::{read_or_set_aside, write_saved_data};
use rustc_hash::FxHashMap;
use tracing::warn;
use uuid::Uuid;

use super::World;
use crate::entity::player::Player;

/// The rules that the server follows. Plugins can have others.
pub mod rule {
    pub const BUILD: &str = "build";
    pub const BREAK: &str = "break";
    /// Clicks on blocks and entities, such as doors, chests and villagers.
    pub const USE: &str = "use";
    pub const PVP: &str = "pvp";
    /// Everything that hurts a player.
    pub const DAMAGE: &str = "damage";
    /// Mobs that appear by themselves.
    pub const MOBS: &str = "mobs";
}

const SAVE_FILE: &str = "puffkin_areas.dat";
/// An area in more chunks than this is checked everywhere instead.
const MAX_INDEXED_CHUNKS: f64 = 4096.0;
const CHUNK_SIZE: f64 = 16.0;

/// A part of a world with its own rules.
#[derive(Clone, Debug, PartialEq)]
pub struct Area {
    /// The plugin that set it up.
    pub owner: String,
    /// Unique among the areas of the owner in this world.
    pub name: String,
    pub low: Vector3<f64>,
    /// The first position that is not in it anymore.
    pub high: Vector3<f64>,
    /// The x and z of the corners of an outline. A box has none.
    pub corners: Vec<(f64, f64)>,
    /// Which area decides where several overlap: the one with the highest order, and the smallest
    /// one of those.
    pub order: i32,
    /// Whether something is allowed. The next area decides about what is not in here.
    pub rules: BTreeMap<String, bool>,
    /// Those who may do everything that the rules forbid a player to do.
    pub members: BTreeSet<Uuid>,
    /// Makes everyone who has it a member.
    pub permission: Option<String>,
    pub is_saved: bool,
}

impl Area {
    /// Puts the lowest and the highest place in order and around the corners.
    ///
    /// Returns `false` for a shape without a size.
    pub fn fit(&mut self) -> bool {
        let (low, high) = (self.low, self.high);
        self.low = Vector3::new(low.x.min(high.x), low.y.min(high.y), low.z.min(high.z));
        self.high = Vector3::new(low.x.max(high.x), low.y.max(high.y), low.z.max(high.z));
        if !self.corners.is_empty() {
            let corners = || self.corners.iter();
            self.low.x = corners().map(|corner| corner.0).fold(f64::MAX, f64::min);
            self.high.x = corners().map(|corner| corner.0).fold(f64::MIN, f64::max);
            self.low.z = corners().map(|corner| corner.1).fold(f64::MAX, f64::min);
            self.high.z = corners().map(|corner| corner.1).fold(f64::MIN, f64::max);
        }
        let size = self.size();
        size.is_finite() && size > 0.0
    }

    fn size(&self) -> f64 {
        let sides = self.high - self.low;
        let base = if self.corners.is_empty() {
            sides.x * sides.z
        } else {
            let twice: f64 = self.edges().map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum();
            twice.abs() / 2.0
        };
        base * sides.y
    }

    fn edges(&self) -> impl Iterator<Item = ((f64, f64), (f64, f64))> {
        let next = self.corners.iter().cycle().skip(1);
        self.corners.iter().copied().zip(next.copied())
    }

    #[must_use]
    pub fn contains(&self, position: Vector3<f64>) -> bool {
        let is_between = |low: f64, value: f64, high: f64| low <= value && value < high;
        if !is_between(self.low.x, position.x, self.high.x)
            || !is_between(self.low.y, position.y, self.high.y)
            || !is_between(self.low.z, position.z, self.high.z)
        {
            return false;
        }
        // Whoever is inside crosses the outline an odd number of times on the way to one side
        let crossed = self.edges().filter(|(a, b)| {
            (a.1 > position.z) != (b.1 > position.z)
                && position.x < (b.0 - a.0) * (position.z - a.1) / (b.1 - a.1) + a.0
        });
        self.corners.is_empty() || crossed.count() % 2 == 1
    }

    /// Orders those first that decide over the others.
    fn compare(&self, other: &Self) -> Order {
        (other.order.cmp(&self.order))
            .then_with(|| self.size().total_cmp(&other.size()))
            .then_with(|| (&self.owner, &self.name).cmp(&(&other.owner, &other.name)))
    }

    #[must_use]
    pub fn is_same(&self, other: &Self) -> bool {
        self.name == other.name && self.owner == other.owner
    }

    /// The chunks it is in, or `None` if there are too many.
    fn chunks(&self) -> Option<impl Iterator<Item = Vector2<i32>> + use<>> {
        let chunk = |position: f64| (position / CHUNK_SIZE).floor();
        let (low_x, low_z) = (chunk(self.low.x), chunk(self.low.z));
        let (high_x, high_z) = (chunk(self.high.x), chunk(self.high.z));
        if (high_x - low_x + 1.0) * (high_z - low_z + 1.0) > MAX_INDEXED_CHUNKS {
            return None;
        }
        let xs = low_x as i32..=high_x as i32;
        Some(xs.flat_map(move |x| (low_z as i32..=high_z as i32).map(move |z| Vector2::new(x, z))))
    }

    fn to_nbt(&self) -> NbtCompound {
        let doubles = |values: &[f64]| values.iter().copied().map(NbtTag::Double).collect();
        let mut nbt = NbtCompound::new();
        nbt.put_string("owner", self.owner.clone());
        nbt.put_string("name", self.name.clone());
        nbt.put_list("low", doubles(&[self.low.x, self.low.y, self.low.z]));
        nbt.put_list("high", doubles(&[self.high.x, self.high.y, self.high.z]));
        let corners: Vec<_> = self.corners.iter().flat_map(|(x, z)| [*x, *z]).collect();
        nbt.put_list("corners", doubles(&corners));
        nbt.put_int("order", self.order);
        let mut rules = NbtCompound::new();
        for (rule, is_allowed) in &self.rules {
            rules.put_bool(rule, *is_allowed);
        }
        nbt.put_compound("rules", rules);
        let members = self.members.iter();
        let members = members.map(|id| NbtTag::String(id.to_string().into()));
        nbt.put_list("members", members.collect());
        if let Some(permission) = &self.permission {
            nbt.put_string("permission", permission.clone());
        }
        nbt
    }

    fn from_nbt(nbt: &NbtCompound) -> Option<Self> {
        let doubles = |name: &str| -> Option<Vec<f64>> {
            nbt.get_list(name)?
                .iter()
                .map(NbtTag::extract_double)
                .collect()
        };
        let position = |name: &str| match doubles(name)?[..] {
            [x, y, z] => Some(Vector3::new(x, y, z)),
            _ => None,
        };
        let corners = doubles("corners").unwrap_or_default();
        let rules = nbt.get_compound("rules")?;
        let members = nbt.get_list("members").unwrap_or_default().iter();
        let mut area = Self {
            owner: nbt.get_string("owner")?.to_owned(),
            name: nbt.get_string("name")?.to_owned(),
            low: position("low")?,
            high: position("high")?,
            corners: corners
                .as_chunks()
                .0
                .iter()
                .map(|[x, z]| (*x, *z))
                .collect(),
            order: nbt.get_int("order").unwrap_or_default(),
            rules: (rules.child_tags.iter())
                .filter_map(|(rule, value)| Some((rule.to_string(), value.extract_bool()?)))
                .collect(),
            members: members
                .filter_map(|id| Uuid::parse_str(id.extract_string()?).ok())
                .collect(),
            permission: nbt.get_string("permission").map(str::to_owned),
            is_saved: true,
        };
        area.fit().then_some(area)
    }
}

/// All areas of a world.
#[derive(Default)]
pub struct Areas {
    state: RwLock<State>,
    /// How many there are of plugins that run.
    active: AtomicUsize,
    /// Another one after every change, so that players look again which areas they are in.
    version: AtomicU32,
    is_unsaved: AtomicBool,
}

#[derive(Default)]
struct State {
    owners: BTreeMap<String, Owner>,
    /// Those of plugins that run.
    by_chunk: FxHashMap<Vector2<i32>, Vec<Arc<Area>>>,
    wide: Vec<Arc<Area>>,
}

#[derive(Default)]
struct Owner {
    is_running: bool,
    areas: BTreeMap<String, Arc<Area>>,
}

impl State {
    /// Lets the areas of a plugin take effect. Returns whether they did not before.
    fn start(&mut self, owner: &str) -> bool {
        let owner = self.owners.entry(owner.to_owned()).or_default();
        if std::mem::replace(&mut owner.is_running, true) {
            return false;
        }
        let areas: Vec<_> = owner.areas.values().cloned().collect();
        for area in &areas {
            self.add_to_index(area);
        }
        true
    }

    fn add_to_index(&mut self, area: &Arc<Area>) {
        match area.chunks() {
            Some(chunks) => {
                for chunk in chunks {
                    self.by_chunk.entry(chunk).or_default().push(area.clone());
                }
            }
            None => self.wide.push(area.clone()),
        }
    }

    fn remove_from_index(&mut self, area: &Arc<Area>) {
        let Some(chunks) = area.chunks() else {
            self.wide.retain(|other| !Arc::ptr_eq(other, area));
            return;
        };
        for chunk in chunks {
            if let Some(areas) = self.by_chunk.get_mut(&chunk) {
                areas.retain(|other| !Arc::ptr_eq(other, area));
                if areas.is_empty() {
                    self.by_chunk.remove(&chunk);
                }
            }
        }
    }

    fn at(&self, position: Vector3<f64>) -> impl Iterator<Item = &Arc<Area>> {
        let chunk = BlockPos::floored_v(position).chunk_position();
        let near = self.by_chunk.get(&chunk).into_iter().flatten();
        (near.chain(&self.wide)).filter(move |area| area.contains(position))
    }
}

impl Areas {
    pub(super) fn load(dimension_folder: &Path) -> Self {
        let areas = Self::default();
        let Some(data) = read_or_set_aside(dimension_folder, SAVE_FILE) else {
            return areas;
        };
        let mut state = areas.write();
        for tag in data.get_list("areas").unwrap_or_default() {
            let Some(area) = tag.extract_compound().and_then(Area::from_nbt) else {
                warn!("Skipping a broken area in {SAVE_FILE}");
                continue;
            };
            let owner = state.owners.entry(area.owner.clone()).or_default();
            owner.areas.insert(area.name.clone(), Arc::new(area));
        }
        drop(state);
        areas
    }

    /// Writes the saved ones if one of them has changed.
    pub(super) fn save(&self, dimension_folder: &Path) -> Result<(), String> {
        if !self.is_unsaved.swap(false, Ordering::AcqRel) {
            return Ok(());
        }
        let state = self.read();
        let areas = state.owners.values().flat_map(|owner| owner.areas.values());
        let areas = areas.filter(|area| area.is_saved);
        let mut data = NbtCompound::new();
        data.put_list(
            "areas",
            areas.map(|area| NbtTag::Compound(area.to_nbt())).collect(),
        );
        drop(state);
        write_saved_data(dimension_folder, SAVE_FILE, data).map_err(|error| {
            self.is_unsaved.store(true, Ordering::Release);
            format!("Failed to save areas: {error}")
        })
    }

    fn read(&self) -> RwLockReadGuard<'_, State> {
        self.state.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self) -> RwLockWriteGuard<'_, State> {
        self.state.write().unwrap_or_else(PoisonError::into_inner)
    }

    fn changed(&self, state: &State) {
        let running = state.owners.values().filter(|owner| owner.is_running);
        let count = running.map(|owner| owner.areas.len()).sum();
        self.active.store(count, Ordering::Release);
        self.version.fetch_add(1, Ordering::Release);
    }

    /// Whether no plugin that runs has one.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.active.load(Ordering::Acquire) == 0
    }

    #[must_use]
    pub fn version(&self) -> u32 {
        self.version.load(Ordering::Acquire)
    }

    /// Adds areas of a plugin that runs, or replaces those with the same names.
    pub fn set(&self, areas: impl IntoIterator<Item = Area>) {
        let mut state = self.write();
        for area in areas {
            state.start(&area.owner);
            let area = Arc::new(area);
            let owner = state.owners.entry(area.owner.clone()).or_default();
            let before = owner.areas.insert(area.name.clone(), area.clone());
            if area.is_saved || before.as_ref().is_some_and(|before| before.is_saved) {
                self.is_unsaved.store(true, Ordering::Release);
            }
            if let Some(before) = before {
                state.remove_from_index(&before);
            }
            state.add_to_index(&area);
        }
        self.changed(&state);
    }

    /// Returns whether there was one with this name.
    pub fn remove(&self, owner: &str, name: &str) -> bool {
        let mut state = self.write();
        let areas = state.owners.get_mut(owner).map(|owner| &mut owner.areas);
        let Some(area) = areas.and_then(|areas| areas.remove(name)) else {
            return false;
        };
        if area.is_saved {
            self.is_unsaved.store(true, Ordering::Release);
        }
        state.remove_from_index(&area);
        self.changed(&state);
        true
    }

    #[must_use]
    pub fn get(&self, owner: &str, name: &str) -> Option<Arc<Area>> {
        let state = self.read();
        state.owners.get(owner)?.areas.get(name).cloned()
    }

    /// Those that a plugin has set up.
    #[must_use]
    pub fn of(&self, owner: &str) -> Vec<Arc<Area>> {
        let state = self.read();
        let areas = state.owners.get(owner).map(|owner| owner.areas.values());
        areas.into_iter().flatten().cloned().collect()
    }

    /// Brings back the saved ones of a plugin that starts.
    pub(crate) fn start(&self, owner: &str) {
        let mut state = self.write();
        if state.start(owner) {
            self.changed(&state);
        }
    }

    /// Takes away those of a plugin that stops, and keeps only the saved ones for its next start.
    pub(crate) fn stop(&self, owner: &str) {
        let mut state = self.write();
        let Some(areas) = state.owners.get_mut(owner).filter(|owner| owner.is_running) else {
            return;
        };
        areas.is_running = false;
        let all: Vec<_> = areas.areas.values().cloned().collect();
        areas.areas.retain(|_, area| area.is_saved);
        for area in all {
            state.remove_from_index(&area);
        }
        self.changed(&state);
    }

    fn owners(&self) -> Vec<String> {
        self.read().owners.keys().cloned().collect()
    }

    /// Everything around a position, the one that decides first.
    #[must_use]
    pub fn at(&self, position: Vector3<f64>) -> Vec<Arc<Area>> {
        let mut areas: Vec<_> = self.read().at(position).cloned().collect();
        areas.sort_unstable_by(|a, b| a.compare(b));
        areas
    }

    /// The area that decides about a rule at a position, and what it says.
    fn deciding(&self, rule: &str, position: Vector3<f64>) -> Option<(Arc<Area>, bool)> {
        if self.is_empty() {
            return None;
        }
        let state = self.read();
        let areas = state.at(position);
        let with_rule = areas.filter_map(|area| Some((area, *area.rules.get(rule)?)));
        let (area, is_allowed) = with_rule.min_by(|(a, _), (b, _)| a.compare(b))?;
        Some((area.clone(), is_allowed))
    }
}

impl World {
    /// What the areas at a position say about a rule, or `None` if they do not say anything.
    ///
    /// With a player, everything is allowed to the members of the area that decides.
    #[must_use]
    pub fn area_rule(
        &self,
        rule: &str,
        position: Vector3<f64>,
        player: Option<&Player>,
    ) -> Option<bool> {
        let (area, is_allowed) = self.areas.deciding(rule, position)?;
        Some(is_allowed || player.is_some_and(|player| self.is_member(&area, player)))
    }

    fn is_member(&self, area: &Area, player: &Player) -> bool {
        let id = player.gameprofile.id;
        let has_permission = |permission: &String| {
            (self.server.upgrade().zip(self.get_player_by_uuid(id)))
                .is_some_and(|(server, player)| player.has_permission(&server, permission))
        };
        area.members.contains(&id) || area.permission.as_ref().is_some_and(has_permission)
    }

    /// Whether no area forbids this at a position.
    #[must_use]
    pub fn areas_allow(&self, rule: &str, position: Vector3<f64>, player: Option<&Player>) -> bool {
        self.area_rule(rule, position, player).unwrap_or(true)
    }

    /// Whether neither an area, the spawn protection nor the world border forbids a player to
    /// change a block. The last two are vanilla's `mayInteract`.
    #[must_use]
    pub fn may_change_block(&self, rule: &str, player: &Player, position: &BlockPos) -> bool {
        !self.is_in_spawn_protection(player, position)
            && self.is_inside_border(position)
            && self.areas_allow(rule, position.to_centered_f64(), Some(player))
    }

    /// Whether a mob may appear by itself at a block.
    #[must_use]
    pub fn may_mob_appear(&self, position: &BlockPos) -> bool {
        self.areas_allow(rule::MOBS, position.to_centered_f64(), None)
    }

    /// Brings back the saved areas of plugins that already run.
    pub(crate) fn start_areas(&self) {
        let Some(server) = self.server.upgrade() else {
            return;
        };
        for owner in self.areas.owners() {
            if (server.plugin_manager.active_plugin_context(&owner)).is_some() {
                self.areas.start(&owner);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(name: &str, low: (f64, f64), high: (f64, f64)) -> Area {
        Area {
            owner: "test".to_owned(),
            name: name.to_owned(),
            low: Vector3::new(low.0, 60.0, low.1),
            high: Vector3::new(high.0, 70.0, high.1),
            corners: Vec::new(),
            order: 0,
            rules: BTreeMap::new(),
            members: BTreeSet::new(),
            permission: None,
            is_saved: false,
        }
    }

    fn with_rule(mut area: Area, rule: &str, is_allowed: bool) -> Area {
        area.rules.insert(rule.to_owned(), is_allowed);
        area
    }

    fn names(areas: &Areas, x: f64, z: f64) -> Vec<String> {
        let at = areas.at(Vector3::new(x, 64.0, z));
        at.iter().map(|area| area.name.clone()).collect()
    }

    #[test]
    fn an_outline_contains_what_is_between_its_corners() {
        // An L, whose bounds are 10 by 10
        let mut l = area("l", (0.0, 0.0), (0.0, 0.0));
        l.corners = vec![
            (0.0, 0.0),
            (10.0, 0.0),
            (10.0, 4.0),
            (4.0, 4.0),
            (4.0, 10.0),
            (0.0, 10.0),
        ];
        assert!(l.fit());
        assert!((l.size() - 640.0).abs() < 1e-9);
        let contains = |x, y, z| l.contains(Vector3::new(x, y, z));
        assert!(contains(0.0, 60.0, 0.0) && contains(9.0, 65.0, 1.0) && contains(1.0, 65.0, 9.0));
        assert!(!contains(5.0, 65.0, 5.0));
        // A border belongs to one side only, so that areas next to each other do not overlap
        assert!(!contains(10.0, 65.0, 1.0) && !contains(1.0, 70.0, 1.0));

        assert!(!area("flat", (1.0, 1.0), (1.0, 5.0)).fit());
        assert!(!area("endless", (0.0, 0.0), (f64::INFINITY, 5.0)).fit());
        assert!(!area("nothing", (f64::NAN, 0.0), (5.0, 5.0)).fit());
    }

    #[test]
    fn the_smallest_area_with_the_highest_order_decides() {
        let areas = Areas::default();
        let lobby = with_rule(
            area("lobby", (-500.0, -500.0), (500.0, 500.0)),
            "pvp",
            false,
        );
        areas.set([
            with_rule(lobby, "build", false),
            with_rule(area("arena", (0.0, 0.0), (20.0, 20.0)), "pvp", true),
            area("shop", (5.0, 5.0), (8.0, 8.0)),
            area("world", (-3e7, -3e7), (3e7, 3e7)),
        ]);
        assert_eq!(names(&areas, 6.0, 6.0), ["shop", "arena", "lobby", "world"]);
        assert_eq!(names(&areas, -400.0, 17.0), ["lobby", "world"]);
        assert_eq!(names(&areas, 5000.0, 0.0), ["world"]);

        let rule = |rule: &str, x| {
            let deciding = areas.deciding(rule, Vector3::new(x, 64.0, 6.0))?;
            Some((deciding.0.name.clone(), deciding.1))
        };
        assert_eq!(rule("pvp", 6.0), Some(("arena".to_owned(), true)));
        assert_eq!(rule("build", 6.0), Some(("lobby".to_owned(), false)));
        assert_eq!(rule("pvp", 50.0), Some(("lobby".to_owned(), false)));
        assert_eq!(rule("mobs", 6.0), None);

        let mut event = with_rule(area("world", (-3e7, -3e7), (3e7, 3e7)), "pvp", false);
        event.order = 1;
        areas.set([event]);
        assert_eq!(rule("pvp", 6.0), Some(("world".to_owned(), false)));
        assert!(areas.remove("test", "world") && !areas.remove("test", "world"));
        assert_eq!(rule("pvp", 6.0), Some(("arena".to_owned(), true)));
    }

    #[test]
    fn saved_areas_wait_for_their_plugin() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let areas = Areas::default();
        let mut plot = with_rule(area("plot", (0.0, 0.0), (16.0, 16.0)), "build", false);
        plot.corners = vec![(0.0, 0.0), (16.0, 0.0), (0.0, 16.0)];
        plot.members.insert(Uuid::from_u128(7));
        plot.permission = Some("plots.admin".to_owned());
        plot.order = -3;
        plot.is_saved = true;
        areas.set([plot.clone(), area("game", (0.0, 0.0), (9.0, 9.0))]);
        areas.save(folder.path())?;

        areas.stop("test");
        assert!(areas.is_empty() && names(&areas, 1.0, 1.0).is_empty());
        areas.start("test");
        assert_eq!(names(&areas, 1.0, 1.0), ["plot"]);

        let loaded = Areas::load(folder.path());
        assert!(loaded.is_empty() && names(&loaded, 1.0, 1.0).is_empty());
        loaded.start("test");
        assert_eq!(*loaded.at(Vector3::new(1.0, 64.0, 1.0))[0], plot);

        assert!(loaded.remove("test", "plot"));
        loaded.save(folder.path())?;
        assert!(Areas::load(folder.path()).of("test").is_empty());
        Ok(())
    }
}
