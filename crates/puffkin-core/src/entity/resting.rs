//! Leaves out the physics of mobs that stand still.
//!
//! In every tick gravity pulls a standing mob into the ground, and the ground stops it. That
//! searches the blocks, fluids and entities around the mob several times and changes nothing. Once
//! a tick went like this, the next one does as well, unless something it depends on has changed.

use std::sync::atomic::Ordering::Relaxed;

use puffkin_data::Block;
use puffkin_data::effect::StatusEffect;
use puffkin_util::math::boundingbox::BoundingBox;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector2::Vector2;
use puffkin_util::math::vector3::Vector3;
use puffkin_util::wide_cell::Wide;

use super::living::LivingEntity;
use super::{Entity, EntityBase};
use crate::world::World;

/// How many chunks a mob can stand in. Larger ones never rest.
const MAX_CHUNKS: usize = 4;

/// What the physics of a standing mob depend on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct RestingPlace {
    surroundings: Surroundings,
    velocity: Vector3<f64>,
    gravity: f64,
    air_drag: f64,
    fire_ticks: i32,
    /// Whether a tick here changes nothing.
    rests: bool,
}

/// The blocks that a mob can touch.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Surroundings {
    position: Vector3<f64>,
    bounding_box: BoundingBox,
    eye_height: f64,
    /// [`BlockVersion`](puffkin_world::chunk::BlockVersion) of the chunks below the box.
    block_versions: [u64; MAX_CHUNKS],
}

impl RestingPlace {
    /// No place equals it.
    pub(super) const NOWHERE: Self = {
        let nowhere = Vector3::new(f64::NAN, f64::NAN, f64::NAN);
        Self {
            surroundings: Surroundings {
                position: nowhere,
                bounding_box: BoundingBox {
                    min: nowhere,
                    max: nowhere,
                },
                eye_height: 0.0,
                block_versions: [0; MAX_CHUNKS],
            },
            velocity: nowhere,
            gravity: 0.0,
            air_drag: 0.0,
            fire_ticks: 0,
            rests: false,
        }
    };
}

impl Wide for RestingPlace {
    type Words = [u64; 21];

    fn into_words(self) -> Self::Words {
        let Surroundings {
            position,
            bounding_box: BoundingBox { min, max },
            eye_height,
            block_versions: [first, second, third, fourth],
        } = self.surroundings;
        let velocity = self.velocity;
        [
            position.x.to_bits(),
            position.y.to_bits(),
            position.z.to_bits(),
            min.x.to_bits(),
            min.y.to_bits(),
            min.z.to_bits(),
            max.x.to_bits(),
            max.y.to_bits(),
            max.z.to_bits(),
            velocity.x.to_bits(),
            velocity.y.to_bits(),
            velocity.z.to_bits(),
            eye_height.to_bits(),
            self.gravity.to_bits(),
            self.air_drag.to_bits(),
            first,
            second,
            third,
            fourth,
            u64::from(self.fire_ticks.cast_unsigned()),
            u64::from(self.rests),
        ]
    }

    fn from_words(words: Self::Words) -> Self {
        let number = |index: usize| f64::from_bits(words[index]);
        let vector = |index| Vector3::new(number(index), number(index + 1), number(index + 2));
        Self {
            surroundings: Surroundings {
                position: vector(0),
                bounding_box: BoundingBox {
                    min: vector(3),
                    max: vector(6),
                },
                eye_height: number(12),
                block_versions: [words[15], words[16], words[17], words[18]],
            },
            velocity: vector(9),
            gravity: number(13),
            air_drag: number(14),
            fire_ticks: (words[19] as u32).cast_signed(),
            rests: words[20] != 0,
        }
    }
}

impl Surroundings {
    /// `None` if a chunk is missing or there are too many.
    fn of(entity: &Entity) -> Option<Self> {
        let bounding_box = entity.bounding_box.load();
        Some(Self {
            position: entity.pos.load(),
            bounding_box,
            eye_height: entity.get_eye_height(),
            block_versions: block_versions(&entity.world.load(), &bounding_box)?,
        })
    }
}

fn block_versions(world: &World, area: &BoundingBox) -> Option<[u64; MAX_CHUNKS]> {
    let min = area.min_block_pos().chunk_position();
    let max = area.max_block_pos().chunk_position();
    let mut versions = [0; MAX_CHUNKS];
    let chunks = (min.x..=max.x).flat_map(|x| (min.y..=max.y).map(move |z| Vector2::new(x, z)));
    for (index, chunk) in chunks.enumerate() {
        *versions.get_mut(index)? = world
            .level
            .read_chunk_sync(&chunk, |chunk| chunk.section.block_version.get())?;
    }
    Some(versions)
}

/// Whether the shape of a block depends on more than its state.
fn has_changing_shape(block: &Block) -> bool {
    [
        Block::POWDER_SNOW,
        Block::SCAFFOLDING,
        Block::WATER,
        Block::LAVA,
        Block::MOVING_PISTON,
    ]
    .iter()
    .any(|changing| changing == block)
}

impl LivingEntity {
    /// Whether neither the mob nor a block around it has moved since a tick changed nothing. It
    /// then still touches no fluid and is in no wall.
    pub(super) fn stayed_in_resting_place(&self) -> bool {
        let place = self.resting_place.load();
        place.rests && Surroundings::of(&self.entity) == Some(place.surroundings)
    }

