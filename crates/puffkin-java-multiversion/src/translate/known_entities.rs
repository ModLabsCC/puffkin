//! What the translator remembers of the entities a client knows.

use pumpkin_data::entity::EntityType;
use pumpkin_util::math::vector3::Vector3;
use rustc_hash::FxHashMap;

pub struct KnownEntity {
    /// Of 26.4.
    entity_type: u16,
    /// The flags of a horse or wolf in 26.4.
    pub flags: u8,
    /// What older clients have in the same byte besides: the saddle or the anger.
    pub added_flags: u8,
    /// How far the entity is from where clients before 1.9 have it, in 1/4096 blocks.
    pub unsent_move: Vector3<i32>,
}

impl KnownEntity {
    pub const fn entity_type(&self) -> Option<&'static EntityType> {
        EntityType::from_raw(self.entity_type)
    }
}

/// The entities the client knows.
#[derive(Default)]
pub struct KnownEntities {
    by_id: FxHashMap<i32, KnownEntity>,
    /// The last game time the client got, which the anger of 26.4 ends at.
    pub game_time: i64,
}

impl KnownEntities {
    /// Remembers a spawned entity.
    pub fn insert(&mut self, entity_id: i32, entity_type: u16) {
        self.by_id.insert(
            entity_id,
            KnownEntity {
                entity_type,
                flags: 0,
                added_flags: 0,
                unsent_move: Vector3::new(0, 0, 0),
            },
        );
    }

    pub fn get(&self, entity_id: i32) -> Option<&'static EntityType> {
        self.by_id.get(&entity_id)?.entity_type()
    }

    pub fn get_mut(&mut self, entity_id: i32) -> Option<&mut KnownEntity> {
        self.by_id.get_mut(&entity_id)
    }

    pub fn remove(&mut self, entity_id: i32) {
        self.by_id.remove(&entity_id);
    }

    pub fn clear(&mut self) {
        self.by_id.clear();
    }
}
