//! Texts, items and blocks that float in the air
//!
//! A [`Hologram`] has its lines below each other and keeps the distances between them right, also
//! when a line changes
//!
//! ```rust,ignore
//! let ranking = Hologram::new((0.5, 66.0, 0.5))
//!     .line("<gold>Top players")
//!     .item(ItemStack::of("diamond", 1))
//!     .line("1. Nobody yet")
//!     .spawn(&world)
//!     .await;
//! ranking.set_line(2, "1. Alex").await;
//! ```
//!
//! # Lines that move
//!
//! A [`HologramLine`] can turn, float up and down and grow. The clients move it themselves, so that
//! it is smooth and the server only tells them where to go a few times in each round
//!
//! ```rust,ignore
//! let diamond = HologramLine::item(ItemStack::of("diamond", 1))
//!     .turn(Duration::from_secs(4))
//!     .float(0.2, Duration::from_secs(3));
//! Hologram::new(position).line("<aqua>Shop").line(diamond).spawn(&world).await;
//! ```
//!
//! # On an entity
//!
//! [`spawn_on`](Hologram::spawn_on) puts it above the head of an entity or a player, where it moves
//! along. That makes a name with several lines. It is gone when the entity is
//!
//! # For each player
//!
//! [`HologramLine::text_for`] makes a text for one player each, such as in their language, and
//! [`Hologram::visible_to`] decides who sees it
//!
//! # After a restart
//!
//! A hologram is only a picture that the server sends to players nearby. It is never saved and gone
//! when the plugin unloads, so spawn it in [`on_load`](crate::Plugin::on_load) and it is there once
//!
//! # Bedrock
//!
//! Bedrock players see the texts. They only see items and blocks if they take the resource pack that
//! the server offers them, and they cannot click a hologram