    /// Vanilla `LivingEntity.travel` and `applyEffectsFromBlocks`.
    pub(super) fn travel_unless_resting(&self, caller: &dyn EntityBase) {
        let place = self.possible_resting_place(caller);
        let last = self.resting_place.load();
        let known = place.is_some_and(|place| {
            last == RestingPlace {
                rests: last.rests,
                ..place
            }
        });
        if known && last.rests {
            return;
        }
        self.travel(caller);
        let reacted = self.entity.apply_effects_from_blocks(caller);
        if let Some(place) = place
            && !known
        {
            let rests = !reacted
                && self.possible_resting_place(caller) == Some(place)
                && self.has_settled(caller, &place.surroundings.bounding_box);
            self.resting_place.store(RestingPlace { rests, ..place });
        }
    }

    /// Where the mob is, unless it moves or something other than blocks can move it.
    fn possible_resting_place(&self, caller: &dyn EntityBase) -> Option<RestingPlace> {
        let entity = &self.entity;
        let velocity = entity.velocity.load();
        if velocity.x != 0.0
            || velocity.z != 0.0
            || !entity.on_ground.load(Relaxed)
            || self.movement_input.load() != Vector3::default()
            || caller.get_mob().is_none()
            || entity.no_physics.load(Relaxed)
            || self.discard_friction.load(Relaxed)
            || self.has_effect(&StatusEffect::LEVITATION)
        {
            return None;
        }
        let surroundings = Surroundings::of(entity)?;
        let way = surroundings
            .bounding_box
            .stretch(velocity)
            .expand_all(1.0e-7);
        if !entity.world.load().moving_blocks.near(&way).is_empty()
            || !entity.get_entity_collisions(&way, caller).is_empty()
        {
            return None;
        }
        Some(RestingPlace {
            surroundings,
            velocity,
            gravity: self.get_effective_gravity(caller),
            air_drag: self.vertical_air_drag(caller),
            fire_ticks: entity.fire_ticks.load(Relaxed),
            rests: false,
        })
    }

    /// Whether the last tick left nothing behind that makes the next one different, for a mob
    /// that it did not move.
    fn has_settled(&self, caller: &dyn EntityBase, bounding_box: &BoundingBox) -> bool {
        let entity = &self.entity;
        let world = entity.world.load();
        let min = BlockPos::floored_v(bounding_box.min).down();
        entity.fire_ticks.load(Relaxed) <= 0
            && entity.fall_distance.load() == 0.0
            && entity.move_dist.load() <= entity.next_step.load()
            && !entity.touching_water.load(Relaxed)
            && !entity.touching_lava.load(Relaxed)
            && !world.get_block_state(&entity.get_on_pos()).is_air()
            && caller.ignored_block_collisions().is_none()
            && !entity.is_in_wall()
            && !BlockPos::iterate(min, bounding_box.max_block_pos())
                .any(|pos| has_changing_shape(world.get_block(&pos)))
    }
}

#[cfg(test)]
mod tests {
    use puffkin_data::entity::EntityType;
    use puffkin_world::chunk::ChunkData;

    use super::*;
    use crate::entity::mob::{Mob, MobEntity};
    use crate::test_support::world;
    use crate::world::BlockFlags;

    struct ProbeMob(MobEntity);

    impl Mob for ProbeMob {
        fn get_mob_entity(&self) -> &MobEntity {
            &self.0
        }
    }

    /// Runs the same changes with a mob that can rest and with one that has to do its physics.
    #[tokio::test]
    async fn resting_mobs_move_like_all_others() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let world = world(&folder);
        world
            .level
            .loaded_chunks
            .insert(Vector2::new(0, 0), ChunkData::empty_sync(0, 0));
        let set_block = |pos: BlockPos, block: &Block| {
            let flags = BlockFlags::SKIP_BLOCK_ADDED_CALLBACK | BlockFlags::UPDATE_KNOWN_SHAPE;
            world.set_block_state(&pos, block.default_state.id, flags);
        };
        let run = |rests: bool| {
            let floor = BlockPos::new(3, 63, 3);
            let side = BlockPos::new(4, 64, 3);
            set_block(floor, &Block::STONE);
            set_block(side, &Block::AIR);
            let start = Vector3::new(3.5, 64.0, 3.5);
            let mob = ProbeMob(MobEntity::new(Entity::new(
                world.clone(),
                start,
                &EntityType::COW,
            )));
            let living = &mob.0.living_entity;
            let entity = &living.entity;
            let mut states = Vec::new();
            let mut rested = Vec::new();
            for tick in 0..40 {
                match tick {
                    10 => set_block(side, &Block::STONE),
                    15 => entity.velocity.store(Vector3::new(0.2, 0.0, 0.0)),
                    20 => living.movement_input.store(Vector3::new(0.0, 0.0, 0.1)),
                    22 => living.movement_input.store(Vector3::default()),
                    33 => set_block(floor, &Block::AIR),
                    _ => {}
                }
                if !rests {
                    living.resting_place.store(RestingPlace::NOWHERE);
                }
                rested.push(living.stayed_in_resting_place());
                living.travel_unless_resting(&mob);
                states.push((
                    entity.pos.load(),
                    entity.velocity.load(),
                    entity.on_ground.load(Relaxed),
                    entity.fall_distance.load(),
                ));
            }
            (states, rested)
        };
        let (resting, rested) = run(true);
        let (moving, never) = run(false);
        world.level.shutdown().await;

        assert_eq!(resting, moving);
        assert!(!never.contains(&true));
        // Before the block next to it, after it, and after the walk. Not once the floor is gone.
        assert!(rested[9] && rested[14] && rested[32]);
        assert!(!rested[10] && !rested[33..].contains(&true));
        Ok(())
    }
}
