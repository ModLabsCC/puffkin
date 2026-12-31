//! Containers of plugins on blocks that have none of their own.

use std::sync::atomic::Ordering;
use std::sync::{Arc, PoisonError, Weak};

use puffkin_data::item_stack::ItemStack;
use puffkin_data::tag::{self, Taggable};
use puffkin_data::{Block, BlockDirection};
use puffkin_inventory::Inventory;
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::math::position::BlockPos;
use puffkin_world::chunk::ChunkData;

use super::{ContainerHolder, ContainerPlace, CustomContainer};
use crate::block::entities::{BlockEntity, BlockEntityChanges};
use crate::block::registry::BlockActionResult;
use crate::entity::player::Player;
use crate::world::World;

/// The container of a plugin on a block. Clients don't know about it.
pub struct CustomContainerBlockEntity {
    position: BlockPos,
    pub container: Arc<CustomContainer>,
}

impl CustomContainerBlockEntity {
    pub const ID: &'static str = "puffkin:container";

    /// Whether this is the saved data of one.
    #[must_use]
    pub fn is_saved_in(nbt: &NbtCompound) -> bool {
        nbt.get_string("id") == Some(Self::ID)
    }

    fn place(&self, world: &Arc<World>) -> ContainerPlace {
        ContainerPlace {
            world: world.clone(),
            holder: ContainerHolder::Block(self.position),
        }
    }
}

impl BlockEntity for CustomContainerBlockEntity {
    fn write_nbt(&self, nbt: &mut NbtCompound) {
        self.container.write_nbt(nbt);
    }

    fn from_nbt(nbt: &NbtCompound, position: BlockPos) -> Self {
        Self {
            position,
            container: Arc::new(CustomContainer::from_nbt(nbt)),
        }
    }

    fn is_ticking(&self) -> bool {
        true
    }

    fn has_work(&self) -> bool {
        self.container.has_work()
    }

    fn tick(&self, world: &Arc<World>) {
        self.container.tick(&self.place(world));
    }

    fn resource_location(&self) -> &'static str {
        Self::ID
    }

    fn get_position(&self) -> BlockPos {
        self.position
    }

    fn sends_saved_update_tag() -> bool {
        false
    }

    fn update_packet_nbt(&self) -> Option<NbtCompound> {
        None
    }

    fn get_inventory(self: Arc<Self>) -> Option<Arc<dyn Inventory>> {
        Some(self.container.clone())
    }

    fn get_lock(&self) -> Option<puffkin_data::data_component_impl::LockImpl> {
        self.container.metadata().get_lock()
    }

    fn get_custom_name(&self) -> Option<puffkin_util::text::TextComponent> {
        self.container.metadata().get_custom_name()
    }

    fn set_world(&self, world: Weak<World>) {
        if let Some(world) = world.upgrade() {
            world.has_saved_containers.store(true, Ordering::Relaxed);
            self.container
                .find_kind(|name| world.container_kinds.find(name));
        }
    }

    fn on_nbt_loaded(&self, _world: &Arc<World>, previous: Option<&dyn BlockEntity>) {
        // Whoever looks into the replaced one would lose what they put in.
        let previous = previous.and_then(|previous| previous.as_any().downcast_ref::<Self>());
        if let Some(previous) = previous {
            previous.container.remove();
        }
    }

    fn on_block_replaced(self: Arc<Self>, world: &Arc<World>, position: &BlockPos) {
        world.drop_items(position, self.container.remove_with_items());
        world.update_neighbour_for_output_signal(position, world.get_block(position));
    }

    fn changes(&self) -> Option<&BlockEntityChanges> {
        Some(&self.container.changes)
    }

    fn has_unsaved_changes(&self, saved: &NbtCompound) -> bool {
        self.is_dirty() || self.container.has_unsaved_work(saved)
    }

    fn set_removed(&self, _world: &World) {
        self.container.remove();
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// Whether a container stays when `old` turns into `new`: water in a cauldron or patina on copper
/// don't make it another block for players.
pub fn stays_on(old: &Block, new: &Block) -> bool {
    let is_cauldron = |block: &Block| block.has_tag(&tag::Block::MINECRAFT_CAULDRONS);
    let without_patina = |name: &'static str| {
        let name = name.strip_prefix("waxed_").unwrap_or(name);
        ["exposed_", "weathered_", "oxidized_"]
            .iter()
            .find_map(|patina| name.strip_prefix(patina))
            // Only `copper_block` loses the end of its name.
            .unwrap_or_else(|| name.strip_suffix("copper_block").map_or(name, |_| "copper"))
    };
    !new.has_block_entity()
        && (is_cauldron(old) && is_cauldron(new)
            || without_patina(old.name) == without_patina(new.name))
}

impl World {
    /// Whether a block can have a container of a plugin at all. Nearly no server has any.
    fn has_custom_containers(&self) -> bool {
        self.container_kinds.are_used() || self.has_saved_containers.load(Ordering::Relaxed)
    }