use std::{
    f32::consts::TAU,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

use crate::{
    Entity, EntityData, EntityType, ItemStack, Player, Result, Server, TextComponent, World,
    common::{ArgbColor, NbtTree, Position},
    display::{
        BillboardMode, DisplayEntity, DisplayTransformation, EntityDisplayExt,
        TransformationBuilder,
    },
    ext::uuid::UuidKey,
    host::{player::EntityText, uuid::Uuid},
    keys,
    registry::lock,
    runtime,
    scheduler::{self, MILLIS_PER_TICK},
    shown::{self, Action, CLICK_PAUSE, Clicked, Pauses, Shown, TextFor},
};

/// Decides who sees a hologram
type Viewers = Box<dyn Fn(&Player) -> bool + Send + Sync>;

/// Ten pixels of a fortieth of a block
const TEXT_HEIGHT: f32 = 0.25;
const LETTER_WIDTH: f32 = 0.15;
const LINE_GAP: f32 = 0.05;
/// Of items and blocks, which are as large as a block otherwise
const ITEM_SCALE: f32 = 0.5;
/// Wider lines than that do not break
const LINE_WIDTH: i32 = 10_000;
/// What the game uses, black that is mostly see-through
const DEFAULT_BACKGROUND: i32 = 0x4000_0000;
/// Players would stand inside a wider box all the time, because it is as deep as it is wide
const MAX_BOX_WIDTH: f32 = 1.5;
/// How far a view range of 1 is
const VIEW_RANGE_BLOCKS: f32 = 64.0;

enum Content {
    Text(TextComponent),
    Item(ItemStack),
    Block(NbtTree),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Text,
    Item,
    Block,
}

impl Kind {
    const fn entity_type(self) -> EntityType {
        match self {
            Self::Text => EntityType::TextDisplay,
            Self::Item => EntityType::ItemDisplay,
            Self::Block => EntityType::BlockDisplay,
        }
    }
}

/// A line of a [`Hologram`]. A text or an item can be used in its place
#[must_use = "a line does nothing without a hologram"]
pub struct HologramLine {
    content: Content,
    text_for: Option<TextFor>,
    scale: f32,
    motion: Motion,
    background: i32,
    has_shadow: bool,
    is_seen_through_walls: bool,
}

impl HologramLine {
    fn new(content: Content, scale: f32) -> Self {
        Self {
            content,
            text_for: None,
            scale,
            motion: Motion::default(),
            background: DEFAULT_BACKGROUND,
            has_shadow: false,
            is_seen_through_walls: false,
        }
    }

    /// A line of text, which does not break. An empty one leaves a gap
    pub fn text(text: impl Into<TextComponent>) -> Self {
        Self::new(Content::Text(text.into()), 1.0)
    }

    /// Makes a text for each player
    ///
    /// The closure runs for everyone who joins or changes their language. Use
    /// [`SpawnedHologram::update_for`] when something else in it changes
    pub fn text_for(text: impl Fn(&Player) -> TextComponent + Send + Sync + 'static) -> Self {
        let mut line = Self::text(TextComponent::text(""));
        line.text_for = Some(Box::new(text));
        line
    }

    pub fn item(item: impl Into<ItemStack>) -> Self {
        Self::new(Content::Item(item.into()), ITEM_SCALE)
    }

    /// A block such as `stone` or `furnace[lit=true]`
    pub fn block(block: &str) -> Self {
        Self::new(Content::Block(block_state(block)), ITEM_SCALE)
    }

    /// How large it is. Without it, that is `1.0` for a text and `0.5` for an item or a block, which
    /// are half a block high then
    pub const fn scale(mut self, scale: f32) -> Self {
        self.scale = scale;
        self
    }

    /// Turns it around, once in this time
    pub const fn turn(mut self, time: Duration) -> Self {
        self.motion.turn = Some(time);
        self
    }

    /// Lets it float up by this many blocks and down again in this time
    pub const fn float(mut self, height: f32, time: Duration) -> Self {
        self.motion.float = Some((height, time));
        self
    }

    /// Lets it grow to this many times its size and shrink again in this time
    pub const fn grow(mut self, factor: f32, time: Duration) -> Self {
        self.motion.grow = Some((factor, time));
        self
    }

    /// The color behind a text. One with an alpha of 0 leaves only the letters
    pub const fn background(mut self, color: ArgbColor) -> Self {
        self.background = i32::from_be_bytes([color.a, color.r, color.g, color.b]);
        self
    }

    /// Gives the letters of a text a shadow
    pub const fn shadow(mut self) -> Self {
        self.has_shadow = true;
        self
    }

    /// Lets players read a text through blocks
    pub const fn through_walls(mut self) -> Self {
        self.is_seen_through_walls = true;
        self
    }

    const fn kind(&self) -> Kind {
        match self.content {
            Content::Text(_) => Kind::Text,
            Content::Item(_) => Kind::Item,
            Content::Block(_) => Kind::Block,
        }
    }

    const fn shape(&self) -> Shape {
        Shape {
            kind: self.kind(),
            scale: self.scale,
            motion: self.motion,
        }
    }

    fn width(&self) -> f32 {
        match &self.content {
            Content::Text(_) if self.text_for.is_some() => MAX_BOX_WIDTH,
            Content::Text(text) => {
                text.get_text().chars().count() as f32 * LETTER_WIDTH * self.scale
            }
            Content::Item(_) | Content::Block(_) => self.scale,
        }
    }

    fn data(self, look: &Look, bottom: f32) -> EntityData {
        let shape = self.shape();
        let facing = if shape.has_sides() {
            BillboardMode::Fixed
        } else {
            look.facing
        };
        let transformation = shape.at(bottom, Duration::ZERO);
        let mut entries = vec![
            ("Rotation", NbtTree::list([look.yaw.into(), 0.0f32.into()])),
            ("billboard", facing_name(facing).into()),
            ("view_range", look.view_range.into()),
            ("transformation", transformation_tree(&transformation)),
            (
                "interpolation_duration",
                (shape.ticks_per_step().unwrap_or(0) as i32).into(),
            ),
            ("start_interpolation", 0i32.into()),
        ];
        match self.content {
            Content::Text(text) => {
                entries.extend([
                    ("line_width", LINE_WIDTH.into()),
                    ("background", self.background.into()),
                    ("shadow", self.has_shadow.into()),
                    ("see_through", self.is_seen_through_walls.into()),
                ]);
                EntityData::new(entries).text("text", text)
            }
            Content::Item(item) => EntityData::new(entries).item("item", item),
            Content::Block(state) => {
                entries.push(("block_state", state));
                EntityData::new(entries)
            }
        }
    }
}

impl From<TextComponent> for HologramLine {
    fn from(text: TextComponent) -> Self {
        Self::text(text)
    }
}

impl From<&str> for HologramLine {
    fn from(text: &str) -> Self {
        Self::text(text)
    }
}

impl From<String> for HologramLine {
    fn from(text: String) -> Self {
        Self::text(text)
    }
}

impl From<ItemStack> for HologramLine {
    fn from(item: ItemStack) -> Self {
        Self::item(item)
    }
}

/// `name[property=value,...]` as the world saves it
fn block_state(block: &str) -> NbtTree {
    let (name, properties) = block.split_once('[').unwrap_or((block, ""));
    let name = keys::qualify(name);
    let properties: Vec<_> = (properties.trim_end_matches(']').split(','))
        .filter_map(|property| property.split_once('='))
        .map(|(name, value)| (name.trim(), value.trim().into()))
        .collect();
    if properties.is_empty() {
        return name.as_str().into();
    }
    let properties = NbtTree::compound(properties);
    NbtTree::compound([("id", name.as_str().into()), ("properties", properties)])
}

const fn facing_name(facing: BillboardMode) -> &'static str {
    match facing {
        BillboardMode::Fixed => "fixed",
        BillboardMode::Vertical => "vertical",
        BillboardMode::Horizontal => "horizontal",
        BillboardMode::Center => "center",
    }
}

