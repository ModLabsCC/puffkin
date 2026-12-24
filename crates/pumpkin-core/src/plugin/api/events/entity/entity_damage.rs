use std::sync::Arc;

use pumpkin_data::damage::DamageType;
use pumpkin_macros::{Event, cancellable};
use uuid::Uuid;

use crate::{entity::EntityBase, world::World};

/// An event that occurs when an entity takes damage.
#[cancellable]
#[derive(Event, Clone)]
pub struct EntityDamageEvent {
    pub world: Arc<World>,

    /// The ID of the entity taking damage.
    pub entity_id: i32,

    /// The amount of damage taken.
    pub damage: f32,

    /// The damage type.
    pub damage_type: DamageType,

    /// The entity that dealt the damage, such as an arrow.
    pub source: Option<Uuid>,

    /// The entity responsible for it, such as the arrow's shooter.
    pub cause: Option<Uuid>,
}

impl EntityDamageEvent {
    #[must_use]
    pub const fn new(
        world: Arc<World>,
        entity_id: i32,
        damage_type: DamageType,
        damage_amount: f32,
    ) -> Self {
        Self {
            world,
            entity_id,
            damage: damage_amount,
            damage_type,
            source: None,
            cause: None,
            cancelled: false,
        }
    }

    /// Sets who dealt the damage and who is responsible for it.
    #[must_use]
    pub fn dealt_by(
        mut self,
        source: Option<&dyn EntityBase>,
        cause: Option<&dyn EntityBase>,
    ) -> Self {
        self.source = source.map(|entity| entity.get_entity().entity_uuid);
        self.cause = cause.map(|entity| entity.get_entity().entity_uuid);
        self
    }
}
