//! Vanilla `Mob.finalizeSpawn`: the step run on freshly created mobs before they enter the world.

use std::sync::Arc;

use puffkin_data::Block;
use puffkin_data::attributes::Attributes;
use puffkin_data::effect::StatusEffect;
use puffkin_data::entity::EntityType;
use puffkin_data::entity_variant::{AxolotlVariant, FoxVariant, HorseVariant, RabbitVariant};
use puffkin_util::random::RandomSource;

use crate::entity::EntityBase;
use crate::entity::attributes::{Modifier, ModifierOperation};
use crate::entity::mob::{Mob, MobEntity};
use crate::world::World;
use crate::world::brightness::light_level_curve;
use puffkin_data::chunk::Biome;
use puffkin_data::fluid::Fluid;
use puffkin_data::tag::Tag;
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::math::boundingbox::BoundingBox;
use puffkin_util::math::position::BlockPos;
use puffkin_world::world::BlockAccessor;

pub const RANDOM_SPAWN_BONUS_ID: &str = "minecraft:random_spawn_bonus";

pub trait SpawnRuleLevel: BlockAccessor {
    fn world(&self) -> &Arc<World>;

    /// Vanilla `LevelAccessor.getRandom`.
    fn random(&self) -> &RandomSource;

    fn get_sky_light_level(&self, pos: &BlockPos) -> u8;

    fn get_block_light_level(&self, pos: &BlockPos) -> u8;

    fn get_sky_darken(&self) -> u8;

    fn get_biome(&self, pos: &BlockPos) -> &'static Biome;

    /// The entities in `area` that already live in the level.
    fn get_entities_of_type(
        &self,
        area: &BoundingBox,
        entity_type: &'static EntityType,
    ) -> Vec<Arc<dyn EntityBase>>;

    /// Whether `pos` lies in a piece of a generated structure from the `structures` tag.
    fn has_structure_piece_at(&self, pos: BlockPos, structures: &Tag) -> bool;

    fn get_fluid(&self, pos: &BlockPos) -> &'static Fluid {
        Fluid::of_block_state(self.get_block_state_id(pos))
    }

    fn get_raw_brightness(&self, pos: &BlockPos, sky_darken: u8) -> u8 {
        self.get_sky_light_level(pos)
            .saturating_sub(sky_darken)
            .max(self.get_block_light_level(pos))
    }

    fn get_max_local_raw_brightness(&self, pos: &BlockPos) -> u8 {
        self.get_raw_brightness(pos, self.get_sky_darken())
    }

    fn get_pathfinding_cost_from_light_levels(&self, pos: &BlockPos) -> f32 {
        light_level_curve(
            self.get_max_local_raw_brightness(pos),
            self.world().dimension.ambient_light,
        ) - 0.5
    }

    fn contains_any_liquid(&self, bounding_box: BoundingBox) -> bool {
        let min = BlockPos::new(
            bounding_box.min.x.floor() as i32,
            bounding_box.min.y.floor() as i32,
            bounding_box.min.z.floor() as i32,
        );
        let max = BlockPos::new(
            bounding_box.max.x.ceil() as i32 - 1,
            bounding_box.max.y.ceil() as i32 - 1,
            bounding_box.max.z.ceil() as i32 - 1,
        );
        BlockPos::iterate(min, max).any(|pos| self.get_fluid(&pos).id != Fluid::EMPTY.id)
    }

    fn is_space_empty(&self, bounding_box: BoundingBox) -> bool {
        BlockPos::iterate(bounding_box.min_block_pos(), bounding_box.max_block_pos()).all(|pos| {
            !World::check_collision(
                &bounding_box,
                pos,
                self.get_block_state(&pos),
                false,
                |_| (),
            )
        })
    }

    fn can_see_sky_from_below_water(&self, pos: &BlockPos) -> bool {
        let sea_level = self.world().sea_level;
        if pos.0.y >= sea_level {
            return self.can_see_sky(pos);
        }
        let mut scan = BlockPos::new(pos.0.x, sea_level, pos.0.z);
        if !self.can_see_sky(&scan) {
            return false;
        }
        for y in (pos.0.y + 1..sea_level).rev() {
            scan.0.y = y;
            let (block, state) = self.get_block_and_state(&scan);
            // Vanilla BlockState.liquid() excludes waterlogged blocks and aquatic plants.
            if state.opacity > 0
                && ![&Block::WATER, &Block::LAVA, &Block::BUBBLE_COLUMN].contains(&block)
            {
                return false;
            }
        }
        true
    }

    fn can_see_sky(&self, pos: &BlockPos) -> bool {
        let dimension = &self.world().dimension;
        pos.0.y >= dimension.min_y
            && pos.0.y < dimension.min_y + dimension.height
            && self.get_sky_light_level(pos) >= crate::world::MAX_LIGHT_LEVEL
    }
}