fn transformation_tree(transformation: &DisplayTransformation) -> NbtTree {
    let numbers = |numbers: &[f32]| NbtTree::list(numbers.iter().map(|number| (*number).into()));
    let DisplayTransformation {
        translation,
        scale,
        left_rotation: left,
        right_rotation: right,
    } = transformation;
    NbtTree::compound([
        (
            "translation",
            numbers(&[translation.x, translation.y, translation.z]),
        ),
        ("scale", numbers(&[scale.x, scale.y, scale.z])),
        ("left_rotation", numbers(&[left.x, left.y, left.z, left.w])),
        (
            "right_rotation",
            numbers(&[right.x, right.y, right.z, right.w]),
        ),
    ])
}

/// Each with the time of one round
#[derive(Clone, Copy, Default)]
struct Motion {
    turn: Option<Duration>,
    float: Option<(f32, Duration)>,
    grow: Option<(f32, Duration)>,
}

/// From 0 to 1 and back in each round, slower at both ends
fn wave(time: Duration, round: Duration) -> f32 {
    (1.0 - (TAU * rounds(time, round)).cos()) / 2.0
}

fn rounds(time: Duration, round: Duration) -> f32 {
    if round.is_zero() {
        return 0.0;
    }
    (time.as_secs_f64() / round.as_secs_f64()).fract() as f32
}

#[derive(Clone, Copy)]
struct Shape {
    kind: Kind,
    scale: f32,
    motion: Motion,
}

impl Shape {
    /// Clients only move in a straight line and turn at an even speed between two steps
    const STEPS_PER_WAVE: u32 = 8;
    const STEPS_PER_TURN: u32 = 4;
    /// A block turns around its corner, so its middle moves in a circle
    const STEPS_PER_TURN_OF_BLOCK: u32 = 16;

    /// It would look wrong if it turned to the player as well
    const fn has_sides(&self) -> bool {
        matches!(self.kind, Kind::Block) || self.motion.turn.is_some()
    }

    fn ticks_per_step(&self) -> Option<u64> {
        let steps_per_turn = if self.kind == Kind::Block {
            Self::STEPS_PER_TURN_OF_BLOCK
        } else {
            Self::STEPS_PER_TURN
        };
        [
            self.motion.turn.map(|round| round / steps_per_turn),
            self.motion
                .float
                .map(|(_, round)| round / Self::STEPS_PER_WAVE),
            self.motion
                .grow
                .map(|(_, round)| round / Self::STEPS_PER_WAVE),
        ]
        .into_iter()
        .flatten()
        .min()
        .map(|step| (step.as_millis() as u64 / MILLIS_PER_TICK).max(1))
    }

    const fn size(&self) -> f32 {
        match self.kind {
            Kind::Text => TEXT_HEIGHT * self.scale,
            Kind::Item | Kind::Block => self.scale,
        }
    }

    fn largest_growth(&self) -> f32 {
        self.motion.grow.map_or(1.0, |(factor, _)| factor.max(1.0))
    }

    /// With the space that it needs to move
    fn height(&self) -> f32 {
        let float = self.motion.float.map_or(0.0, |(height, _)| height);
        self.size() * self.largest_growth() + float
    }

