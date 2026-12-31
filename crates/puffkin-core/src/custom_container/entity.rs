//! Containers of plugins on entities that have none of their own.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use puffkin_nbt::compound::NbtCompound;
use puffkin_util::math::vector2::Vector2;
use rustc_hash::FxHashSet;

use super::{ContainerHolder, ContainerPlace, CustomContainer, lock};
use crate::entity::player::Player;
use crate::entity::{Entity, EntityBase};
use crate::world::World;

/// An entity saves its container under this name.
pub const SAVED_IN_ENTITY: &str = "puffkin:container";
/// Vanilla `ContainerEntity.isChestVehicleStillValid`.
const DISTANCE_BUFFER: f64 = 4.0;

/// The entities of a world whose containers have to tick, by their IDs.
pub type ContainerCarriers = Mutex<BTreeSet<i32>>;

impl Entity {
    /// The container that a plugin put on it.
    #[must_use]
    pub fn get_custom_container(&self) -> Option<Arc<CustomContainer>> {
        self.custom_container.load_full()
    }

    pub(crate) fn write_custom_container(&self, nbt: &mut NbtCompound) {
        if let Some(container) = self.get_custom_container() {
            nbt.put_compound(SAVED_IN_ENTITY, container.to_nbt());
        }
    }

    pub(crate) fn read_custom_container(&self, nbt: &NbtCompound) {
        let Some(saved) = nbt.get_compound(SAVED_IN_ENTITY) else {
            return;
        };
        // `/data merge` reads everything again. Whoever looks into it can go on if it is the same.
        if (self.get_custom_container()).is_some_and(|container| container.to_nbt() == *saved) {
            return;
        }
        let world = self.world.load();
        let container = CustomContainer {
            is_on_entity: true,
            ..CustomContainer::from_nbt(saved)
        };
        container.find_kind(|name| world.container_kinds.find(name));
        if let Some(replaced) = self.custom_container.swap(Some(Arc::new(container))) {
            replaced.remove();
        }
        lock(&world.container_carriers).insert(self.entity_id);
    }

    /// Takes it off together with everything in it, as `/data remove` does.
    pub(crate) fn delete_custom_container(&self) {
        if let Some(container) = self.custom_container.swap(None) {
            container.remove();
        }
    }

    /// Gives it to the mob that this one turned into.
    pub(crate) fn hand_over_custom_container(&self, to: &Self) {
        if let Some(container) = self.custom_container.swap(None) {
            to.custom_container.store(Some(container));
            lock(&to.world.load().container_carriers).insert(to.entity_id);
        }
    }

    /// Closes it before the entity is saved to leave the world. What changed later would be lost.
    pub(crate) fn close_custom_container(&self) {
        if let Some(container) = self.get_custom_container() {
            container.remove();
        }
    }
}

impl World {
    /// Puts a container of this kind on an entity, or returns the one that is there already.
    ///
    /// # Errors
    /// The entity can't have one.
    pub fn place_container_on(
        &self,
        entity: &dyn EntityBase,
        kind: &str,
    ) -> Result<Arc<CustomContainer>, String> {
        let kind = self.container_kinds.find_running(kind)?;
        let base = entity.get_entity();
        let name = base.entity_type.resource_name;
        if entity.get_player().is_some() {
            return Err("a player can't have a container".to_owned());
        }
        if let Some(container) = base.get_custom_container() {
            return container.if_of_kind(&kind, name);
        }
        if entity.has_container_inventory() {
            return Err(format!("{name} has a container of its own"));
        }
        let is_gone = || format!("the {name} is not in the world");
        if self.get_entity_by_id(base.entity_id).is_none() {
            return Err(is_gone());
        }
        let container = Arc::new(CustomContainer {
            is_on_entity: true,
            ..CustomContainer::new(&kind)
        });
        let nothing = None::<Arc<CustomContainer>>;
        let there = (base.custom_container).compare_and_swap(&nothing, Some(container.clone()));
        if let Some(there) = &*there {
            return there.clone().if_of_kind(&kind, name);
        }
        // It can have left the world since.
        if base.is_removed() {
            base.delete_custom_container();
            return Err(is_gone());
        }
        lock(&self.container_carriers).insert(base.entity_id);
        Ok(container)
    }

    /// Takes the container of a plugin off an entity, which stays. Returns whether there was one.
    pub fn remove_container_from(self: &Arc<Self>, entity: &Entity, drops_items: bool) -> bool {
        let Some(container) = entity.custom_container.swap(None) else {
            return false;
        };
        let items = container.remove_with_items();
        if drops_items {
            self.drop_items(&entity.block_pos.load(), items);
        }
        true
    }

    pub(crate) fn tick_containers_on_entities(&self, active_chunks: &FxHashSet<Vector2<i32>>) {
        let mut carriers = Vec::new();
        lock(&self.container_carriers).retain(|id| {
            let carrier = self.get_entity_by_id(*id).and_then(|entity| {
                let container = entity.get_entity().get_custom_container()?;
                Some((entity, container))
            });
            let is_there = carrier.is_some();
            carriers.extend(carrier);
            is_there
        });
        for (entity, container) in carriers {
            let chunk = entity.get_entity().chunk_pos.load();
            if active_chunks.contains(&chunk) && container.has_work() {
                container.tick(&ContainerPlace::on_entity(&entity));
            }
        }
    }
}

impl ContainerPlace {
    #[must_use]
    pub fn on_entity(entity: &Arc<dyn EntityBase>) -> Self {
        Self {
            world: entity.get_entity().world.load_full(),
            holder: ContainerHolder::Entity(entity.clone()),
        }
    }
}

impl Player {
    /// Opens the container of a plugin on this entity, if there is one that works. A sneaking player
    /// uses the entity itself.
    pub(crate) fn use_container_on(self: &Arc<Self>, entity: &Arc<dyn EntityBase>) -> Option<bool> {
        let container = entity.get_entity().get_custom_container()?;
        container.kind()?;
        if self.get_entity().is_sneaking() {
            return None;
        }
        container.open(&ContainerPlace::on_entity(entity), self);
        Some(true)
    }

    /// Whether the player is still near enough to look into the container of this entity.
    pub(super) fn is_near_container_on(&self, entity: &dyn EntityBase) -> bool {
        self.can_interact_with_entity(entity, DISTANCE_BUFFER)
    }
}