impl SpawnRuleLevel for Arc<World> {
    fn world(&self) -> &Self {
        self
    }

    fn random(&self) -> &RandomSource {
        World::random(self)
    }

    fn get_sky_light_level(&self, pos: &BlockPos) -> u8 {
        World::get_sky_light_level(self, pos)
    }

    fn get_block_light_level(&self, pos: &BlockPos) -> u8 {
        World::get_block_light_level(self, pos).unwrap_or(0)
    }

    fn get_sky_darken(&self) -> u8 {
        World::get_sky_darken(self) as u8
    }

    fn get_biome(&self, pos: &BlockPos) -> &'static Biome {
        World::get_biome(self, pos)
    }

    fn get_entities_of_type(
        &self,
        area: &BoundingBox,
        entity_type: &'static EntityType,
    ) -> Vec<Arc<dyn EntityBase>> {
        self.get_entities_of_type_at_box(area, |other| other == entity_type)
    }

    fn has_structure_piece_at(&self, pos: BlockPos, structures: &Tag) -> bool {
        World::has_structure_piece_at(self, pos, structures)
    }

    fn get_pathfinding_cost_from_light_levels(&self, pos: &BlockPos) -> f32 {
        World::get_pathfinding_cost_from_light_levels(self, pos)
    }

    fn contains_any_liquid(&self, bounding_box: BoundingBox) -> bool {
        World::contains_any_liquid(self, bounding_box)
    }

    fn is_space_empty(&self, bounding_box: BoundingBox) -> bool {
        World::is_space_empty(self, bounding_box)
    }

    fn can_see_sky(&self, pos: &BlockPos) -> bool {
        World::can_see_sky(self, pos)
    }
}

/// State shared by every mob of one spawn group (vanilla `SpawnGroupData`).
pub enum SpawnGroupData {
    WolfPack(puffkin_data::wolf_variant::WolfVariant),
    Ageable {
        group_size: u32,
        should_spawn_baby: bool,
        baby_spawn_chance: f32,
    },
    School(std::sync::Weak<dyn EntityBase>),
    TropicalFish {
        leader: std::sync::Weak<dyn EntityBase>,
        variant: i32,
    },
    /// The effect the first spider of a group rolled on hard difficulty.
    SpiderEffects(Option<&'static StatusEffect>),
    /// A llama spawn group sharing the first llama's variant.
    Llama {
        variant: puffkin_data::entity_variant::LlamaVariant,
        group_size: u32,
    },
    /// A horse spawn group sharing the first horse's coat color.
    Horse {
        color: HorseVariant,
        group_size: u32,
    },
    /// Vanilla `FoxGroupData`: the group's variant and how many joined so far.
    Fox {
        variant: FoxVariant,
        size: u32,
    },
    Rabbit {
        variant: RabbitVariant,
        group_size: u32,
    },
    Zombie {
        is_baby: bool,
        can_spawn_jockey: bool,
    },
    Axolotl {
        types: [AxolotlVariant; 2],
        group_size: u32,
    },
}

impl MobEntity {
    /// Vanilla `Mob.finalizeSpawn`: random follow range bonus and left-handedness.
    pub fn finalize_spawn_base(&self, level: &dyn SpawnRuleLevel) {
        let left_handed = {
            let mut attributes = self
                .living_entity
                .attributes
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let random = level.random();
            if let Some(follow_range) = attributes.get_mut(&Attributes::FOLLOW_RANGE.id)
                && !follow_range
                    .modifiers
                    .iter()
                    .any(|modifier| modifier.id == RANDOM_SPAWN_BONUS_ID)
            {
                follow_range.add_or_replace_permanent_modifier(Modifier {
                    id: RANDOM_SPAWN_BONUS_ID.to_string(),
                    amount: random.next_triangular(0.0, 0.114_850_000_000_000_01),
                    operation: ModifierOperation::MultiplyBase,
                });
            }
            random.next_f32() < 0.05
        };
        self.set_left_handed(left_handed);
    }