    /// `bottom` is where its space begins
    fn at(&self, bottom: f32, time: Duration) -> DisplayTransformation {
        let (growth, lift) = (
            (self.motion.grow).map_or(1.0, |(factor, round)| {
                1.0 + (factor - 1.0) * wave(time, round)
            }),
            (self.motion.float).map_or(0.0, |(height, round)| height * wave(time, round)),
        );
        let angle = (self.motion.turn).map_or(0.0, |round| TAU * rounds(time, round));
        let size = self.size();
        let bottom = bottom + lift + size * (self.largest_growth() - growth) / 2.0;
        let scale = self.scale * growth;
        let (x, y, z) = match self.kind {
            Kind::Text => (0.0, bottom, 0.0),
            Kind::Item => (0.0, size.mul_add(growth / 2.0, bottom), 0.0),
            Kind::Block => {
                let (sin, cos) = angle.sin_cos();
                let half = scale / 2.0;
                (-half * (cos + sin), bottom, -half * (cos - sin))
            }
        };
        let (sin, cos) = (angle / 2.0).sin_cos();
        TransformationBuilder::new()
            .translation(x, y, z)
            .uniform_scale(scale)
            .left_rotation(0.0, sin, 0.0, cos)
            .build()
    }
}

/// Where the space of each line begins, with the height of all of them. The first line is on top
fn layout(base: f32, heights: &[f32]) -> (Vec<f32>, f32) {
    let mut next = base;
    let mut bottoms: Vec<f32> = (heights.iter().rev())
        .map(|height| {
            let bottom = next;
            next += height + LINE_GAP;
            bottom
        })
        .collect();
    bottoms.reverse();
    (bottoms, (next - LINE_GAP).max(0.0))
}

/// Replaces what is there, or adds it at the end if there is nothing. Returns the place
fn put<T>(items: &mut Vec<T>, index: usize, item: T) -> (usize, Option<T>) {
    if let Some(known) = items.get_mut(index) {
        (index, Some(std::mem::replace(known, item)))
    } else {
        items.push(item);
        (items.len() - 1, None)
    }
}

struct Look {
    facing: BillboardMode,
    yaw: f32,
    view_range: f32,
}

/// A hologram to be spawned, see the [module docs](self)
#[must_use = "a hologram appears once it is spawned"]
pub struct Hologram {
    position: Position,
    lines: Vec<HologramLine>,
    facing: Option<BillboardMode>,
    yaw: f32,
    view_range: f32,
    visible_to: Option<Viewers>,
    on_click: Option<Action<SpawnedHologram>>,
    pause: Duration,
}

impl Hologram {
    /// A hologram above this position, which is the middle of its lower edge
    ///
    /// With [`spawn_on`](Self::spawn_on), the position starts at the head of the entity and only its
    /// height counts
    pub fn new(position: Position) -> Self {
        Self {
            position,
            lines: Vec::new(),
            facing: None,
            yaw: 0.0,
            view_range: 1.0,
            visible_to: None,
            on_click: None,
            pause: CLICK_PAUSE,
        }
    }

    /// Adds a line below the ones before
    pub fn line(mut self, line: impl Into<HologramLine>) -> Self {
        self.lines.push(line.into());
        self
    }

    /// Adds an item below the lines before
    pub fn item(self, item: impl Into<ItemStack>) -> Self {
        self.line(HologramLine::item(item))
    }

    /// Adds a block below the lines before, such as `stone` or `furnace[lit=true]`
    pub fn block(self, block: &str) -> Self {
        self.line(HologramLine::block(block))
    }

    /// How it turns to the players
    ///
    /// Without it, a hologram always faces them. One with something that has sides, such as a block,
    /// stands upright when they look at it from above
    pub const fn facing(mut self, facing: BillboardMode) -> Self {
        self.facing = Some(facing);
        self
    }

    /// Lets it look in one direction and not turn to the players, with the angle that the game shows
    /// with F3
    pub const fn yaw(mut self, yaw: f32) -> Self {
        self.facing = Some(BillboardMode::Fixed);
        self.yaw = yaw;
        self
    }

    /// From how many blocks away players see it. That is 64 without it, and it also depends on
    /// the settings of the player
    pub fn view_distance(mut self, blocks: f32) -> Self {
        self.view_range = blocks / VIEW_RANGE_BLOCKS;
        self
    }

