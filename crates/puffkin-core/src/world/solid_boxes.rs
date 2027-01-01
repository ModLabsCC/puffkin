//! Boxes of any size that are solid, for models that are made of displays.
//!
//! A Java client only bumps into blocks and into a few entities. One of them is a closed shulker,
//! which is a cube of a size that the server chooses, and it leaves the grid when it rides
//! something. So the clients get invisible shulkers on empty displays that fill each box. The world
//! itself knows nothing but the boxes.

use std::{
    mem::{replace, take},
    ops::ControlFlow,
    sync::{
        Arc, PoisonError, RwLock, Weak,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
};

use bytes::Bytes;
use dashmap::DashMap;
use puffkin_data::{
    BlockDirection, attributes::Attributes, entity::EntityType, packet::CURRENT_MC_VERSION,
    tracked_data,
};
use puffkin_protocol::{
    BClientPacket, ClientPacket,
    bedrock::client::{
        add_actor::CAddActor,
        remove_actor::CRemoveActor,
        set_actor_data::{PropertySyncData, SyncedActorDataList, entity_data_flag},
    },
    codec::{var_int::VarInt, var_long::VarLong, var_ulong::VarULong},
    java::client::play::{
        CEntityPositionSync, CRemoveEntities, CSetEntityMetadata, CSetPassengers, CSetPlayerTeam,
        CSpawnEntity, CUpdateAttributes, Metadata, TeamMethod, TeamParameters,
    },
};
use puffkin_util::{
    math::{
        boundingbox::BoundingBox,
        position::BlockPos,
        vector2::Vector2,
        vector3::{Axis, Vector3},
    },
    text::TextComponent,
};
use puffkin_world::clip::{BlockHitResult, ClipBlock, ClipContext, ClipFluid};
use rustc_hash::FxBuildHasher;
use thiserror::Error;
use uuid::Uuid;

use super::{
    World,
    scoreboard::{CollisionRule, NameTagVisibility},
};
use crate::{
    entity::{
        Entity, EntityBase, Flag, RemovalReason, ShownAs, attributes::java_property,
        projectile::HitSurface,
    },
    net::{bedrock::BedrockClient, java::JavaClient},
    world::entity_islands::AuditedReach,
};

/// The smallest `scale` of the game.
pub const MIN_SIDE: f64 = 0.0625;
/// Vanilla `Shulker.MAX_SCALE`.
const MAX_EDGE: f64 = 3.0;
pub const MAX_CUBES_PER_BOX: usize = 128;
pub const MAX_CUBES: usize = 512;
/// How far apart the boxes that belong together can be. Players see them all from the same distance.
pub const MAX_EXTENT: f64 = 64.0;
/// Vanilla `Level.MAX_LEVEL_SIZE`.
const WORLD_LIMIT: f64 = 30_000_000.0;
/// How much of a side can stay open, so that 0.9 is three times 0.3.
const ROUNDING: f64 = 1.0e-6;
/// Ends the list of entity data.
const METADATA_END: u8 = u8::MAX;
/// A mob steps onto something as high as half a block without another way.
const MAX_FLOOR_HEIGHT: f64 = 0.5;

#[derive(Clone, Copy, Debug, Error, PartialEq)]
pub enum SolidBoxesError {
    #[error("there is no box")]
    NoBoxes,
    #[error("box {0} has to be at least 1/16 of a block long in every direction")]
    TooSmall(usize),
    #[error("the position of box {0} is not a place in a world")]
    NoPosition(usize),
    #[error(
        "box {index} needs {cubes} cubes with an edge of {edge:.4} blocks, its shortest side, and \
         {MAX_CUBES_PER_BOX} are possible: make it thicker or shorter"
    )]
    TooThin {
        index: usize,
        cubes: usize,
        edge: f64,
    },
    #[error("these boxes need {0} cubes, and {MAX_CUBES} are possible at once")]
    TooMany(usize),
    #[error("the boxes are further than {MAX_EXTENT} blocks apart")]
    TooFarApart,
}

/// One of the cubes that clients get for a box.
#[derive(Clone, Copy, Debug)]
struct Cube {
    display: i32,
    shulker: i32,
    /// Of the shulker.
    uuid: Uuid,
    shape: CubeShape,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct CubeShape {
    /// The index of the box that it fills.
    of: usize,
    /// The middle of its lower side, from the place on.
    offset: Vector3<f64>,
    /// As clients round it.
    edge: f64,
}

#[derive(Default)]
struct State {
    place: Vector3<f64>,
    /// From the place on.
    boxes: Vec<BoundingBox>,
    cubes: Vec<Cube>,
}

impl State {
    fn placed(&self, owner: i32) -> impl Iterator<Item = PlacedBox> + '_ {
        let boxes = self.boxes.iter().enumerate();
        boxes.map(move |(index, bounds)| PlacedBox {
            owner,
            index,
            bounds: bounds.shift(self.place),
        })
    }
}

/// Solid boxes that belong together. They are there until [`Entity::remove`] and never saved.
pub struct SolidBoxes {
    /// In the middle of the boxes. Clients don't know it, it only decides who sees the cubes.
    entity: Entity,
    state: RwLock<State>,
    this: Weak<Self>,
}

