//! Characters that players can talk to
//!
//! An [`Npc`] looks like a player, stands where you put it and runs a closure when a player clicks
//! it. Nobody can push or hurt it
//!
//! ```rust,ignore
//! Npc::new("guide", (0.5, 64.0, 0.5))
//!     .name("<gold>Guide")
//!     .description("<gray>Knows the way")
//!     .skin(Skin::of_player("Notch"))
//!     .look_at_players(8.0)
//!     .says(["Hello!", "The shop is <green>behind you</green>."])
//!     .on_click(async |player, _npc| open_shop(&player).await)
//!     .spawn(&world)
//!     .await?;
//! ```
//!
//! # Two kinds
//!
//! An `Npc` is only a picture that the server sends to players nearby. It costs almost nothing,
//! other plugins and commands do not find it, and it is never saved. It is gone when the plugin
//! unloads, so spawn it in [`on_load`](crate::Plugin::on_load) and it is there again after a restart
//!
//! With [`in_world`](Npc::in_world) it is a mannequin in the world, for commands, other plugins and
//! mobs. The world saves it, and it stays when somebody removes the plugin. Spawn it in `on_load`
//! as well: the mannequin that is already there gets the new name, skin and so on
//!
//! Each id exists once in either case. Spawning it again replaces the one before
//!
//! # Walking
//!
//! An NPC finds its way like a mob: around walls, up stairs, through wooden doors and water. It
//! only walks while a player sees it, and does not look at players meanwhile
//!
//! ```rust,ignore
//! // From the start and for good
//! Npc::new("guard", (0.5, 64.0, 0.5))
//!     .walks(Route::new([(0.5, 64.0, 0.5), (20.5, 64.0, 0.5)]).back_and_forth())
//!     .spawn(&world)
//!     .await?;
//!
//! // When something happens
//! let guide = SpawnedNpc::find("guide").ok_or("No guide")?;
//! if guide.walk_to((20.5, 64.0, 3.5)).await == WalkEnd::Arrived {
//!     guide.talk_to(&player);
//! }
//! guide.follow(player.as_entity(), 3.0);
//! ```
//!
//! It stands still while it says its lines and while the closure of [`on_click`](Npc::on_click)
//! runs, and goes on after that. If the closure sends it somewhere, it goes there at once
//!
//! # For each player
//!
//! [`name_for`](Npc::name_for) and [`description_for`](Npc::description_for) make texts for one
//! player each, such as in their language. [`Player::hide_entity`](crate::Player::hide_entity) hides
//! the [`entity`](SpawnedNpc::entity) from one player
//!
//! # Bedrock
//!
//! Bedrock players see and click the same `Npc`. The description is a second line of its name for
//! them, and they only see the pose [`Crouching`](NpcPose::Crouching)

mod walking;

use std::{
    collections::BTreeMap,
    hash::{BuildHasher, RandomState},
    sync::{Arc, Mutex, Once},
    time::{Duration, Instant},
};

use crate::{
    Entity, EntityData, EntityType, EquipmentSlot, ItemStack, Player, Result, Server, Skin,
    TextComponent, World,
    common::{NbtTree, Position},
    ext::uuid::UuidKey,
    host::{
        player::EntityText,
        sounds::{Sound, SoundCategory},
        uuid::Uuid,
    },
    registry::lock,
    runtime, scheduler,
    shown::{self, CLICK_PAUSE, Clicked, Pauses, Shown, TextFor},
};

/// Somebody who stands at the border would come close again and again
const VISIT_PAUSE: Duration = Duration::from_secs(10);
const TICKS_BETWEEN_LOOKS: u64 = 10;
const TICKS_PER_LINE: u32 = 30;
/// After the last line, before the first one comes again
const TALK_PAUSE: Duration = Duration::from_secs(2);

pub use crate::host::walking::WalkEnd;
pub use walking::{Route, Walk};
use walking::{Standing, Walking};

static NPCS: Mutex<BTreeMap<String, SpawnedNpc>> = Mutex::new(BTreeMap::new());

type Action = shown::Action<SpawnedNpc>;

/// How an [`Npc`] stands
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NpcPose {
    #[default]
    Standing,
    Crouching,
    Swimming,
    /// As with an elytra
    Flying,
    Sleeping,
}

impl NpcPose {
    const fn name(self) -> &'static str {
        match self {
            Self::Standing => "standing",
            Self::Crouching => "crouching",
            Self::Swimming => "swimming",
            Self::Flying => "fall_flying",
            Self::Sleeping => "sleeping",
        }
    }
}