    /// Shows it only to some players
    ///
    /// The closure runs for everyone who joins or changes their language. Use
    /// [`SpawnedHologram::update_for`] when something else in it changes
    pub fn visible_to(
        mut self,
        is_visible: impl Fn(&Player) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.visible_to = Some(Box::new(is_visible));
        self
    }

    /// Runs a closure when a player clicks it with any button
    ///
    /// The server does not wait for the closure. More clicks of the same player do nothing until it
    /// is done, and neither do those within the [`pause`](Self::pause)
    ///
    /// They can click it from its middle to at most 0.75 blocks to each side
    pub fn on_click(
        mut self,
        on_click: impl AsyncFn(Player, SpawnedHologram) + Send + Sync + 'static,
    ) -> Self {
        self.on_click = Some(shown::action(on_click));
        self
    }

    /// How long a player has to wait after a click until the next one counts. That is half a second
    /// without it
    pub const fn pause(mut self, pause: Duration) -> Self {
        self.pause = pause;
        self
    }

    pub async fn spawn(self, world: &World) -> SpawnedHologram {
        let position = self.position;
        self.show(world, position, 0.0, None).await
    }

    /// Puts it above the head of an entity, where it stays until one of them is gone
    ///
    /// The game shows the name of the entity in the same place. Hide that, or use a height of about
    /// one block for the hologram
    ///
    /// # Errors
    ///
    /// If the entity is gone
    pub async fn spawn_on(self, entity: &Arc<Entity>) -> Result<SpawnedHologram> {
        if !entity.is_valid() {
            return Err("The entity for the hologram is gone".into());
        }
        let base = self.position.1 as f32;
        let position = entity.get_position();
        let vehicle = Some(Arc::clone(entity));
        Ok((self.show(&entity.get_world(), position, base, vehicle)).await)
    }

    async fn show(
        self,
        world: &World,
        position: Position,
        base: f32,
        vehicle: Option<Arc<Entity>>,
    ) -> SpawnedHologram {
        let has_sides = self.lines.iter().any(|line| line.shape().has_sides());
        let facing = self.facing.unwrap_or(if has_sides {
            BillboardMode::Vertical
        } else {
            BillboardMode::Center
        });
        let state = State {
            world: world.get_uuid(),
            position: Mutex::new(position),
            base,
            vehicle,
            look: Look {
                facing,
                yaw: self.yaw,
                view_range: self.view_range,
            },
            lines: Mutex::default(),
            click_box: Mutex::default(),
            visible_to: self.visible_to,
            on_click: self.on_click,
            pause: self.pause,
            clicks: Arc::default(),
        };
        let count = self.lines.len();
        let lines = self.lines.into_iter().enumerate().collect();
        state.change(world, lines, count).await;
        let hologram = SpawnedHologram(Arc::new(state));
        shown::add(hologram.0.clone());
        hologram
    }
}

/// A line that players see
struct Line {
    shape: Shape,
    width: f32,
    text_for: Option<TextFor>,
    entity: Arc<Entity>,
    display: Option<DisplayEntity>,
    /// Where its space begins, the bits of an [`f32`]
    bottom: AtomicU32,
    steps: AtomicU32,
    task: Mutex<Option<u32>>,
}

impl Line {
    fn bottom(&self) -> f32 {
        f32::from_bits(self.bottom.load(Ordering::Relaxed))
    }

    fn move_to(&self, bottom: f32) {
        if self.bottom.swap(bottom.to_bits(), Ordering::Relaxed) != bottom.to_bits() {
            self.show_step(self.steps.load(Ordering::Relaxed));
        }
    }

    fn show_step(&self, step: u32) {
        let ticks = self.shape.ticks_per_step().unwrap_or(0);
        let time = Duration::from_millis(MILLIS_PER_TICK * ticks) * step;
        if let Some(display) = &self.display {
            display.set_transformation(self.shape.at(self.bottom(), time));
            display.set_interpolation_start(0);
        }
    }

    fn start(self: &Arc<Self>) {
        if let Some(ticks) = self.shape.ticks_per_step() {
            let line = Arc::clone(self);
            let task = scheduler::schedule_repeating_task(0, ticks, move |_| {
                line.show_step(line.steps.fetch_add(1, Ordering::Relaxed) + 1);
                // It went with the entity that it was on
                if !line.entity.is_valid() {
                    line.stop();
                }
                std::future::ready(())
            });
            *lock(&self.task) = Some(task);
        }
    }