impl SolidBoxes {
    #[must_use]
    pub fn place(&self) -> Vector3<f64> {
        self.read().place
    }

    /// The boxes from the place on.
    #[must_use]
    pub fn boxes(&self) -> Vec<BoundingBox> {
        self.read().boxes.clone()
    }

    /// Which of the boxes an entity belongs to that a player clicked or a projectile hit.
    #[must_use]
    pub fn find_box(&self, entity_id: i32) -> Option<usize> {
        let state = self.read();
        let cube = (state.cubes.iter()).find(|cube| cube.shulker == entity_id)?;
        Some(cube.shape.of)
    }

    /// What stands on them doesn't move along. It has no effect once they are removed.
    pub fn move_to(&self, place: Vector3<f64>) -> Result<(), SolidBoxesError> {
        let boxes = self.boxes();
        self.update(place, boxes)
    }

    /// Replaces all of them. It has no effect once they are removed.
    pub fn set_boxes(&self, boxes: Vec<BoundingBox>) -> Result<(), SolidBoxesError> {
        let place = self.place();
        self.update(place, boxes)
    }

    fn read(&self) -> impl std::ops::Deref<Target = State> + '_ {
        self.state.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn update(&self, place: Vector3<f64>, boxes: Vec<BoundingBox>) -> Result<(), SolidBoxesError> {
        let (middle, shapes) = fill(place, &boxes)?;
        let world = self.entity.world.load_full();
        let index = &world.solid_boxes;
        // Players who come into view wait for the new state or get the changes after the old one.
        let mut state = self.state.write().unwrap_or_else(PoisonError::into_inner);
        if self.entity.is_removed() {
            return Ok(());
        }
        let old = replace(
            &mut *state,
            State {
                place,
                boxes,
                cubes: Vec::new(),
            },
        );
        // What stands on a box that stays has to find it all the time.
        index.insert(state.placed(self.entity.entity_id));
        index.remove(old.placed(self.entity.entity_id));
        self.entity.set_pos(middle);
        self.entity.last_sent_pos.store(middle);

        let mut changes = Changes::default();
        let new_cubes = shapes.len().saturating_sub(old.cubes.len());
        let mut new_ids = (new_cubes > 0)
            .then(|| Entity::reserve_ids(2 * new_cubes as i32))
            .into_iter()
            .flat_map(|first| (first..).step_by(2));
        let mut known = old.cubes.into_iter();
        for shape in shapes {
            let cube = if let Some(cube) = known.next() {
                let new = Cube { shape, ..cube };
                changes.replace((&cube, old.place), (&new, place), &world);
                new
            } else if let Some(display) = new_ids.next() {
                let shulker = display + 1;
                let new = Cube {
                    display,
                    shulker,
                    uuid: Uuid::new_v4(),
                    shape,
                };
                index.cubes.insert(shulker, self.this.clone());
                changes.spawn(&new, place, &world);
                new
            } else {
                break;
            };
            state.cubes.push(cube);
        }
        for gone in known {
            index.cubes.remove(&gone.shulker);
            changes.remove(&gone);
        }
        if let Some(tracked) = (world.entity_tracker).get_tracked_entity(self.entity.entity_id) {
            let team = self.team();
            let (joined, left) = (take(&mut changes.joined), take(&mut changes.left));
            changes.change_team(&team, TeamMethod::AddPlayers, &joined);
            changes.change_team(&team, TeamMethod::RemovePlayers, &left);
            tracked.send_encoded(&changes.java, &changes.bedrock);
        }
        Ok(())
    }

    fn team(&self) -> String {
        format!("puffkin.solid.{}", self.entity.entity_id)
    }
}

/// What the players who see the cubes have to learn.
#[derive(Default)]
struct Changes {
    java: Vec<Bytes>,
    bedrock: Vec<Bytes>,
    /// Who is new in the team, and who isn't there anymore.
    joined: Vec<Uuid>,
    left: Vec<Uuid>,
}

impl Changes {
    fn add_java(&mut self, packet: &impl ClientPacket) {
        self.java.extend(JavaClient::encode_packet(packet));
    }

    fn add_bedrock(&mut self, packet: &impl BClientPacket) {
        let mut data = Vec::new();
        if BedrockClient::write_raw_packet(packet, &mut data).is_ok() {
            self.bedrock.push(data.into());
        }
    }

    /// A Java client pushes its player away from every living entity that they touch, which happens
    /// all the time on the edge of a box. It doesn't if that one is in a team which forbids it.
    fn change_team(&mut self, team: &str, method: TeamMethod, members: &[Uuid]) {
        if members.is_empty() {
            return;
        }
        let empty = TextComponent::empty();
        let parameters = TeamParameters {
            display_name: &empty,
            options: 0,
            nametag_visibility: NameTagVisibility::Always.to_str(),
            collision_rule: CollisionRule::Never.to_str(),
            color: -1,
            player_prefix: &empty,
            player_suffix: &empty,
        };
        self.add_java(&CSetPlayerTeam {
            team_name: team.to_owned(),
            method,
            parameters: (method == TeamMethod::Create).then_some(parameters),
            players: members.iter().map(Uuid::to_string).collect(),
        });
    }

