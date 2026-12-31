use super::BlockEntity;
use crate::block::common::beehive;
use crate::block::common::campfire;
use crate::block::entities::BlockEntityChanges;
use crate::custom_container::SAVED_IN_ENTITY;
use crate::entity::mob::role::{Bee, MobRole};
use crate::entity::player::Player;
use crate::entity::r#type::from_entity;
use crate::entity::{Entity, EntityBase};
use crate::plugin::api::events::entity::entity_target::TargetReason;
use crate::world::World;
use crate::world::game_event::GameEventContext;
use puffkin_data::block_properties::BeeNestLikeProperties;
use puffkin_data::data_component_impl::BeesImpl;
use puffkin_data::entity::EntityType;
use puffkin_data::game_event::GameEvent;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::sound::{Sound, SoundCategory};
use puffkin_data::tag::{self, Taggable};
use puffkin_data::{Block, BlockStateId, Enchantment};
use puffkin_nbt::compound::NbtCompound;
use puffkin_nbt::tag::NbtTag;
use puffkin_util::math::position::BlockPos;
use puffkin_world::world::BlockFlags;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering::Relaxed},
};

pub const MAX_OCCUPANTS: usize = 3;
const MIN_TICKS_BEFORE_REENTERING_HIVE: i32 = 400;
pub const MAX_HONEY_LEVEL: u8 = 5;
const IGNORED_BEE_TAGS: &[&str] = &[
    SAVED_IN_ENTITY,
    "Air",
    "drop_chances",
    "equipment",
    "Brain",
    "CanPickUpLoot",
    "DeathTime",
    "fall_distance",
    "FallFlying",
    "Fire",
    "HurtTime",
    "LeftHanded",
    "Motion",
    "NoGravity",
    "OnGround",
    "PortalCooldown",
    "Pos",
    "Rotation",
    "sleeping_pos",
    "CannotEnterHiveTicks",
    "TicksSincePollination",
    "CropsGrownSincePollination",
    "hive_pos",
    "Passengers",
    "leash",
    "UUID",
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BeeReleaseStatus {
    HoneyDelivered,
    BeeReleased,
    Emergency,
}

pub struct BeehiveBlockEntity {
    pub position: BlockPos,
    pub bees: Mutex<Vec<NbtTag>>,
    pub flower_pos: Mutex<Option<BlockPos>>,
    releasing: AtomicUsize,
    changes: BlockEntityChanges,
}

impl BlockEntity for BeehiveBlockEntity {
    fn resource_location(&self) -> &'static str {
        Self::ID
    }

    fn get_position(&self) -> BlockPos {
        self.position
    }

    fn from_nbt(nbt: &NbtCompound, position: BlockPos) -> Self
    where
        Self: Sized,
    {
        let mut bees = nbt
            .get_list("bees")
            .or_else(|| nbt.get_list("Bees"))
            .map(<[_]>::to_vec)
            .unwrap_or_default();
        for bee in &mut bees {
            if let NbtTag::Compound(bee) = bee
                && let Some(NbtTag::Compound(data)) = bee.child_tags.get_mut("entity_data")
                && let Some(id) = super::read_id(data, "id")
            {
                data.put_string("id", id);
            }
        }
        let flower_pos = nbt
            .get_int_array("flower_pos")
            .and_then(|arr| (arr.len() == 3).then(|| BlockPos::new(arr[0], arr[1], arr[2])))
            .or_else(|| {
                nbt.get_compound("flower_pos")
                    .or_else(|| nbt.get_compound("FlowerPos"))
                    .map(|c| {
                        BlockPos::new(
                            c.get_int("X").or_else(|| c.get_int("x")).unwrap_or(0),
                            c.get_int("Y").or_else(|| c.get_int("y")).unwrap_or(0),
                            c.get_int("Z").or_else(|| c.get_int("z")).unwrap_or(0),
                        )
                    })
            });
        Self {
            position,
            bees: Mutex::new(bees),
            flower_pos: Mutex::new(flower_pos),
            releasing: AtomicUsize::new(0),
            changes: BlockEntityChanges::new(),
        }
    }

    fn write_nbt(&self, nbt: &mut NbtCompound) {
        let bees = self
            .bees
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        nbt.put_list("bees", bees);
        if let Some(fp) = *self
            .flower_pos
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
        {
            nbt.put("flower_pos", NbtTag::IntArray(vec![fp.0.x, fp.0.y, fp.0.z]));
        }
    }

    fn chunk_data_nbt(&self) -> Option<NbtCompound> {
        let mut nbt = NbtCompound::new();
        self.write_nbt(&mut nbt);
        Some(nbt)
    }

    fn update_packet_nbt(&self) -> Option<NbtCompound> {
        None
    }

    fn is_ticking(&self) -> bool {
        true
    }

    fn sends_saved_update_tag() -> bool {
        false
    }

    fn changes(&self) -> Option<&BlockEntityChanges> {
        Some(&self.changes)
    }

    fn has_unsaved_changes(&self, saved: &NbtCompound) -> bool {
        if self.is_dirty() {
            return true;
        }
        let live_bees = self
            .bees
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        saved
            .get_list("bees")
            .is_none_or(|saved_bees| saved_bees != live_bees.as_slice())
    }

    fn tick(&self, world: &Arc<World>) {
        if self.is_empty() {
            return;
        }
        let state = world.get_block_state_id(&self.position);
        if !Block::from_state_id(state).has_tag(&tag::Block::MINECRAFT_BEEHIVES) {
            return;
        }
        self.tick_occupants(world, state);
        if !self.is_empty() && world.random().next_f64() < 0.005 {
            let mut pos = self.position.to_centered_f64();
            pos.y -= 0.5;
            world.play_sound(Sound::BlockBeehiveWork, SoundCategory::Blocks, &pos);
        }
    }

    fn collect_item_components(&self, stack: &mut ItemStack) {
        let bees = self
            .bees
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        stack.set_data_component(BeesImpl { bees });
    }

    fn collect_loot_components(&self, stack: &mut ItemStack, tool: Option<&ItemStack>) {
        if tool
            .is_some_and(|t| !t.is_empty() && t.get_enchantment_level(&Enchantment::SILK_TOUCH) > 0)
        {
            self.collect_item_components(stack);
        }
    }

    fn remove_components_from_tag(&self, nbt: &mut NbtCompound) {
        nbt.child_tags.remove("bees");
    }

    fn apply_item_components(&self, stack: &ItemStack) {
        let mut stored = self
            .bees
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        stored.clear();
        if let Some(bees) = stack.get_data_component::<BeesImpl>() {
            stored.extend(bees.bees.iter().cloned());
        }
    }

    fn set_changed(&self, world: &Arc<World>) {
        if !self.is_empty() && self.is_fire_nearby(world) {
            self.empty_all_living_from_hive(world, world.get_block_state_id(&self.position), None);
        }
        self.changes.mark_unsaved();
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn on_player_destroyed(
        &self,
        world: &Arc<World>,
        state: BlockStateId,
        player: &Arc<Player>,
        tool: &ItemStack,
    ) {
        if beehive::releases_bees_when_mined(Block::from_state_id(state), tool) {
            world.update_neighbour_for_output_signal(&self.position, Block::from_state_id(state));
            beehive::anger_nearby_bees(world, &self.position);
        }
        player.trigger_advancement(
            crate::entity::player::advancement::trigger::AdvancementTrigger::BeeNestDestroyed {
                block_id: format!("minecraft:{}", Block::from_state_id(state).name),
                tool: tool.clone(),
                num_bees_inside: self.occupant_count() as i32,
            },
        );
    }
}

fn as_bee(entity: &dyn EntityBase) -> Option<&dyn Bee> {
    match entity.get_mob()?.role()? {
        MobRole::Bee(bee) => Some(bee),
        _ => None,
    }
}

impl BeehiveBlockEntity {
    pub const ID: &'static str = "minecraft:beehive";

    #[must_use]
    pub const fn new(position: BlockPos) -> Self {
        Self {
            position,
            bees: Mutex::new(Vec::new()),
            flower_pos: Mutex::new(None),
            releasing: AtomicUsize::new(0),
            changes: BlockEntityChanges::new(),
        }
    }

    pub fn occupant_count(&self) -> usize {
        self.bees
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
            + self.releasing.load(Relaxed)
    }

    pub fn is_full(&self) -> bool {
        self.occupant_count() == MAX_OCCUPANTS
    }

    pub fn is_empty(&self) -> bool {
        self.occupant_count() == 0
    }

    pub fn is_fire_nearby(&self, world: &World) -> bool {
        BlockPos::iterate_outwards(self.position, 1, 1, 1)
            .any(|pos| world.get_block(&pos) == &Block::FIRE)
    }

    pub fn add_occupant(&self, world: &World, bee: &dyn Bee) {
        if self.occupant_count() >= MAX_OCCUPANTS || bee.get_entity().removed.load(Relaxed) {
            return;
        }
        let entity = bee.get_entity();
        if let Some(vehicle) = entity.get_vehicle() {
            vehicle.get_entity().remove_passenger_sync(entity.entity_id);
        }
        let passengers = entity
            .passengers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        for passenger in passengers {
            entity.remove_passenger_sync(passenger.get_entity().entity_id);
        }
        entity.drop_leash();
        let mut data = NbtCompound::new();
        bee.write_nbt(&mut data);
        data.child_tags
            .retain(|key, _| !IGNORED_BEE_TAGS.contains(&key.as_ref()));
        let occupant = BeesImpl::bee_occupant(data, 0);
        let mut stored = self
            .bees
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if stored.len() + self.releasing.load(Relaxed) >= MAX_OCCUPANTS {
            return;
        }
        stored.push(occupant);
        drop(stored);
        if let Some(pos) = bee.saved_flower_pos() {
            let has_flower = self
                .flower_pos
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .is_some();
            if !has_flower || world.random().next_bool() {
                *self
                    .flower_pos
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(pos);
            }
        }
        world.play_sound(
            Sound::BlockBeehiveEnter,
            SoundCategory::Blocks,
            &self.position.to_f64(),
        );
        let state = world.get_block_state(&self.position);
        world.emit_game_event_with_context(
            GameEvent::BlockChange.name(),
            self.position.to_centered_f64(),
            &GameEventContext::new(Some(bee), Some(state)),
        );
        world.remove_entity(bee);
        self.changes.mark_unsaved();
    }

    pub fn empty_all_living_from_hive(
        &self,
        world: &Arc<World>,
        state: BlockStateId,
        player: Option<&Arc<Player>>,
    ) {
        let released = self.release_all_occupants(world, state, BeeReleaseStatus::Emergency);
        let Some(player) = player else {
            return;
        };
        let player_pos = player.get_entity().pos.load();
        let sedated = campfire::is_smokey_pos(world, &self.position);
        for released in &released {
            let Some(bee) = as_bee(released.as_ref()) else {
                continue;
            };
            if bee
                .get_entity()
                .pos
                .load()
                .squared_distance_to_vec(&player_pos)
                <= 16.0
            {
                if sedated {
                    bee.set_cannot_enter_hive_ticks(MIN_TICKS_BEFORE_REENTERING_HIVE);
                } else {
                    bee.set_mob_target(Some(player.clone()), TargetReason::Angry);
                }
            }
        }
    }

    fn release_all_occupants(
        &self,
        world: &Arc<World>,
        state: BlockStateId,
        status: BeeReleaseStatus,
    ) -> Vec<Arc<dyn EntityBase>> {
        let candidates = self
            .bees
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if candidates.is_empty() {
            return Vec::new();
        }
        let flower = *self
            .flower_pos
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut spawned = Vec::new();
        let mut expected = state;
        for entry in candidates {
            let Some(claimed_idx) = self.claim_occupant(&entry) else {
                continue;
            };
            let released = entry.extract_compound().and_then(|occupant| {
                self.release_occupant(world, state, occupant, &mut expected, status, flower)
            });
            if let Some(bee) = released {
                spawned.push(bee);
                self.releasing.fetch_sub(1, Relaxed);
            } else {
                self.restore_claimed_occupant(claimed_idx, entry);
            }
        }
        if !spawned.is_empty() {
            self.changes.mark_unsaved();
        }
        spawned
    }

    fn tick_occupants(&self, world: &Arc<World>, state: BlockStateId) {
        let ready = {
            let mut bees = self
                .bees
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if bees.is_empty() {
                return;
            }
            let mut ready = Vec::new();
            for entry in bees.iter_mut() {
                if let NbtTag::Compound(occupant) = entry {
                    let old_ticks = occupant
                        .get_int("ticks_in_hive")
                        .or_else(|| occupant.get_int("TicksInHive"))
                        .unwrap_or_default();
                    let minimum = occupant
                        .get_int("min_ticks_in_hive")
                        .or_else(|| occupant.get_int("MinOccupationTicks"))
                        .unwrap_or(BeesImpl::MIN_OCCUPATION_TICKS_NECTARLESS);
                    occupant.put_int("ticks_in_hive", old_ticks.saturating_add(1));
                    if old_ticks > minimum {
                        ready.push(entry.clone());
                    }
                }
            }
            ready
        };
        if ready.is_empty() || world.bees_stay_in_hive(&self.position) {
            return;
        }
        let props = BeeNestLikeProperties::from_state_id(state);
        let entrance = self.position.offset(props.facing.to_offset());
        if !world.get_block_state(&entrance).collision_shapes.is_empty() {
            return;
        }
        let flower = *self
            .flower_pos
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut changed = false;
        // Vanilla computes every delivery from the tick-start state. Only our own
        // successful writes can change the expected state between spawn callbacks.
        let mut expected = state;
        for entry in ready {
            let Some(claimed_idx) = self.claim_occupant(&entry) else {
                continue;
            };
            let released = entry.extract_compound().is_some_and(|occupant| {
                let has_nectar = occupant
                    .get_compound("entity_data")
                    .or_else(|| occupant.get_compound("EntityData"))
                    .and_then(|d| d.get_bool("HasNectar"))
                    .unwrap_or(false);
                let status = if has_nectar {
                    BeeReleaseStatus::HoneyDelivered
                } else {
                    BeeReleaseStatus::BeeReleased
                };
                self.release_occupant(world, state, occupant, &mut expected, status, flower)
                    .is_some()
            });
            if released {
                self.releasing.fetch_sub(1, Relaxed);
                changed = true;
            } else {
                self.restore_claimed_occupant(claimed_idx, entry);
            }
        }
        if changed {
            self.changes.mark_unsaved();
        }
    }

    pub fn claim_occupant(&self, target: &NbtTag) -> Option<usize> {
        let mut bees = self
            .bees
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let idx = bees.iter().position(|entry| entry == target)?;
        // Reserve the slot across spawn callbacks without holding the hive lock.
        self.releasing.fetch_add(1, Relaxed);
        bees.remove(idx);
        Some(idx)
    }

    pub fn restore_claimed_occupant(&self, preferred_idx: usize, entry: NbtTag) {
        let mut bees = self
            .bees
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let idx = preferred_idx.min(bees.len());
        bees.insert(idx, entry);
        self.releasing.fetch_sub(1, Relaxed);
    }

    fn release_occupant(
        &self,
        world: &Arc<World>,
        state: BlockStateId,
        occupant: &NbtCompound,
        expected: &mut BlockStateId,
        status: BeeReleaseStatus,
        flower: Option<BlockPos>,
    ) -> Option<Arc<dyn EntityBase>> {
        if world.bees_stay_in_hive(&self.position) && status != BeeReleaseStatus::Emergency {
            return None;
        }
        let block = Block::from_state_id(state);
        let mut props = BeeNestLikeProperties::from_state_id(state);
        let facing = props.facing.to_offset();
        let entrance = self.position.offset(facing);
        let front_blocked = !world.get_block_state(&entrance).collision_shapes.is_empty();
        if front_blocked && status != BeeReleaseStatus::Emergency {
            return None;
        }
        let released = self.restore_occupant(world, occupant)?;
        let bee = as_bee(released.as_ref())?;
        if let Some(flower) = flower
            && bee.saved_flower_pos().is_none()
            && world.random().next_f32() < 0.9
        {
            bee.set_saved_flower_pos(flower);
        }
        if status == BeeReleaseStatus::HoneyDelivered {
            bee.drop_off_nectar();
        }
        let entity = bee.get_entity();
        let exit_distance = if front_blocked {
            0.0
        } else {
            0.55 + f64::from(entity.width() / 2.0)
        };
        let pos = self.position.to_centered_f64().add_raw(
            f64::from(facing.x) * exit_distance,
            -f64::from(entity.height() / 2.0),
            f64::from(facing.z) * exit_distance,
        );
        entity.set_pos(pos);
        if !world.spawn_entity_with(released.clone(), || {
            if status == BeeReleaseStatus::HoneyDelivered
                && block.has_tag(&tag::Block::MINECRAFT_BEEHIVES)
                && props.honey_level < MAX_HONEY_LEVEL
            {
                let bonus = world.random().next_bounded_i32(100) == 0;
                let increase = if bonus { 2 } else { 1 };
                props.honey_level = (props.honey_level + increase).min(MAX_HONEY_LEVEL);
                let next = props.to_state_id(block);
                if world
                    .set_block_state_if(&self.position, next, BlockFlags::NOTIFY_ALL, |current| {
                        current == *expected
                            && world
                                .get_live_block_entity(&self.position)
                                .is_some_and(|entity| {
                                    entity
                                        .as_any()
                                        .downcast_ref::<Self>()
                                        .is_some_and(|hive| std::ptr::eq(hive, self))
                                })
                    })
                    .is_some()
                {
                    *expected = next;
                }
            }
            let center = self.position.to_centered_f64();
            world.play_sound(Sound::BlockBeehiveExit, SoundCategory::Blocks, &center);
            let current_state = world.get_block_state(&self.position);
            world.emit_game_event_with_context(
                GameEvent::BlockChange.name(),
                center,
                &GameEventContext::new(Some(bee), Some(current_state)),
            );
            true
        }) {
            return None;
        }
        Some(released)
    }

    pub(crate) fn has_living_occupants(&self) -> bool {
        let bees = self
            .bees
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.releasing.load(Relaxed) != 0
            || bees.iter().any(|entry| {
                entry
                    .extract_compound()
                    .and_then(Self::inhabitant_data)
                    .is_some()
            })
    }

    fn inhabitant_data(occupant: &NbtCompound) -> Option<&NbtCompound> {
        let data = occupant
            .get_compound("entity_data")
            .or_else(|| occupant.get_compound("EntityData"))?;
        // Creative inventory updates used to lose the bee's type on decode.
        let entity_type = EntityType::from_name(data.get_string("id").unwrap_or("minecraft:bee"))?;
        entity_type
            .has_tag(&tag::EntityType::MINECRAFT_BEEHIVE_INHABITORS)
            .then_some(data)
    }

    fn restore_occupant(
        &self,
        world: &Arc<World>,
        occupant: &NbtCompound,
    ) -> Option<Arc<dyn EntityBase>> {
        let mut data = Self::inhabitant_data(occupant)?.clone();
        data.child_tags
            .retain(|key, _| !IGNORED_BEE_TAGS.contains(&key.as_ref()));
        let ticks = occupant
            .get_int("ticks_in_hive")
            .or_else(|| occupant.get_int("TicksInHive"))
            .unwrap_or_default()
            .max(0);
        let restored = from_entity(Entity::new(
            world.clone(),
            self.position.to_centered_f64(),
            &EntityType::BEE,
        ));
        let bee = as_bee(restored.as_ref())?;
        bee.read_nbt_non_mut(&data);
        bee.set_hive_pos(self.position);
        bee.get_entity().set_has_no_gravity(true);
        if let Some(ageable) = bee.as_ageable()
            && !ageable.is_age_locked()
        {
            let age = bee.get_entity().age.load(Relaxed);
            ageable.set_age(if age < 0 {
                age.saturating_add(ticks).min(0)
            } else {
                age.saturating_sub(ticks).max(0)
            });
        }
        let mob = bee.get_mob_entity();
        mob.love_ticks.store(
            mob.love_ticks.load(Relaxed).saturating_sub(ticks).max(0),
            Relaxed,
        );
        Some(restored)
    }
}