    fn stop(&self) {
        let task = lock(&self.task).take();
        if let Some(task) = task {
            scheduler::cancel_task(task);
        }
    }
}

struct State {
    world: Uuid,
    position: Mutex<Position>,
    /// The height of its lower edge above the position
    base: f32,
    vehicle: Option<Arc<Entity>>,
    look: Look,
    lines: Mutex<Vec<Arc<Line>>>,
    click_box: Mutex<Option<ClickBox>>,
    visible_to: Option<Viewers>,
    on_click: Option<Action<SpawnedHologram>>,
    pause: Duration,
    clicks: Arc<Pauses>,
}

struct ClickBox {
    entity: Arc<Entity>,
    id: i32,
}

impl State {
    fn lines(&self) -> Vec<Arc<Line>> {
        lock(&self.lines).clone()
    }

    fn entities(&self) -> Vec<Arc<Entity>> {
        let lines = self.lines();
        let click_box = lock(&self.click_box);
        (lines.iter().map(|line| &line.entity))
            .chain(click_box.iter().map(|click_box| &click_box.entity))
            .cloned()
            .collect()
    }

    /// The one that it is in now, unless that was unloaded
    fn world(&self) -> Option<World> {
        match &self.vehicle {
            Some(vehicle) => Some(vehicle.get_world()),
            None => runtime::server().ok()?.get_world_by_uuid(self.world),
        }
    }

    async fn show_entity(
        &self,
        world: &World,
        entity_type: EntityType,
        data: EntityData,
    ) -> Arc<Entity> {
        let position = *lock(&self.position);
        let entity = world.show_entity(entity_type, position, data).await;
        if let Some(vehicle) = &self.vehicle {
            entity.show_riding(vehicle);
        }
        Arc::new(entity)
    }

    /// Changes the lines at these places and leaves at most `count`. Other changes can happen in
    /// between, so it only touches those
    async fn change(&self, world: &World, new: Vec<(usize, HologramLine)>, count: usize) {
        let mut heights = self.heights();
        let places: Vec<usize> = (new.iter())
            .map(|(index, line)| put(&mut heights, *index, line.shape().height()).0)
            .collect();
        heights.truncate(count);
        let (bottoms, _) = layout(self.base, &heights);
        for ((index, line), place) in new.into_iter().zip(places) {
            let known = lock(&self.lines).get(index).cloned();
            let line = (self.show_line(world, line, bottoms[place], known.as_deref())).await;
            let (_, before) = put(&mut lock(&self.lines), index, Arc::clone(&line));
            if let Some(before) = before {
                before.stop();
                if !Arc::ptr_eq(&before.entity, &line.entity) {
                    before.entity.remove();
                }
            }
        }
        let surplus: Vec<_> = {
            let mut lines = lock(&self.lines);
            let count = count.min(lines.len());
            lines.drain(count..).collect()
        };
        for line in surplus {
            line.stop();
            line.entity.remove();
        }

        let lines = self.lines();
        let (bottoms, height) = layout(self.base, &self.heights());
        for (line, bottom) in lines.iter().zip(bottoms) {
            line.move_to(bottom);
        }
        if self.on_click.is_some() {
            let width = lines.iter().map(|line| line.width).fold(0.0, f32::max);
            self.show_click_box(world, width, height).await;
        }
    }

    fn heights(&self) -> Vec<f32> {
        (lock(&self.lines).iter())
            .map(|line| line.shape.height())
            .collect()
    }

    /// Shows a line with the entity of the one before if it can be the same
    async fn show_line(
        &self,
        world: &World,
        mut line: HologramLine,
        bottom: f32,
        known: Option<&Line>,
    ) -> Arc<Line> {
        let (shape, width) = (line.shape(), line.width());
        let text_for = line.text_for.take();
        let data = line.data(&self.look, bottom);
        let entity = match known {
            Some(known) if known.shape.kind == shape.kind => {
                known.stop();
                known.entity.set_data(data).await;
                if known.text_for.is_some() && text_for.is_none() {
                    for player in players() {
                        player.set_entity_text(&known.entity, EntityText::Display, None);
                    }
                }
                Arc::clone(&known.entity)
            }
            _ => {
                self.show_entity(world, shape.kind.entity_type(), data)
                    .await
            }
        };
        let line = Arc::new(Line {
            shape,
            width,
            text_for,
            display: entity.as_display(),
            entity,
            bottom: AtomicU32::new(bottom.to_bits()),
            steps: AtomicU32::new(0),
            task: Mutex::default(),
        });
        line.start();
        line
    }