    fn spawn(&mut self, cube: &Cube, place: Vector3<f64>, world: &Arc<World>) {
        self.joined.push(cube.uuid);
        cube.spawn_on_java(place, self);
        self.add_bedrock(&cube.bedrock_spawn(place, world));
    }

    fn remove(&mut self, cube: &Cube) {
        self.left.push(cube.uuid);
        let ids = [VarInt(cube.display), VarInt(cube.shulker)];
        self.add_java(&CRemoveEntities::new(&ids));
        self.add_bedrock(&CRemoveActor::new(VarLong(i64::from(cube.shulker))));
    }

    fn replace(
        &mut self,
        old: (&Cube, Vector3<f64>),
        new: (&Cube, Vector3<f64>),
        world: &Arc<World>,
    ) {
        let (cube, place) = new;
        let position = place + cube.shape.offset;
        let has_moved = position != old.1 + old.0.shape.offset;
        let has_grown = cube.shape.edge != old.0.shape.edge;
        if has_moved {
            self.add_java(&CEntityPositionSync::new(
                cube.display.into(),
                position,
                Vector3::default(),
                0.0,
                0.0,
                0.0,
                false,
            ));
        }
        if has_grown {
            self.add_java(&cube.size());
        }
        if has_moved || has_grown {
            self.add_bedrock(&CRemoveActor::new(VarLong(i64::from(cube.shulker))));
            self.add_bedrock(&cube.bedrock_spawn(place, world));
        }
    }
}

impl Cube {
    fn size(&self) -> CUpdateAttributes {
        let scale = java_property(&Attributes::SCALE, self.shape.edge, &[]);
        CUpdateAttributes::new(self.shulker.into(), vec![scale])
    }

    fn spawn_on_java(&self, place: Vector3<f64>, changes: &mut Changes) {
        let position = place + self.shape.offset;
        for (id, uuid, entity_type) in [
            (self.display, Uuid::new_v4(), &EntityType::BLOCK_DISPLAY),
            (self.shulker, self.uuid, &EntityType::SHULKER),
        ] {
            changes.add_java(&CSpawnEntity::new(
                id.into(),
                uuid,
                i32::from(entity_type.id).into(),
                position,
                0.0,
                0.0,
                0.0,
                0.into(),
                Vector3::default(),
            ));
        }
        let mut metadata = Vec::new();
        let is_invisible = 1i8 << Flag::Invisible as u8;
        let flags = Metadata::new(tracked_data::entity::DATA_SHARED_FLAGS_ID, is_invisible);
        if flags.write(&mut metadata, &CURRENT_MC_VERSION).is_ok() {
            metadata.push(METADATA_END);
            changes.add_java(&CSetEntityMetadata::new(
                self.shulker.into(),
                metadata.into(),
            ));
        }
        changes.add_java(&self.size());
        changes.add_java(&CSetPassengers::new(
            self.display.into(),
            &[self.shulker.into()],
        ));
    }

    /// Bedrock clients leave a shulker where the server puts it.
    fn bedrock_spawn(&self, place: Vector3<f64>, world: &Arc<World>) -> CAddActor {
        let entity = self.entity(place, world);
        entity.set_invisible(true);
        let mut actor_data = entity.bedrock_metadata();
        let mut solid = SyncedActorDataList::new();
        solid.set_actor_flag(entity_data_flag::COLLIDABLE, true);
        actor_data.merge(solid);
        CAddActor {
            target_actor_id: VarLong(i64::from(self.shulker)),
            target_runtime_id: VarULong(self.shulker as u64),
            actor_type: "minecraft:shulker".to_string(),
            position: (place + self.shape.offset).to_f32_lossy(),
            velocity: Vector3::default(),
            rotation: Vector2::default(),
            y_head_rotation: 0.0,
            y_body_rotation: 0.0,
            attributes_list: Vec::new(),
            actor_data,
            synced_properties: PropertySyncData::default(),
            actor_links: Vec::new(),
            passenger_of_block: None,
        }
    }

    fn entity(&self, place: Vector3<f64>, world: &Arc<World>) -> Entity {
        let position = place + self.shape.offset;
        let mut entity = Entity::new(world.clone(), position, &EntityType::SHULKER);
        entity.entity_id = self.shulker;
        entity.scale.store(self.shape.edge as f32);
        entity.refresh_dimensions();
        entity.only_shown.store(true, Relaxed);
        entity
    }
}

