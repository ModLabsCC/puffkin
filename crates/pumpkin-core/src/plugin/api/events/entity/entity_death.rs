use crate::entity::{EntityBase, player::Player};
use pumpkin_data::{damage::DamageType, item_stack::ItemStack};
use pumpkin_macros::{Event, cancellable};
use pumpkin_util::text::TextComponent;
use std::sync::Arc;
use uuid::Uuid;

/// An event that occurs when an entity dies, before its drops appear.
#[derive(Event, Clone)]
pub struct EntityDeathEvent {
    /// The ID of the entity that died.
    pub entity_id: i32,

    /// The entity that died.
    pub entity: Arc<dyn EntityBase>,

    /// What killed it.
    pub damage_type: DamageType,

    /// Who killed it.
    pub killer: Option<Uuid>,

    /// The loot and equipment it drops. Chests it carries are not part of this.
    pub drops: Vec<ItemStack>,

    /// The amount of experience dropped by the entity.
    pub dropped_exp: i32,
}

impl EntityDeathEvent {
    #[must_use]
    pub fn new(entity: Arc<dyn EntityBase>, damage_type: DamageType, killer: Option<Uuid>) -> Self {
        Self {
            entity_id: entity.get_entity().entity_id,
            entity,
            damage_type,
            killer,
            drops: Vec::new(),
            dropped_exp: 0,
        }
    }
}

/// An event that occurs when a player dies.
#[cancellable]
#[derive(Event, Clone)]
pub struct PlayerDeathEvent {
    /// The player that died.
    pub player: Arc<Player>,

    /// The death message to be broadcasted.
    pub death_message: TextComponent,

    /// The amount of experience dropped by the player.
    pub dropped_exp: i32,

    /// Whether the player keeps their inventory upon death.
    pub keep_inventory: bool,
}

impl PlayerDeathEvent {
    #[must_use]
    pub const fn new(
        player: Arc<Player>,
        death_message: TextComponent,
        dropped_exp: i32,
        keep_inventory: bool,
    ) -> Self {
        Self {
            player,
            death_message,
            dropped_exp,
            keep_inventory,
            cancelled: false,
        }
    }
}