    async fn show_click_box(&self, world: &World, width: f32, height: f32) {
        let data = EntityData::new([
            ("width", width.min(MAX_BOX_WIDTH).into()),
            ("height", height.into()),
            ("response", true.into()),
        ]);
        let known = (lock(&self.click_box).as_ref()).map(|known| Arc::clone(&known.entity));
        if let Some(known) = known {
            known.set_data(data).await;
        } else {
            let entity = (self.show_entity(world, EntityType::Interaction, data)).await;
            let id = entity.get_id() as i32;
            *lock(&self.click_box) = Some(ClickBox { entity, id });
        }
    }
}

fn players() -> Vec<Player> {
    runtime::server().map_or_else(|_| Vec::new(), Server::get_all_players)
}

impl Shown for State {
    fn click(self: Arc<Self>, clicked: &Clicked) -> bool {
        let is_it = (lock(&self.click_box).as_ref())
            .is_some_and(|click_box| click_box.id == clicked.entity_id);
        if is_it && let Some(on_click) = &self.on_click {
            let hologram = SpawnedHologram(Arc::clone(&self));
            (self.clicks).run(on_click, clicked.player.clone(), hologram, self.pause);
        }
        is_it
    }

    fn update_for(&self, player: &Player) {
        if let Some(visible_to) = &self.visible_to {
            let is_visible = visible_to(player);
            for entity in self.entities() {
                if is_visible {
                    player.show_entity(&entity);
                } else {
                    player.hide_entity(&entity);
                }
            }
        }
        for line in self.lines() {
            if let Some(text) = &line.text_for {
                player.set_entity_text(&line.entity, EntityText::Display, Some(text(player)));
            }
        }
    }

    fn forget(&self, player: UuidKey) {
        self.clicks.forget(player);
    }

    fn is_gone(&self) -> bool {
        // The server removes what is on an entity together with it
        self.vehicle.is_some() && self.lines().iter().any(|line| !line.entity.is_valid())
    }
}

/// A [`Hologram`] that players see
#[derive(Clone)]
pub struct SpawnedHologram(Arc<State>);

impl SpawnedHologram {
    /// Changes one line, counted from 0 at the top. One behind the last line is added
    ///
    /// The others stay as they are and only move if the new line has another height
    pub async fn set_line(&self, index: usize, line: impl Into<HologramLine>) {
        // Two lines that are added at once do not replace each other
        let is_known = index < lock(&self.0.lines).len();
        let index = if is_known { index } else { usize::MAX };
        self.change(vec![(index, line.into())], usize::MAX).await;
    }

    /// Changes all lines, which can be more or fewer than before
    pub async fn set_lines<L: Into<HologramLine>>(&self, lines: impl IntoIterator<Item = L>) {
        let new: Vec<_> = lines.into_iter().map(Into::into).enumerate().collect();
        let count = new.len();
        self.change(new, count).await;
    }

    async fn change(&self, new: Vec<(usize, HologramLine)>, count: usize) {
        let Some(world) = self.0.world() else {
            return;
        };
        self.0.change(&world, new, count).await;
        let is_personal = self.0.visible_to.is_some()
            || (lock(&self.0.lines).iter()).any(|line| line.text_for.is_some());
        if is_personal {
            for player in players() {
                self.update_for(&player);
            }
        }
    }

    /// Makes the texts of [`HologramLine::text_for`] again for a player and asks
    /// [`Hologram::visible_to`] again
    pub fn update_for(&self, player: &Player) {
        self.0.update_for(player);
    }

    /// Puts it somewhere else in the same world, unless it is on an entity
    pub async fn move_to(&self, position: Position) {
        if self.0.vehicle.is_some() {
            return;
        }
        *lock(&self.0.position) = position;
        for entity in self.0.entities() {
            let (yaw, pitch) = (self.0.look.yaw, 0.0);
            (entity.teleport_with_rotation(position, yaw, pitch, entity.get_world())).await;
        }
    }