/// Returns the middle of the boxes and the fewest cubes that fill them.
fn fill(
    place: Vector3<f64>,
    boxes: &[BoundingBox],
) -> Result<(Vector3<f64>, Vec<CubeShape>), SolidBoxesError> {
    let mut all = *boxes.first().ok_or(SolidBoxesError::NoBoxes)?;
    let mut cubes = Vec::new();
    for (index, bounds) in boxes.iter().enumerate() {
        let size = bounds.max - bounds.min;
        let ends = [place + bounds.min, place + bounds.max];
        if ends.iter().any(|end| !is_in_a_world(*end)) {
            return Err(SolidBoxesError::NoPosition(index));
        }
        let shortest = size.x.min(size.y).min(size.z);
        if shortest < MIN_SIDE - ROUNDING {
            return Err(SolidBoxesError::TooSmall(index));
        }
        let edge = shortest.clamp(MIN_SIDE, MAX_EDGE);
        let counts = [Axis::X, Axis::Y, Axis::Z]
            .map(|axis| (size.get_axis(axis) / edge - ROUNDING).ceil().max(1.0) as usize);
        let count = counts.iter().product();
        if count > MAX_CUBES_PER_BOX {
            return Err(SolidBoxesError::TooThin {
                index,
                cubes: count,
                edge,
            });
        }
        let edge = on_clients(edge);
        let corner = |axis: usize, step: usize, side: f64| {
            let steps = counts[axis] - 1;
            // The upper side counts, where players stand and walk on to the next block.
            let part = if steps == 0 {
                1.0
            } else {
                step as f64 / steps as f64
            };
            (side - edge) * part
        };
        for x in 0..counts[0] {
            for y in 0..counts[1] {
                for z in 0..counts[2] {
                    let lower = Vector3::new(
                        corner(0, x, size.x) + edge / 2.0,
                        corner(1, y, size.y),
                        corner(2, z, size.z) + edge / 2.0,
                    );
                    cubes.push(CubeShape {
                        of: index,
                        offset: bounds.min + lower,
                        edge,
                    });
                }
            }
        }
        all = all.minmax(bounds);
    }
    if cubes.len() > MAX_CUBES {
        return Err(SolidBoxesError::TooMany(cubes.len()));
    }
    let extent = all.max - all.min;
    if extent.x.max(extent.y).max(extent.z) > MAX_EXTENT {
        return Err(SolidBoxesError::TooFarApart);
    }
    Ok((place + all.get_center(), cubes))
}

/// Clients only know a [`f32`] of the scale. A cube that sticks out a little would stop players who
/// walk along a wall, so it is rather too small.
fn on_clients(edge: f64) -> f64 {
    let scale = edge as f32;
    f64::from(if f64::from(scale) > edge {
        scale.next_down()
    } else {
        scale
    })
}

fn is_in_a_world(position: Vector3<f64>) -> bool {
    [position.x, position.y, position.z]
        .iter()
        .all(|coordinate| coordinate.abs() <= WORLD_LIMIT)
}

impl EntityBase for SolidBoxes {
    fn audited_reach(&self) -> Option<AuditedReach> {
        AuditedReach::at_rest(self)
    }

    fn send_java_spawn_packets(&self, _client: &JavaClient, send: &mut dyn FnMut(Bytes)) {
        let mut changes = Changes::default();
        // Until they are sent, so that no move comes before them.
        let state = self.read();
        let members: Vec<_> = state.cubes.iter().map(|cube| cube.uuid).collect();
        changes.change_team(&self.team(), TeamMethod::Create, &members);
        for cube in &state.cubes {
            cube.spawn_on_java(state.place, &mut changes);
        }
        changes.java.into_iter().for_each(send);
    }

    fn send_bedrock_spawn_packets(&self, _client: &BedrockClient, send: &mut dyn FnMut(Bytes)) {
        let mut changes = Changes::default();
        let state = self.read();
        let world = self.entity.world.load_full();
        for cube in &state.cubes {
            changes.add_bedrock(&cube.bedrock_spawn(state.place, &world));
        }
        changes.bedrock.into_iter().for_each(send);
    }

    fn shown_as(&self) -> ShownAs {
        let state = self.read();
        let ids = (state.cubes.iter()).flat_map(|cube| [cube.display, cube.shulker]);
        ShownAs {
            ids: ids.collect(),
            team: Some(self.team()),
        }
    }

    fn on_remove(&self, _reason: RemovalReason) {
        let world = self.entity.world.load();
        let state = self.read();
        world
            .solid_boxes
            .remove(state.placed(self.entity.entity_id));
        for cube in &state.cubes {
            world.solid_boxes.cubes.remove(&cube.shulker);
        }
    }

    fn get_entity(&self) -> &Entity {
        &self.entity
    }

    fn get_living_entity(&self) -> Option<&crate::entity::living::LivingEntity> {
        None
    }

    fn cast_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// What a player clicked. It stands for a box in events, and the world doesn't know it.
struct ClickedCube(Entity);

impl EntityBase for ClickedCube {
    fn get_entity(&self) -> &Entity {
        &self.0
    }

    fn get_living_entity(&self) -> Option<&crate::entity::living::LivingEntity> {
        None
    }

    fn cast_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct PlacedBox {
    owner: i32,
    index: usize,
    bounds: BoundingBox,
}

impl PlacedBox {
    /// The ID of the cube that covers a position on the surface.
    fn cube_at(&self, world: &World, position: Vector3<f64>) -> Option<i32> {
        let tracked = world.entity_tracker.get_tracked_entity(self.owner)?;
        let boxes = tracked.entity.cast_any().downcast_ref::<SolidBoxes>()?;
        let state = boxes.read();
        let cubes = (state.cubes.iter()).filter(|cube| cube.shape.of == self.index);
        let distance = |cube: &Cube| {
            let middle = state.place + cube.shape.offset.add_raw(0.0, cube.shape.edge / 2.0, 0.0);
            middle.squared_distance_to_vec(&position)
        };
        cubes
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))
            .map(|cube| cube.shulker)
    }
}

