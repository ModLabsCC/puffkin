//! What a container tells its plugin, and what the plugin answers.

use std::sync::Arc;

use bitflags::bitflags;
use puffkin_data::item_stack::ItemStack;
use puffkin_macros::Event;
use puffkin_util::math::position::BlockPos;

use super::CustomContainer;
use super::recipe::RecipePart;
use crate::entity::EntityBase;
use crate::entity::player::Player;
use crate::plugin::{DynEventHandler, PluginManager};
use crate::world::World;

bitflags! {
    /// What a plugin wants to hear of. The server doesn't call it for anything else.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct ContainerEvents: u8 {
        const CHECK = 1;
        const START = 1 << 1;
        const DONE = 1 << 2;
        const CHANGED = 1 << 3;
        const OPENED = 1 << 4;
        const CLOSED = 1 << 5;
        const TICK = 1 << 6;
    }
}

/// Where a container is.
#[derive(Clone)]
pub struct ContainerPlace {
    pub world: Arc<World>,
    pub holder: ContainerHolder,
}

#[derive(Clone)]
pub enum ContainerHolder {
    Block(BlockPos),
    Entity(Arc<dyn EntityBase>),
}

/// The content of a slot before and after somebody changed it.
#[derive(Clone)]
pub struct SlotChange {
    pub slot: usize,
    pub before: ItemStack,
    pub after: ItemStack,
}

#[derive(Clone)]
pub enum ContainerAction {
    /// Everything that a recipe needs is there. Asked again about once a second.
    Check {
        is_allowed: bool,
    },
    Start {
        recipe: String,
        /// How long it will take, in ticks.
        time: u32,
        is_cancelled: bool,
    },
    /// The inputs are taken and the results put in after this.
    Done {
        recipe: String,
        results: Vec<RecipePart<ItemStack>>,
        is_cancelled: bool,
    },
    /// Somebody else than the container itself changed what is in it.
    Changed {
        changes: Vec<SlotChange>,
        /// `None` for hoppers and plugins.
        player: Option<Arc<Player>>,
    },
    Opened(Arc<Player>),
    Closed(Arc<Player>),
    Tick,
}

#[derive(Event, Clone)]
pub struct ContainerEvent {
    pub container: Arc<CustomContainer>,
    pub place: ContainerPlace,
    pub action: ContainerAction,
}

/// The handler of the plugin that declared a kind of container.
pub struct ContainerListener {
    pub handler: Arc<dyn DynEventHandler>,
    pub wanted: ContainerEvents,
    /// Ticks between two [`ContainerAction::Tick`].
    pub tick_interval: u32,
}

impl ContainerListener {
    /// Waits for the plugin and returns what it made of `action`.
    pub(super) fn tell(
        &self,
        container: &Arc<CustomContainer>,
        place: &ContainerPlace,
        action: ContainerAction,
    ) -> ContainerAction {
        let Some(server) = place.world.server.upgrade() else {
            return action;
        };
        let event = ContainerEvent {
            container: container.clone(),
            place: place.clone(),
            action,
        };
        PluginManager::fire_to(&server, &self.handler, event).action
    }
}