    /// The displays of the lines from top to bottom, for everything that has no function here. One
    /// that takes clicks has an interaction entity at the end
    #[must_use]
    pub fn entities(&self) -> Vec<Arc<Entity>> {
        self.0.entities()
    }

    pub fn remove(&self) {
        let shown: Arc<dyn Shown> = self.0.clone();
        shown::remove(&shown);
        for line in self.0.lines() {
            line.stop();
        }
        for entity in self.0.entities() {
            entity.remove();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    fn shape(kind: Kind, motion: Motion) -> Shape {
        Shape {
            kind,
            scale: 1.0,
            motion,
        }
    }

    fn assert_near(actual: &[f32], expected: &[f32]) {
        assert_eq!(actual.len(), expected.len());
        let is_near = (actual.iter().zip(expected)).all(|(a, b)| (a - b).abs() < 1e-5);
        assert!(is_near, "{actual:?} is not {expected:?}");
    }

    fn position(transformation: &DisplayTransformation) -> [f32; 3] {
        let position = transformation.translation;
        [position.x, position.y, position.z]
    }

    #[test]
    fn the_first_line_is_on_top() {
        let (bottoms, height) = layout(0.5, &[0.25, 1.0, 0.5]);
        assert_near(&bottoms, &[2.1, 1.05, 0.5]);
        assert!((height - 2.35).abs() < 1e-5);
        assert_eq!(layout(0.0, &[]), (Vec::new(), 0.0));
    }

    #[test]
    fn a_line_behind_the_last_one_is_added() {
        let mut lines = vec!["a", "b"];
        assert_eq!(put(&mut lines, 0, "c"), (0, Some("a")));
        assert_eq!(put(&mut lines, usize::MAX, "d"), (2, None));
        assert_eq!(lines, ["c", "b", "d"]);
    }

    /// Its middle, which is where the game turns the point (0.5, 0.5, 0.5) of the block to
    #[test]
    fn a_block_turns_around_its_middle() {
        let motion = Motion {
            turn: Some(SECOND * 4),
            ..Motion::default()
        };
        let block = shape(Kind::Block, motion);
        assert_near(
            &position(&block.at(1.0, Duration::ZERO)),
            &[-0.5, 1.0, -0.5],
        );
        // A quarter to the left, seen from above: the corner is where the one before it was
        let quarter = block.at(1.0, SECOND);
        assert_near(&position(&quarter), &[-0.5, 1.0, 0.5]);
        let rotation = quarter.left_rotation;
        assert!((rotation.y - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-5);
        assert!((rotation.w - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-5);
        assert_near(&position(&block.at(1.0, SECOND * 4)), &[-0.5, 1.0, -0.5]);
    }

    #[test]
    fn a_line_stays_in_the_space_that_it_has() {
        let motion = Motion {
            turn: None,
            float: Some((0.5, SECOND * 2)),
            grow: Some((2.0, SECOND * 2)),
        };
        let item = shape(Kind::Item, motion);
        assert!((item.height() - 2.5).abs() < 1e-5);
        // The middle of the item: small in the middle of its space, then large and up
        assert_near(&position(&item.at(0.0, Duration::ZERO)), &[0.0, 1.0, 0.0]);
        let largest = item.at(0.0, SECOND);
        assert_near(&position(&largest), &[0.0, 1.5, 0.0]);
        assert!((largest.scale.x - 2.0).abs() < 1e-5);
        assert_near(&position(&item.at(0.0, SECOND * 2)), &[0.0, 1.0, 0.0]);
    }

    #[test]
    fn steps_are_short_enough_for_each_motion() {
        let turn = Motion {
            turn: Some(SECOND * 4),
            ..Motion::default()
        };
        assert_eq!(shape(Kind::Item, turn).ticks_per_step(), Some(20));
        assert_eq!(shape(Kind::Block, turn).ticks_per_step(), Some(5));
        let float = Motion {
            float: Some((0.2, SECOND * 2)),
            ..turn
        };
        assert_eq!(shape(Kind::Item, float).ticks_per_step(), Some(5));
        let fast = Motion {
            turn: Some(Duration::from_millis(1)),
            ..Motion::default()
        };
        assert_eq!(shape(Kind::Item, fast).ticks_per_step(), Some(1));
        assert_eq!(shape(Kind::Text, Motion::default()).ticks_per_step(), None);
    }
}