/// The solid boxes of a world.
#[derive(Default)]
pub struct SolidBoxIndex {
    /// In every chunk that they reach into.
    by_chunk: DashMap<Vector2<i32>, Vec<PlacedBox>, FxBuildHasher>,
    /// By the ID of each cube that a player can click.
    cubes: DashMap<i32, Weak<SolidBoxes>, FxBuildHasher>,
    /// How many there are. Most worlds have none and ask for nothing else.
    len: AtomicUsize,
}

impl SolidBoxIndex {
    pub fn is_empty(&self) -> bool {
        self.len.load(Relaxed) == 0
    }

    fn insert(&self, boxes: impl Iterator<Item = PlacedBox>) {
        for placed in boxes {
            self.len.fetch_add(1, Relaxed);
            for chunk in chunks_of(&placed.bounds) {
                self.by_chunk.entry(chunk).or_default().push(placed);
            }
        }
    }

    fn remove(&self, boxes: impl Iterator<Item = PlacedBox>) {
        for placed in boxes {
            for chunk in chunks_of(&placed.bounds) {
                if let Some(mut boxes) = self.by_chunk.get_mut(&chunk)
                    && let Some(index) = boxes.iter().position(|known| *known == placed)
                {
                    boxes.swap_remove(index);
                }
                self.by_chunk.remove_if(&chunk, |_, boxes| boxes.is_empty());
            }
            self.len.fetch_sub(1, Relaxed);
        }
    }

    /// Visits each box in `area`, some of them several times.
    fn visit<B>(
        &self,
        area: &BoundingBox,
        mut visit: impl FnMut(&PlacedBox) -> ControlFlow<B>,
    ) -> Option<B> {
        if self.is_empty() {
            return None;
        }
        for chunk in chunks_of(area) {
            let Some(boxes) = self.by_chunk.get(&chunk) else {
                continue;
            };
            for placed in boxes.iter().filter(|placed| placed.bounds.intersects(area)) {
                if let ControlFlow::Break(result) = visit(placed) {
                    return Some(result);
                }
            }
        }
        None
    }

    /// Adds every box that reaches into `area`.
    pub fn collect_into(&self, area: &BoundingBox, boxes: &mut Vec<BoundingBox>) {
        self.visit(area, |placed| {
            boxes.push(placed.bounds);
            ControlFlow::<()>::Continue(())
        });
    }

    pub fn any(&self, area: &BoundingBox, test: impl Fn(&BoundingBox) -> bool) -> bool {
        self.visit(area, |placed| {
            if test(&placed.bounds) {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        })
        .is_some()
    }

    /// The entity that stands for a box in events, by the ID that a client clicked.
    pub fn get_clicked(&self, id: i32) -> Option<Arc<dyn EntityBase>> {
        let boxes = self.cubes.get(&id)?.upgrade()?;
        let state = boxes.read();
        let cube = state.cubes.iter().find(|cube| cube.shulker == id)?;
        let world = boxes.entity.world.load_full();
        Some(Arc::new(ClickedCube(cube.entity(state.place, &world))))
    }

    /// What there is for a mob on its way in the block at `pos`.
    pub fn way_through(&self, pos: Vector3<i32>) -> Option<WayThrough> {
        let bottom = f64::from(pos.y);
        let middle = BlockPos(pos).to_centered_f64();
        let mut way = None::<WayThrough>;
        self.visit(&BoundingBox::from_block(&BlockPos(pos)), |placed| {
            let BoundingBox { min, max } = placed.bounds;
            let way = way.get_or_insert(WayThrough {
                is_blocked: false,
                floor: None,
            });
            way.is_blocked |= max.y > bottom + MAX_FLOOR_HEIGHT;
            if min.x <= middle.x && middle.x <= max.x && min.z <= middle.z && middle.z <= max.z {
                let floor = max.y.min(bottom + 1.0);
                way.floor = Some(way.floor.map_or(floor, |highest| highest.max(floor)));
            }
            ControlFlow::<()>::Continue(())
        });
        way
    }
}

/// The boxes in one block.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WayThrough {
    pub is_blocked: bool,
    /// How high a mob stands in the middle of the block.
    pub floor: Option<f64>,
}

fn chunks_of(area: &BoundingBox) -> impl Iterator<Item = Vector2<i32>> + use<> {
    let min = BlockPos::floored_v(area.min).chunk_position();
    let max = BlockPos::floored_v(area.max).chunk_position();
    (min.x..=max.x).flat_map(move |x| (min.y..=max.y).map(move |z| Vector2::new(x, z)))
}

impl World {
    /// Makes boxes solid for players, mobs, items and projectiles. They count from `place` on.
    pub fn add_solid_boxes(
        self: &Arc<Self>,
        place: Vector3<f64>,
        boxes: Vec<BoundingBox>,
    ) -> Result<Arc<SolidBoxes>, SolidBoxesError> {
        let entity = Entity::new(self.clone(), place, &EntityType::BLOCK_DISPLAY);
        let added = Arc::new_cyclic(|this| SolidBoxes {
            entity,
            state: RwLock::default(),
            this: this.clone(),
        });
        added.update(place, boxes)?;
        let entity: Arc<dyn EntityBase> = added.clone();
        self.show_entity(&entity);
        Ok(added)
    }