    /// Whether the block has a container of a plugin, also a missing one. For a caller already
    /// inside `read_chunk_sync` of the chunk holding `position`.
    pub(crate) fn has_custom_container_in(&self, chunk: &ChunkData, position: &BlockPos) -> bool {
        let live = self.has_custom_containers().then(|| {
            self.get_live_block_entity(position)
                .map(|entity| entity.as_any().is::<CustomContainerBlockEntity>())
        });
        live.flatten().unwrap_or_else(|| {
            chunk
                .pending_block_entities
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(position)
                .is_some_and(CustomContainerBlockEntity::is_saved_in)
        })
    }

    /// Call this before changing blocks of a chunk where nothing happened yet, so that
    /// [`Self::get_custom_container`] finds the saved ones.
    pub(crate) fn notice_saved_containers(&self, chunk: &ChunkData) {
        if !self.has_custom_containers()
            && chunk
                .pending_block_entities
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .values()
                .any(CustomContainerBlockEntity::is_saved_in)
        {
            self.has_saved_containers.store(true, Ordering::Relaxed);
        }
    }

    /// The container that a plugin put on a block.
    #[must_use]
    pub fn get_custom_container(&self, position: &BlockPos) -> Option<Arc<CustomContainer>> {
        if !self.has_custom_containers() {
            return None;
        }
        self.get_block_entity(position)?
            .as_any()
            .downcast_ref::<CustomContainerBlockEntity>()
            .map(|entity| entity.container.clone())
    }

    /// Puts a container of this kind on a block, or returns the one that is there already.
    ///
    /// # Errors
    /// The block can't have one.
    pub fn place_container(
        self: &Arc<Self>,
        position: BlockPos,
        kind: &str,
    ) -> Result<Arc<CustomContainer>, String> {
        let kind = self.container_kinds.find(kind);
        if kind.kind().is_none() {
            return Err(format!("there is no kind of container \"{}\"", kind.name));
        }
        let state = self
            .get_block_state_id_if_loaded(&position)
            .ok_or_else(|| format!("the chunk at {position} is not loaded"))?;
        let block = state.to_block();
        if state.to_state().is_air() {
            return Err(format!("there is no block at {position}"));
        }
        if block.has_block_entity() {
            return Err(format!("{} has a container of its own", block.name));
        }
        if let Some(container) = self.get_custom_container(&position) {
            return if container.kind_name() == &*kind.name {
                Ok(container)
            } else {
                Err(format!(
                    "the block at {position} has a container already: \"{}\"",
                    container.kind_name()
                ))
            };
        }
        let container = Arc::new(CustomContainer::new(&kind));
        self.add_block_entity(Arc::new(CustomContainerBlockEntity {
            position,
            container: container.clone(),
        }));
        // Somebody can have changed the block since.
        if self.get_block_state_id_if_loaded(&position) != Some(state) {
            self.remove_block_entity(&position);
            return Err(format!("the block at {position} changed just now"));
        }
        container.changes.mark_changed();
        self.tell_hoppers_near(&position);
        Ok(container)
    }

    /// Makes room for the saved container in `nbt`, when a command or a structure puts it on a
    /// block that has none.
    pub(crate) fn restore_container(
        &self,
        position: BlockPos,
        nbt: &NbtCompound,
    ) -> Option<Arc<dyn BlockEntity>> {
        let state = self.get_block_state_id_if_loaded(&position)?;
        if !CustomContainerBlockEntity::is_saved_in(nbt)
            || state.to_state().is_air()
            || state.to_block().has_block_entity()
        {
            return None;
        }
        self.tell_hoppers_near(&position);
        Some(Arc::new(CustomContainerBlockEntity::from_nbt(
            nbt, position,
        )))
    }

    /// Takes the container of a plugin off a block, which stays. Returns whether there was one.
    pub fn remove_custom_container(
        self: &Arc<Self>,
        position: &BlockPos,
        drops_items: bool,
    ) -> bool {
        let Some(container) = self.get_custom_container(position) else {
            return false;
        };
        let items = container.remove_with_items();
        self.remove_block_entity(position);
        if drops_items {
            self.drop_items(position, items);
        }
        self.update_neighbour_for_output_signal(position, self.get_block(position));
        true
    }

    /// Everything that was in a container falls out of it.
    fn drop_items(self: &Arc<Self>, position: &BlockPos, items: Vec<ItemStack>) {
        let [x, y, z] = [position.0.x, position.0.y, position.0.z].map(f64::from);
        for stack in items {
            self.scatter_stack(x, y, z, stack);
        }
    }

    /// Hoppers wait until something changes, and don't see that a block got a container.
    fn tell_hoppers_near(&self, position: &BlockPos) {
        for direction in BlockDirection::all() {
            self.count_block_entity_change(&position.offset(direction.to_offset()));
        }
    }

    /// Opens the container of a plugin on this block, if there is one that works.
    pub(crate) fn use_custom_container(
        self: &Arc<Self>,
        position: &BlockPos,
        player: &Arc<Player>,
    ) -> Option<BlockActionResult> {
        let container = self.get_custom_container(position)?;
        container.kind()?;
        let place = ContainerPlace {
            world: self.clone(),
            holder: ContainerHolder::Block(*position),
        };
        container.open(&place, player);
        Some(BlockActionResult::Success)
    }
}