const fn slot_path(slot: EquipmentSlot) -> &'static str {
    match slot {
        EquipmentSlot::MainHand => "equipment.mainhand",
        EquipmentSlot::OffHand => "equipment.offhand",
        EquipmentSlot::Feet => "equipment.feet",
        EquipmentSlot::Legs => "equipment.legs",
        EquipmentSlot::Chest => "equipment.chest",
        EquipmentSlot::Head => "equipment.head",
        EquipmentSlot::Body => "equipment.body",
        EquipmentSlot::Saddle => "equipment.saddle",
    }
}

#[derive(Default)]
struct Behavior {
    name_for: Option<TextFor>,
    description_for: Option<TextFor>,
    on_click: Option<Action>,
    on_near: Option<(f64, Action)>,
    pause: Option<Duration>,
    lines: Vec<String>,
    is_random: bool,
    voice: Option<Sound>,
}

/// A character to be spawned, see the [module docs](self)
#[must_use = "a character appears once it is spawned"]
pub struct Npc {
    id: String,
    position: Position,
    rotation: (f32, f32),
    is_in_world: bool,
    name: Option<TextComponent>,
    description: Option<TextComponent>,
    skin: Option<Skin>,
    pose: NpcPose,
    is_left_handed: bool,
    equipment: Vec<(EquipmentSlot, ItemStack)>,
    look_range: f64,
    speed: f64,
    route: Option<Route>,
    behavior: Behavior,
}

impl Npc {
    /// A character with an id of your choice, which your plugin uses once
    pub fn new(id: impl Into<String>, position: Position) -> Self {
        Self {
            id: id.into(),
            position,
            rotation: (0.0, 0.0),
            is_in_world: false,
            name: None,
            description: None,
            skin: None,
            pose: NpcPose::Standing,
            is_left_handed: false,
            equipment: Vec::new(),
            look_range: 0.0,
            speed: 1.0,
            route: None,
            behavior: Behavior::default(),
        }
    }

    /// Makes it a mannequin that the world knows and saves, see [Two kinds](self#two-kinds)
    pub const fn in_world(mut self) -> Self {
        self.is_in_world = true;
        self
    }

    /// The direction it looks in, as the game shows it with F3
    pub const fn rotation(mut self, yaw: f32, pitch: f32) -> Self {
        self.rotation = (yaw, pitch);
        self
    }