    /// Queues a mob to be added and mounted onto this one when it enters the world.
    pub fn add_pending_rider(&self, rider: Arc<dyn EntityBase>) {
        self.pending_riders
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(rider);
    }

    /// Queues a vehicle this mob rides as its first passenger once it enters the world.
    pub fn set_pending_vehicle(&self, vehicle: Arc<dyn EntityBase>) {
        *self
            .pending_vehicle
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(vehicle);
    }

    pub(crate) fn take_pending_vehicle(&self) -> Option<Arc<dyn EntityBase>> {
        self.pending_vehicle
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
    }

    pub(crate) fn take_pending_riders(&self) -> Vec<Arc<dyn EntityBase>> {
        std::mem::take(
            &mut *self
                .pending_riders
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
    }
}

/// Why a mob is being spawned, passed to [`finalize_spawn`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EntitySpawnReason {
    Natural,
    ChunkGeneration,
    Spawner,
    Structure,
    Breeding,
    MobSummoned,
    Jockey,
    Event,
    Conversion,
    Reinforcement,
    Triggered,
    Bucket,
    SpawnItemUse,
    Command,
    Dispenser,
    Patrol,
    TrialSpawner,
    Load,
    DimensionTravel,
}

impl EntitySpawnReason {
    #[must_use]
    pub const fn is_spawner(self) -> bool {
        matches!(self, Self::Spawner | Self::TrialSpawner)
    }

    #[must_use]
    pub const fn ignores_light_requirements(self) -> bool {
        matches!(self, Self::TrialSpawner)
    }
}

/// Finalizes `entity` if it is a mob, and returns the group data for the next mob of the group.
pub fn finalize_spawn(
    entity: &Arc<dyn EntityBase>,
    level: &dyn SpawnRuleLevel,
    reason: EntitySpawnReason,
    group_data: Option<SpawnGroupData>,
) -> Option<SpawnGroupData> {
    match entity.get_mob() {
        Some(mob) => mob.finalize_spawn(level, reason, group_data),
        None => group_data,
    }
}

/// Mounts the riders and the vehicle that a mob queued while it was finalized, and saves them all.
pub(crate) fn save_with_riders(entity: &Arc<dyn EntityBase>) -> NbtCompound {
    let mut root = entity.clone();
    if let Some(mob) = entity.get_mob().map(Mob::get_mob_entity) {
        if let Some(vehicle) = mob.take_pending_vehicle() {
            // This mob mounts before the vehicle's other riders.
            mount(&vehicle, entity.clone());
            if let Some(vehicle_mob) = vehicle.get_mob().map(Mob::get_mob_entity) {
                for rider in vehicle_mob.take_pending_riders() {
                    mount(&vehicle, rider);
                }
            }
            root = vehicle;
        }
        for rider in mob.take_pending_riders() {
            mount(entity, rider);
        }
    }
    let mut nbt = NbtCompound::new();
    root.write_nbt(&mut nbt);
    nbt
}

fn mount(vehicle: &Arc<dyn EntityBase>, rider: Arc<dyn EntityBase>) {
    vehicle
        .get_entity()
        .add_passenger_silently(vehicle.clone(), rider);
}

impl MobEntity {
    /// Baby state kept only as a negative age and the shared baby flag (zombified piglins,
    /// which never grow up).
    pub fn set_baby_by_age(&self) {
        let entity = &self.living_entity.entity;
        entity
            .age
            .store(-24000, std::sync::atomic::Ordering::Relaxed);
        entity.set_synced_data(puffkin_data::tracked_data::ageable_mob::DATA_BABY_ID, true);
        entity.refresh_dimensions();
    }

    /// Baby state kept as a mob's own flag and synced key (vanilla zombies and piglins), so it
    /// never ages up.
    pub fn set_baby_flag(
        &self,
        flag: &std::sync::atomic::AtomicBool,
        tracked: puffkin_data::tracked_data::TrackedData,
        baby: bool,
    ) {
        flag.store(baby, std::sync::atomic::Ordering::Relaxed);
        let entity = &self.living_entity.entity;
        entity.set_synced_data(tracked, baby);
        // Puffkin's negative age is what reports the Bedrock baby flag.
        entity.age.store(
            if baby { -24000 } else { 0 },
            std::sync::atomic::Ordering::Relaxed,
        );
        entity.refresh_dimensions();
    }
}