    /// The first thing in the way of a projectile that is not an entity.
    pub fn clip_projectile(
        &self,
        from: Vector3<f64>,
        to: Vector3<f64>,
        clip_block: ClipBlock,
    ) -> (BlockHitResult, HitSurface) {
        let context = ClipContext::new(from, to, clip_block, ClipFluid::None);
        let (mut hit, is_border) = self.clip_including_border(&context);
        let mut surface = if is_border {
            HitSurface::WorldBorder
        } else {
            HitSurface::Block
        };
        let delta = hit.location - from;
        let way = BoundingBox::new(from, from).expand_towards(delta.x, delta.y, delta.z);
        let mut nearest = None;
        self.solid_boxes.visit(&way, |placed| {
            if let Some(location) = placed.bounds.clip(from, hit.location) {
                let distance = from.squared_distance_to_vec(&location);
                if nearest.is_none_or(|(_, _, known)| distance < known) {
                    nearest = Some((*placed, location, distance));
                }
            }
            ControlFlow::<()>::Continue(())
        });
        if let Some((placed, location, _)) = nearest
            && let Some(id) = placed.cube_at(self, location)
        {
            let face = face_at(&placed.bounds, location);
            let inside = location - face.to_offset().to_f64() * ROUNDING;
            hit = BlockHitResult::hit(location, face, BlockPos::floored_v(inside), false);
            surface = HitSurface::SolidBox(id);
        }
        (hit, surface)
    }
}

/// The side of a box that a position on its surface is on.
fn face_at(bounds: &BoundingBox, position: Vector3<f64>) -> BlockDirection {
    let distance = |face: &BlockDirection| {
        let (side, coordinate) = match face {
            BlockDirection::Down => (bounds.min.y, position.y),
            BlockDirection::Up => (bounds.max.y, position.y),
            BlockDirection::North => (bounds.min.z, position.z),
            BlockDirection::South => (bounds.max.z, position.z),
            BlockDirection::West => (bounds.min.x, position.x),
            BlockDirection::East => (bounds.max.x, position.x),
        };
        (side - coordinate).abs()
    };
    (BlockDirection::all().into_iter())
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
        .unwrap_or(BlockDirection::Up)
}

#[cfg(test)]
mod tests {
    use std::{
        collections::{HashMap, HashSet},
        error::Error,
    };

    use puffkin_data::dimension::Dimension;
    use puffkin_protocol::{
        ConnectionState, ServerPacket,
        java::{client::play::CKeepAlive, packet_decoder::TCPNetworkDecoder},
        packet::MultiVersionJavaPacket,
        ser::NetworkReadExt,
    };
    use puffkin_util::version::JavaMinecraftVersion;
    use tokio::io::{BufReader, DuplexStream};

    use super::*;
    use crate::{
        entity::player::Player,
        test_support::{java_sound_recipient, read_java_packets_through_marker, server},
    };

    const VERSION: JavaMinecraftVersion = CURRENT_MC_VERSION;

    fn cuboid(min: [f64; 3], max: [f64; 3]) -> BoundingBox {
        BoundingBox::new_array(min, max)
    }

    /// What a client makes of the packets.
    struct ClientView {
        player: Arc<Player>,
        peer: TCPNetworkDecoder<BufReader<DuplexStream>>,
        entities: HashMap<i32, (i32, Vector3<f64>)>,
        sizes: HashMap<i32, f64>,
        vehicles: HashMap<i32, i32>,
        uuids: HashMap<i32, String>,
        /// Whose members push nobody.
        team: Option<HashSet<String>>,
    }

    impl ClientView {
        async fn read(&mut self) -> Result<(), Box<dyn Error>> {
            const MARKER: i64 = 73;
            let client = self.player.client.java().ok_or("Expected a Java client")?;
            assert!(client.try_send_packet(&CKeepAlive::new(MARKER)));
            for packet in read_java_packets_through_marker(&mut self.peer, VERSION, MARKER).await? {
                self.apply(packet.id, &packet.payload)?;
            }
            let shulkers = self.sizes.keys().map(|id| self.uuids[id].clone());
            let team = self.team.clone().unwrap_or_default();
            assert_eq!(team, shulkers.collect::<HashSet<_>>());
            Ok(())
        }