    pub fn name(mut self, name: impl Into<TextComponent>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// A second line below the name, which players see from close up
    pub fn description(mut self, description: impl Into<TextComponent>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Makes a name for each player, in place of the common one
    ///
    /// The closure runs for everyone who joins or changes their language. Use
    /// [`SpawnedNpc::update_for`] when something else in it changes
    pub fn name_for(
        mut self,
        name: impl Fn(&Player) -> TextComponent + Send + Sync + 'static,
    ) -> Self {
        self.behavior.name_for = Some(Box::new(name));
        self
    }

    /// Makes a second line for each player, as [`name_for`](Self::name_for) does with the name
    pub fn description_for(
        mut self,
        description: impl Fn(&Player) -> TextComponent + Send + Sync + 'static,
    ) -> Self {
        self.behavior.description_for = Some(Box::new(description));
        self
    }

    pub fn skin(mut self, skin: Skin) -> Self {
        self.skin = Some(skin);
        self
    }

    pub const fn pose(mut self, pose: NpcPose) -> Self {
        self.pose = pose;
        self
    }

    /// Lets it hold the item of the main hand in the left one
    pub const fn left_handed(mut self) -> Self {
        self.is_left_handed = true;
        self
    }

    /// Lets it wear or hold an item
    pub fn equipment(mut self, slot: EquipmentSlot, item: impl Into<ItemStack>) -> Self {
        self.equipment.push((slot, item.into()));
        self
    }

    /// Lets it look at each player who is at most this many blocks away
    ///
    /// Everyone sees that it looks at them, even if several players are close
    pub const fn look_at_players(mut self, distance: f64) -> Self {
        self.look_range = distance;
        self
    }

    /// Lets it walk this route once it is there, see [Walking](self#walking)
    pub fn walks(mut self, route: Route) -> Self {
        self.route = Some(route);
        self
    }

    /// Lets it stroll around within this many blocks, see [`Route::around`]
    pub fn wanders(self, radius: f64) -> Self {
        let position = self.position;
        self.walks(Route::around(position, radius))
    }

    /// How fast it walks. 1 is the speed of a player who walks, 1.3 the one of a player who sprints
    pub const fn walk_speed(mut self, speed: f64) -> Self {
        self.speed = speed;
        self
    }

    /// Runs a closure when a player clicks it with any button
    ///
    /// The server does not wait for the closure. More clicks of the same player do nothing until it
    /// is done, and neither do those within the [`pause`](Self::pause)
    pub fn on_click(
        mut self,
        on_click: impl AsyncFn(Player, SpawnedNpc) + Send + Sync + 'static,
    ) -> Self {
        let on_click = Arc::new(on_click);
        self.behavior.on_click = Some(shown::action(async move |player, npc: SpawnedNpc| {
            let _standing = Standing::click(&npc);
            on_click(player, npc).await;
        }));
        self
    }

    /// Runs a closure when a player comes closer than this many blocks
    ///
    /// It runs again for the same player when they have left and the [`pause`](Self::pause) is over
    pub fn on_near(
        mut self,
        distance: f64,
        on_near: impl AsyncFn(Player, SpawnedNpc) + Send + Sync + 'static,
    ) -> Self {
        self.behavior.on_near = Some((distance, shown::action(on_near)));
        self
    }

    /// How long a player has to wait after a click until the next one counts, and after they came
    /// close until that counts again
    ///
    /// Without it, that is half a second for a click and ten seconds for coming close
    pub const fn pause(mut self, pause: Duration) -> Self {
        self.behavior.pause = Some(pause);
        self
    }

    /// Lets it say these lines one after the other to a player who clicks it
    ///
    /// They only read them themselves, in the chat. [`SpawnedNpc::talk_to`] starts it without a click
    pub fn says<L: Into<String>>(mut self, lines: impl IntoIterator<Item = L>) -> Self {
        self.behavior.lines = lines.into_iter().map(Into::into).collect();
        self.behavior.is_random = false;
        self
    }

    /// Lets it say one of these lines at random to a player who clicks it
    ///
    /// A player hears all lines before one comes again
    pub fn says_one_of<L: Into<String>>(self, lines: impl IntoIterator<Item = L>) -> Self {
        let mut npc = self.says(lines);
        npc.behavior.is_random = true;
        npc
    }

    /// The sound a player hears when it starts to talk
    pub const fn voice(mut self, sound: Sound) -> Self {
        self.behavior.voice = Some(sound);
        self
    }

    /// Everything that the entity has, also what it has not, because it may have it from before
    fn data(&mut self, uuid: Uuid) -> EntityData {
        let (yaw, pitch) = self.rotation;
        let profile = self.skin.as_ref().map(Skin::profile);
        let mut data = EntityData::new([
            ("UUID", uuid_tree(uuid)),
            ("Rotation", NbtTree::list([yaw.into(), pitch.into()])),
            ("CustomNameVisible", true.into()),
            ("Invulnerable", true.into()),
            ("NoGravity", true.into()),
            ("immovable", true.into()),
            ("pose", self.pose.name().into()),
            ("main_hand", hand(self.is_left_handed).into()),
            ("equipment", NbtTree::compound([])),
            ("profile", profile.unwrap_or_else(|| NbtTree::compound([]))),
            ("puffkin:look_range", self.look_range.into()),
            ("hide_description", (!self.has_description()).into()),
        ]);
        data.texts = vec![
            ("CustomName".into(), self.name.take()),
            ("description".into(), self.description.take()),
        ];
        data.items = (self.equipment.drain(..))
            .map(|(slot, item)| (slot_path(slot).to_owned(), item))
            .collect();
        data
    }

    const fn has_description(&self) -> bool {
        self.description.is_some() || self.behavior.description_for.is_some()
    }

    /// Puts it into a world and replaces the one that has the same id
    ///
    /// # Errors
    ///
    /// If another plugin does not let it spawn, which only happens to one that is
    /// [`in_world`](Self::in_world)
    pub async fn spawn(mut self, world: &World) -> Result<SpawnedNpc> {
        let uuid = uuid(&runtime::metadata().name, &self.id);
        let data = self.data(uuid);
        let before = lock(&NPCS).remove(&self.id);
        if let Some(before) = &before {
            before.leave();
        }
        let known = world.get_entity_by_uuid(uuid);
        let entity = if self.is_in_world {
            self.spawn_in_world(world, known, data).await?
        } else {
            // It was in the world in an earlier version of the plugin
            if let Some(known) = known {
                known.remove();
            }
            (world.show_entity(EntityType::Mannequin, self.position, data)).await
        };
        if let Some(before) = before
            && !(self.is_in_world && before.0.is_in_world)
        {
            before.entity().remove();
        }
        let npc = SpawnedNpc(Arc::new(State {
            id: self.id,
            uuid,
            is_in_world: self.is_in_world,
            body: Mutex::new(entity.into()),
            behavior: self.behavior,
            walking: Walking::new(self.speed),
            clicks: Arc::default(),
            visits: Arc::default(),
            visitors: Mutex::default(),
        }));
        lock(&NPCS).insert(npc.0.id.clone(), npc.clone());
        shown::add(npc.0.clone());
        look_for_visitors();
        if let Some(route) = self.route {
            npc.walk(route);
        }
        Ok(npc)
    }

    async fn spawn_in_world(
        &self,
        world: &World,
        known: Option<Entity>,
        data: EntityData,
    ) -> Result<Entity> {
        let Some(known) = known else {
            let spawned = world
                .spawn_entity_with_data(EntityType::Mannequin, self.position, data)
                .await;
            return spawned.ok_or_else(|| format!("The NPC {} is not allowed here", self.id));
        };
        let (yaw, pitch) = self.rotation;
        known.set_data(data).await;
        (known.teleport_with_rotation(self.position, yaw, pitch, known.get_world())).await;
        Ok(known)
    }
}

struct Body {
    entity: Arc<Entity>,
    id: i32,
}

impl From<Entity> for Body {
    fn from(entity: Entity) -> Self {
        Self {
            id: entity.get_id() as i32,
            entity: Arc::new(entity),
        }
    }
}

struct State {
    id: String,
    uuid: Uuid,
    is_in_world: bool,
    body: Mutex<Body>,
    behavior: Behavior,
    walking: Walking,
    clicks: Arc<Pauses>,
    visits: Arc<Pauses>,
    visitors: Mutex<BTreeMap<UuidKey, Visitor>>,
}

impl State {
    fn entity(&self) -> Arc<Entity> {
        let mut body = lock(&self.body);
        // One in the world is a new entity each time its chunk loads
        if self.is_in_world
            && !body.entity.is_valid()
            && let Some(loaded) = (body.entity.get_world()).get_entity_by_uuid(self.uuid)
        {
            *body = loaded.into();
        }
        Arc::clone(&body.entity)
    }

    fn is(&self, clicked: &Clicked) -> bool {
        // One in the world has another ID once its chunk was loaded again
        lock(&self.body).id == clicked.entity_id
            || self.is_in_world && clicked.uuid() == Some(self.uuid)
    }
}

impl Shown for State {
    fn click(self: Arc<Self>, clicked: &Clicked) -> bool {
        if !self.is(clicked) {
            return false;
        }
        let npc = SpawnedNpc(self);
        npc.talk_to(&clicked.player);
        let behavior = &npc.0.behavior;
        if let Some(on_click) = &behavior.on_click {
            let pause = behavior.pause.unwrap_or(CLICK_PAUSE);
            let player = clicked.player.clone();
            (npc.0.clicks).run(on_click, player, npc.clone(), pause);
        }
        true
    }

    fn update_for(&self, player: &Player) {
        let behavior = &self.behavior;
        for (part, text) in [
            (EntityText::Name, &behavior.name_for),
            (EntityText::Description, &behavior.description_for),
        ] {
            if let Some(text) = text {
                player.set_entity_text(&self.entity(), part, Some(text(player)));
            }
        }
    }

    fn forget(&self, player: UuidKey) {
        self.clicks.forget(player);
        self.visits.forget(player);
        lock(&self.visitors).remove(&player);
    }
}

/// An [`Npc`] that players see
#[derive(Clone)]
pub struct SpawnedNpc(Arc<State>);

impl SpawnedNpc {
    /// The one with this id, if it is there
    #[must_use]
    pub fn find(id: &str) -> Option<Self> {
        lock(&NPCS).get(id).cloned()
    }

    #[must_use]
    pub fn id(&self) -> &str {
        &self.0.id
    }

    /// The mannequin that players see, for everything that has no function here
    #[must_use]
    pub fn entity(&self) -> Arc<Entity> {
        self.0.entity()
    }

    pub async fn set_name(&self, name: impl Into<TextComponent>) {
        let data = EntityData::new([]).text("CustomName", name);
        self.entity().set_data(data).await;
    }

    pub async fn set_description(&self, description: impl Into<TextComponent>) {
        let data = EntityData::new([("hide_description", false.into())]);
        let data = data.text("description", description);
        self.entity().set_data(data).await;
    }

    pub async fn set_skin(&self, skin: &Skin) {
        self.entity().set_mannequin_skin(skin).await;
    }

    pub async fn set_pose(&self, pose: NpcPose) {
        let data = EntityData::new([("pose", pose.name().into())]);
        self.entity().set_data(data).await;
    }

    /// Lets it wear or hold an item. An empty one takes away what is there
    pub async fn set_equipment(&self, slot: EquipmentSlot, item: impl Into<ItemStack>) {
        let data = EntityData::new([]).item(slot_path(slot), item);
        self.entity().set_data(data).await;
    }

    /// Puts it somewhere else in the same world. A way that it is on goes on from there
    pub async fn move_to(&self, position: Position, yaw: f32, pitch: f32) {
        let entity = self.entity();
        (entity.teleport_with_rotation(position, yaw, pitch, entity.get_world())).await;
    }

    /// Makes the texts of [`Npc::name_for`] and [`Npc::description_for`] again for a player
    pub fn update_for(&self, player: &Player) {
        self.0.update_for(player);
    }

    /// Says its lines to a player, unless it is still talking to them
    pub fn talk_to(&self, player: &Player) {
        let behavior = &self.0.behavior;
        let count = behavior.lines.len();
        let lines = {
            let mut visitors = lock(&self.0.visitors);
            let visitor = visitors.entry(player.get_id().key()).or_default();
            visitor.start_talk(Instant::now(), count, behavior.is_random)
        };
        if !lines.is_empty() {
            let standing = Standing::talk(self);
            let ticks = u64::from(TICKS_PER_LINE) * lines.len() as u64;
            scheduler::schedule_delayed_task(ticks, move |_| async move { drop(standing) });
        }
        for (line, ticks) in lines
            .into_iter()
            .zip((0..).step_by(TICKS_PER_LINE as usize))
        {
            if ticks == 0 {
                if let Some(voice) = behavior.voice {
                    let position = self.entity().get_position();
                    player.play_sound_at(position, voice, SoundCategory::Voice, 1.0, 1.0);
                }
                self.say(line, player);
            } else {
                let (npc, player) = (self.clone(), player.clone());
                scheduler::schedule_delayed_task(ticks, move |_| async move {
                    if player.as_entity().is_valid() {
                        npc.say(line, &player);
                    }
                });
            }
        }
    }

    fn say(&self, line: usize, player: &Player) {
        let behavior = &self.0.behavior;
        let Some(line) = behavior.lines.get(line) else {
            return;
        };
        let name = (behavior.name_for.as_ref()).map_or_else(
            || self.entity().get_custom_name(),
            |name| Some(name(player)),
        );
        let start = name.map_or_else(
            || TextComponent::text(""),
            |name| (TextComponent::text("").add_child(name)).add_child(TextComponent::text(": ")),
        );
        let message = start.add_child(TextComponent::from_mini_message(line));
        player.send_system_message(message, false);
    }

    /// Takes it away for good, also one that is [in the world](Npc::in_world)
    pub fn remove(&self) {
        let mut npcs = lock(&NPCS);
        if (npcs.get(&self.0.id)).is_some_and(|npc| Arc::ptr_eq(&npc.0, &self.0)) {
            npcs.remove(&self.0.id);
        }
        drop(npcs);
        self.leave();
        self.entity().remove();
    }

    /// Stops to notice players
    fn leave(&self) {
        self.stop_walking();
        let shown: Arc<dyn Shown> = self.0.clone();
        shown::remove(&shown);
    }
}

/// What an NPC remembers of a player until they leave
#[derive(Default)]
struct Visitor {
    is_near: bool,
    talks_until: Option<Instant>,
    /// The lines that they have not heard yet, if they come at random
    unheard: Vec<usize>,
    last_line: Option<usize>,
}

impl Visitor {
    /// The lines to say, which are none while it still talks
    fn start_talk(&mut self, now: Instant, count: usize, is_random: bool) -> Vec<usize> {
        if count == 0 || self.talks_until.is_some_and(|until| now < until) {
            return Vec::new();
        }
        let lines = if is_random {
            vec![self.random_line(count)]
        } else {
            (0..count).collect()
        };
        let ticks = TICKS_PER_LINE * lines.len() as u32;
        self.talks_until = Some(now + Duration::from_millis(50) * ticks + TALK_PAUSE);
        lines
    }

    fn random_line(&mut self, count: usize) -> usize {
        if self.unheard.is_empty() {
            self.unheard = (0..count).collect();
        }
        // The first line of a new round can be the last one of the round before
        let is_new = |line: &usize| Some(*line) != self.last_line || count == 1;
        let candidates: Vec<usize> = self.unheard.iter().copied().filter(is_new).collect();
        let random = RandomState::new().hash_one(0) as usize;
        let line = candidates[random % candidates.len()];
        self.unheard.retain(|unheard| *unheard != line);
        self.last_line = Some(line);
        line
    }
}

const fn hand(is_left: bool) -> &'static str {
    if is_left { "left" } else { "right" }
}

/// The same for the same id after each restart, so that the world has it only once
fn uuid(plugin: &str, id: &str) -> Uuid {
    // FNV-1a
    const OFFSET: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;
    /// Version 8, whose bits have no fixed meaning
    const VERSION: u128 = 0x8000u128 << 64;
    const VARIANT: u128 = 0x8000_0000_0000_0000;

    let bytes = plugin.bytes().chain([0]).chain(id.bytes());
    let hash = bytes.fold(OFFSET, |hash, byte| {
        (hash ^ u128::from(byte)).wrapping_mul(PRIME)
    });
    let hash = hash & !(0xf000u128 << 64) & !0xc000_0000_0000_0000 | VERSION | VARIANT;
    Uuid {
        high: (hash >> 64) as u64,
        low: hash as u64,
    }
}

fn uuid_tree(uuid: Uuid) -> NbtTree {
    let parts = [uuid.high >> 32, uuid.high, uuid.low >> 32, uuid.low];
    NbtTree::int_array(parts.map(|part| part as i32))
}

fn look_for_visitors() {
    static LOOKING: Once = Once::new();
    LOOKING.call_once(|| {
        scheduler::schedule_repeating_task(TICKS_BETWEEN_LOOKS, TICKS_BETWEEN_LOOKS, find_visitors);
    });
}

async fn find_visitors(server: Server) {
    let npcs: Vec<SpawnedNpc> = lock(&NPCS).values().cloned().collect();
    for npc in npcs {
        let behavior = &npc.0.behavior;
        let Some((distance, on_near)) = &behavior.on_near else {
            continue;
        };
        let entity = npc.entity();
        let players =
            server.get_nearby_players(&entity.get_world(), entity.get_position(), *distance);
        let near: Vec<(UuidKey, Player)> = (players.into_iter())
            .map(|player| (player.get_id().key(), player))
            .collect();
        let new = {
            let mut visitors = lock(&npc.0.visitors);
            for (player, visitor) in visitors.iter_mut() {
                visitor.is_near &= near.iter().any(|(key, _)| key == player);
            }
            let is_new = |(player, _): &(UuidKey, Player)| {
                let visitor = visitors.entry(*player).or_default();
                !std::mem::replace(&mut visitor.is_near, true)
            };
            near.into_iter().filter(is_new).collect::<Vec<_>>()
        };
        for (_, player) in new {
            let pause = behavior.pause.unwrap_or(VISIT_PAUSE);
            (npc.0.visits).run(on_near, player, npc.clone(), pause);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_always_has_the_same_uuid() {
        let guide = uuid("shop", "guide");
        assert_eq!(guide.to_string(), "c3f04fc2-4a13-8a6c-b0af-3d8dae1192c1");
        assert_ne!(guide, uuid("shop", "guard"));
        // Not the same letters in another order of plugin and id
        assert_ne!(uuid("a", "bc"), uuid("ab", "c"));
    }

    #[test]
    fn lines_come_in_order_and_not_twice_at_once() {
        let mut visitor = Visitor::default();
        let start = Instant::now();
        assert_eq!(visitor.start_talk(start, 3, false), [0, 1, 2]);
        let second = Duration::from_secs(1);
        assert!(visitor.start_talk(start + second * 6, 3, false).is_empty());
        assert_eq!(visitor.start_talk(start + second * 7, 3, false).len(), 3);
        assert!(Visitor::default().start_talk(start, 0, true).is_empty());
    }

    #[test]
    fn random_lines_come_once_each_and_never_twice_in_a_row() {
        let mut visitor = Visitor::default();
        let mut last = None;
        for _ in 0..50 {
            let mut round: Vec<usize> = (0..4).map(|_| visitor.random_line(4)).collect();
            assert_ne!(round.first().copied(), last);
            last = round.last().copied();
            round.sort_unstable();
            assert_eq!(round, [0, 1, 2, 3]);
        }
        assert_eq!(Visitor::default().random_line(1), 0);
    }
}