        fn apply(&mut self, id: i32, mut data: &[u8]) -> Result<(), Box<dyn Error>> {
            if id == CSpawnEntity::to_id(VERSION) {
                let packet = CSpawnEntity::read_packet_data(&mut data, &VERSION)?;
                let entity = (packet.r#type.0, packet.position);
                self.entities.insert(packet.entity_id.0, entity);
                let uuid = packet.entity_uuid.to_string();
                self.uuids.insert(packet.entity_id.0, uuid);
            } else if id == CEntityPositionSync::to_id(VERSION) {
                let entity = data.get_var_int()?.0;
                assert_eq!(data.get_var_int()?.0, 0, "Not a straight way");
                let position =
                    Vector3::new(data.get_f64_be()?, data.get_f64_be()?, data.get_f64_be()?);
                self.entities
                    .entry(entity)
                    .and_modify(|(_, old)| *old = position);
            } else if id == CUpdateAttributes::to_id(VERSION) {
                let packet = CUpdateAttributes::read(&mut data, &VERSION)?;
                let size = packet.properties.first().ok_or("No attribute")?.value;
                self.sizes.insert(packet.entity_id.0, size);
            } else if id == CSetPassengers::to_id(VERSION) {
                let vehicle = data.get_var_int()?.0;
                assert_eq!(data.get_var_int()?.0, 1);
                self.vehicles.insert(data.get_var_int()?.0, vehicle);
            } else if id == CRemoveEntities::to_id(VERSION) {
                for _ in 0..data.get_var_int()?.0 {
                    let gone = data.get_var_int()?.0;
                    assert!(self.entities.remove(&gone).is_some());
                    self.uuids.remove(&gone);
                    self.sizes.remove(&gone);
                    self.vehicles.remove(&gone);
                }
            } else if id == CSetPlayerTeam::to_id(VERSION) {
                self.change_team(data)?;
            }
            Ok(())
        }

        fn change_team(&mut self, mut data: &[u8]) -> Result<(), Box<dyn Error>> {
            const NEVER: i32 = 1;
            data.get_str()?;
            let method = data.get_i8()?;
            if method == TeamMethod::Remove as i8 {
                self.team.take().ok_or("Unknown team")?;
                return Ok(());
            }
            if method == TeamMethod::Create as i8 {
                assert!(self.team.replace(HashSet::new()).is_none(), "Known team");
                // Three empty texts and the visibility of names
                data = data.get(3 * 3 + 1..).ok_or("Too short")?;
                assert_eq!(data.get_var_int()?.0, NEVER);
                data = data.get(2..).ok_or("Too short")?;
            }
            let team = self.team.as_mut().ok_or("Unknown team")?;
            for _ in 0..data.get_var_int()?.0 {
                let member = data.get_str()?.into_string();
                if method == TeamMethod::RemovePlayers as i8 {
                    assert!(team.remove(&member));
                } else {
                    assert!(team.insert(member));
                }
            }
            Ok(())
        }

        /// Vanilla `Shulker.makeBoundingBox` of every closed one on the place where it rides.
        fn solid(&self) -> Vec<(i32, BoundingBox)> {
            let shulker = i32::from(EntityType::SHULKER.id);
            let shulkers = (self.entities.iter()).filter(|(_, (kind, _))| *kind == shulker);
            shulkers
                .map(|(id, _)| {
                    let place = self.entities[&self.vehicles[id]].1;
                    let half = self.sizes[id] / 2.0;
                    let middle = place.add_raw(0.0, half, 0.0);
                    (*id, BoundingBox::new(middle, middle).expand_all(half))
                })
                .collect()
        }
    }

    /// Looks at points all over the area whether they are solid for both sides.
    fn compare(world: &World, client: &ClientView, area: &BoundingBox) -> usize {
        const STEPS: i32 = 40;
        const POINT: f64 = 1.0e-4;
        let solid = client.solid();
        let size = area.max - area.min;
        let mut found = 0;
        for x in 0..=STEPS {
            for y in 0..=STEPS {
                for z in 0..=STEPS {
                    let step = |side: f64, steps: i32| side * f64::from(steps) / f64::from(STEPS);
                    let offset = Vector3::new(step(size.x, x), step(size.y, y), step(size.z, z));
                    let point = area.min + offset;
                    let point = BoundingBox::new(point, point).expand_all(POINT);
                    let on_client = solid.iter().any(|(_, cube)| cube.intersects(&point));
                    let on_server = world.solid_boxes.any(&point, |_| true);
                    assert_eq!(on_client, on_server, "at {point:?}");
                    found += usize::from(on_server);
                }
            }
        }
        found
    }

    #[tokio::test]
    async fn clients_get_what_the_server_takes_for_solid() -> Result<(), Box<dyn Error>> {
        const PRECISION: f64 = 1.0e-9;
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, peer) = java_sound_recipient(&server, &world, "Viewer")?;
        let mut client = ClientView {
            player,
            peer: TCPNetworkDecoder::new(BufReader::new(peer)),
            entities: HashMap::new(),
            sizes: HashMap::new(),
            vehicles: HashMap::new(),
            uuids: HashMap::new(),
            team: None,
        };

        let place = Vector3::new(15.37, 64.1, -0.2);
        let table = cuboid([-1.0, 0.8, -0.5], [1.3, 1.0, 0.5]);
        let leg = cuboid([-0.1, 0.0, -0.1], [0.1, 0.8, 0.13]);
        let boxes = world.add_solid_boxes(place, vec![table, leg])?;
        let show = |boxes: &SolidBoxes, player: &Arc<Player>| {
            let tracked = (world.entity_tracker).get_tracked_entity(boxes.entity.entity_id);
            tracked.map(|tracked| tracked.add_pairing(player))
        };
        show(&boxes, &client.player).ok_or("Not tracked")?;
        client.read().await?;
        let area = BoundingBox::new(place, place).expand_all(2.0);
        assert!(compare(&world, &client, &area) > 0);
        for (cube, bounds) in client.solid() {
            let of = boxes.find_box(cube).ok_or("Unknown cube")?;
            let filled = boxes.boxes()[of].shift(place);
            let both = filled.minmax(&bounds);
            let sticks_out = (both.max - filled.max) + (filled.min - both.min);
            assert!(sticks_out.length() < PRECISION);
            let clicked = world.solid_boxes.get_clicked(cube).ok_or("No target")?;
            assert_eq!(clicked.get_entity().entity_id, cube);
            let target = clicked.get_entity().bounding_box.load();
            assert!((target.max - bounds.max).length() < ROUNDING);
        }

        // Players stand as high on them as the server thinks
        let tops = client.solid().into_iter().map(|(_, cube)| cube.max.y);
        assert!((tops.fold(f64::MIN, f64::max) - (place.y + 1.0)).abs() < PRECISION);

        // All of them move, then one grows and the other one is gone
        let ids: Vec<_> = client.solid().into_iter().map(|(id, _)| id).collect();
        boxes.move_to(place.add_raw(0.7, 0.3, 17.0))?;
        client.read().await?;
        assert!(client.solid().iter().all(|(id, _)| ids.contains(id)));
        assert_eq!(compare(&world, &client, &area), 0);
        assert!(compare(&world, &client, &area.shift(Vector3::new(0.7, 0.3, 17.0))) > 0);
        boxes.set_boxes(vec![cuboid([-1.5, -1.5, -1.5], [1.5, 1.5, 1.5])])?;
        client.read().await?;
        assert_eq!(client.entities.len(), 2);
        boxes.set_boxes(boxes.boxes())?;
        assert!(compare(&world, &client, &area.shift(Vector3::new(0.7, 0.3, 17.0))) > 0);

        boxes.entity.remove();
        client.read().await?;
        assert!(client.entities.is_empty() && client.team.is_none());
        assert!(world.solid_boxes.is_empty() && world.solid_boxes.by_chunk.is_empty());
        assert!(world.solid_boxes.cubes.is_empty());
        boxes.move_to(place)?;
        assert!(world.solid_boxes.is_empty());

        // The next server of the player doesn't know them
        let boxes = world.add_solid_boxes(place, vec![table, leg])?;
        show(&boxes, &client.player).ok_or("Not tracked")?;
        client.read().await?;
        assert!(!client.entities.is_empty());
        client.player.set_client_loaded(true);
        let java = client
            .player
            .client
            .java()
            .ok_or("Expected a Java client")?;
        java.connection_state.store(ConnectionState::Play);
        let session = client.player.play_session(java, &server, true);
        let removals = [
            CRemoveEntities::to_id(VERSION),
            CSetPlayerTeam::to_id(VERSION),
        ];
        for packet in session.ok_or("No session")?.cleanup {
            let mut data = &packet[..];
            let id = data.get_var_int()?.0;
            if removals.contains(&id) {
                client.apply(id, data)?;
            }
        }
        assert!(client.entities.is_empty() && client.team.is_none());
        server.shutdown().await;
        Ok(())
    }

    #[test]
    fn boxes_take_few_cubes_and_have_limits() {
        let cubes =
            |boxes: &[BoundingBox]| fill(Vector3::default(), boxes).map(|(_, cubes)| cubes.len());
        let sized = |x, y, z| cuboid([0.0; 3], [x, y, z]);
        assert_eq!(cubes(&[sized(1.0, 2.0, 1.0)]), Ok(2));
        assert_eq!(cubes(&[sized(0.3, 0.9, 0.6)]), Ok(6));
        assert_eq!(cubes(&[sized(3.0, 3.0, 3.0)]), Ok(1));
        assert_eq!(cubes(&[sized(4.0, 3.5, 3.0)]), Ok(4));
        // As thick as a door
        assert_eq!(cubes(&[sized(1.0, 2.0, 0.1875)]), Ok(66));
        assert_eq!(cubes(&[]), Err(SolidBoxesError::NoBoxes));
        let thin = cubes(&[sized(1.0, 1.0, 1.0), sized(1.0, 0.0625, 1.0)]);
        let expected = SolidBoxesError::TooThin {
            index: 1,
            cubes: 256,
            edge: 0.0625,
        };
        assert_eq!(thin, Err(expected));
        let flat = sized(1.0, 0.0, 1.0);
        assert_eq!(cubes(&[flat]), Err(SolidBoxesError::TooSmall(0)));
        let nowhere = sized(1.0, f64::NAN, 1.0);
        assert_eq!(cubes(&[nowhere]), Err(SolidBoxesError::NoPosition(0)));
        let many = vec![sized(4.0, 1.0, 2.0); 65];
        assert_eq!(cubes(&many), Err(SolidBoxesError::TooMany(520)));
        let far = sized(1.0, 1.0, 1.0).shift(Vector3::new(64.0, 0.0, 0.0));
        assert_eq!(
            cubes(&[sized(1.0, 1.0, 1.0), far]),
            Err(SolidBoxesError::TooFarApart)
        );
    }
}
