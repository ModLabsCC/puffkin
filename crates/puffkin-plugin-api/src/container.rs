//! Containers of your own, such as a crucible that melts two metals into a third one.
//!
//! ```rust,ignore
//! // In `on_load`
//! ContainerKind::new("example:crucible", "Crucible", Screen::Furnace)
//!     .slot(0, ContainerSlot::input())
//!     .slot(1, ContainerSlot::input().insert(Sides::around()))
//!     .slot(2, ContainerSlot::output())
//!     .recipe(
//!         ContainerRecipe::new("bronze", 200)
//!             .input(RecipeInput::new("copper_ingot").with_count(3))
//!             .input("iron_ingot")
//!             .output(Item::of("gold_ingot").name("Bronze").count(4)),
//!     )
//!     .works_while(async |crucible| is_hot_below(&crucible))
//!     .register()
//!     .await?;
//!
//! // Once somebody builds one
//! container::place(&world, pos, "example:crucible")?;
//! ```
//!
//! The server does the rest. A click on the block opens the container, everybody who looks into it
//! sees the same, and hoppers, droppers and comparators work with it. It counts the recipes itself, so
//! a thousand of them don't call the plugin on every tick.
//!
//! # Blocks
//!
//! A container belongs to any block that has none of its own, such as a cauldron or a barrier with a
//! display around it. It stays until the block becomes another one, and then its items fall out.
//! Pistons can't move the block.
//!
//! What is in it is saved with the world. So [`place`] is only needed once, but the kind has to be
//! registered on every start. While the plugin is missing, nobody can open its containers, and nothing
//! goes in or out.
//!
//! # Entities
//!
//! [`place_on`] puts a container on an entity, such as a mob, an armor stand or an interaction entity in
//! front of a display. A click opens it, and a sneaking player uses the entity itself. It goes where the
//! entity goes and is saved with it. When the entity dies or is removed, the items fall out. Hoppers find
//! it like a chest minecart, but comparators only read it on a minecart above a detector rail.
//!
//! # Screens
//!
//! Players only have the screens of the game, and these can be used:
//!
//! | Screen | Slots |
//! | :----- | :---- |
//! | `Generic9x1` to `Generic9x6` | 9 to 54 |
//! | `Generic3x3`, `Hopper`, `ShulkerBox` | 9, 5 and 27 |
//! | `Furnace`, `BlastFurnace`, `Smoker` | 0 above and 1 below the flame, 2 for the result |
//! | `BrewingStand` | 0 to 2 for the bottles, 3 above them and 4 for the blaze powder |
//! | `Crafting` | 0 for the result, 1 to 9 for the grid |
//!
//! The arrow of a furnace and the bubbles of a brewing stand show how far a recipe is, and the flame how
//! much fuel is left.
//!
//! # Without recipes
//!
//! A machine that does something of its own has no recipes and [asks for ticks](ContainerKind::every).
//! It changes what is in the slots and shows how far it is with
//! [`set_work`](PlacedContainer::set_work).

use std::{collections::HashMap, sync::Mutex};

pub use crate::host::containers::{
    ContainerChange, ContainerChanges, ContainerInput, ContainerOutput, ContainerRecipe,
    ContainerSlot, ContainerWork, PlacedContainer, SlotRole,
};

use crate::{
    Entity, Event, Ingredient, ItemStack, PersistentDataHolder, Player, RecipeInput, Result,
    Screen, Sides, TextComponent, World,
    common::{BlockPos, NbtTree},
    events,
    host::containers::{self as host, ContainerAction, ContainerEvents},
    registry::{LocalBoxFuture, lock},
};

const MAX_COUNT: u8 = 99;

/// The event handlers of the registered kinds
static HANDLERS: Mutex<Option<HashMap<String, u32>>> = Mutex::new(None);

impl ContainerSlot {
    const fn with_role(role: SlotRole, insert: Sides, extract: Sides) -> Self {
        Self {
            role,
            items: None,
            max_count: MAX_COUNT,
            insert,
            extract,
        }
    }

    /// Recipes leave it alone, and hoppers use it from every side.
    #[must_use]
    pub fn storage() -> Self {
        let sides = Sides::around() | Sides::TOP | Sides::BOTTOM;
        Self::with_role(SlotRole::Storage, sides, sides)
    }

    /// For what recipes take. Hoppers fill it from above.
    #[must_use]
    pub fn input() -> Self {
        Self::with_role(SlotRole::Input, Sides::TOP, Sides::empty())
    }

    /// For what burns. Hoppers fill it from the sides.
    ///
    /// With such a slot, recipes only go on while something burns. Without one they need no fuel.
    #[must_use]
    pub fn fuel() -> Self {
        Self::with_role(SlotRole::Fuel, Sides::around(), Sides::empty())
    }

    /// For what recipes make. Players can only take from it, and so do hoppers below.
    #[must_use]
    pub fn output() -> Self {
        Self::with_role(SlotRole::Output, Sides::empty(), Sides::BOTTOM)
    }

    /// Only these items such as `minecraft:coal`, and those with these tags such as
    /// `#minecraft:coals`.
    #[must_use]
    pub fn only<I: Into<String>>(mut self, items: impl IntoIterator<Item = I>) -> Self {
        self.items = Some(items.into_iter().map(Into::into).collect());
        self
    }

    /// How many items fit, from 1 to 99. More than a stack of the item never fits.
    #[must_use]
    pub const fn max(mut self, count: u8) -> Self {
        self.max_count = count;
        self
    }

    /// The sides where hoppers put something in.
    #[must_use]
    pub const fn insert(mut self, sides: Sides) -> Self {
        self.insert = sides;
        self
    }

    /// The sides where hoppers take something out.
    #[must_use]
    pub const fn extract(mut self, sides: Sides) -> Self {
        self.extract = sides;
        self
    }
}

impl ContainerRecipe {
    /// A recipe that takes this many ticks. No other one of the container has the same ID.
    pub fn new(id: impl Into<String>, ticks: u32) -> Self {
        Self {
            id: id.into(),
            inputs: Vec::new(),
            outputs: Vec::new(),
            time: ticks,
        }
    }

    /// Takes something from any of the input slots, or from several of them.
    ///
    /// Nothing stays behind of it. For a bucket that is empty afterwards, add an output.
    #[must_use]
    pub fn input(self, input: impl Into<RecipeInput>) -> Self {
        self.with_input(None, input.into())
    }

    /// Takes something from this slot.
    #[must_use]
    pub fn input_from(self, slot: u32, input: impl Into<RecipeInput>) -> Self {
        self.with_input(Some(slot), input.into())
    }

    fn with_input(mut self, slot: Option<u32>, input: RecipeInput) -> Self {
        self.inputs.push(ContainerInput { input, slot });
        self
    }

    /// Puts something into any of the output slots. The recipe waits until everything has room.
    #[must_use]
    pub fn output(self, item: impl Into<ItemStack>) -> Self {
        self.with_output(None, item.into())
    }

    /// Puts something into this slot.
    #[must_use]
    pub fn output_to(self, slot: u32, item: impl Into<ItemStack>) -> Self {
        self.with_output(Some(slot), item.into())
    }

    fn with_output(mut self, slot: Option<u32>, item: ItemStack) -> Self {
        self.outputs.push(ContainerOutput { item, slot });
        self
    }
}

impl ContainerOutput {
    /// Something for any of the output slots.
    pub fn new(item: impl Into<ItemStack>) -> Self {
        Self {
            item: item.into(),
            slot: None,
        }
    }
}

/// A recipe that is about to begin.
#[non_exhaustive]
pub struct RecipeStart<'a> {
    /// The ID of the recipe.
    pub recipe: String,
    /// How long it takes, in ticks.
    pub time: u32,
    event: &'a Event,
}

impl RecipeStart<'_> {
    /// Changes how long it takes this time.
    pub fn set_time(&self, ticks: u32) {
        // Only fails outside of the handler, where nobody can have this.
        let _ = self.event.set_recipe_time(ticks);
    }

    /// Lets it wait. The server asks again after a second.
    pub fn cancel(&self) {
        let _ = self.event.stop_recipe();
    }
}

/// A recipe that is ready. Its inputs are still there.
#[non_exhaustive]
pub struct RecipeDone<'a> {
    /// The ID of the recipe.
    pub recipe: String,
    /// What comes out of it.
    pub outputs: Vec<ContainerOutput>,
    event: &'a Event,
}

impl RecipeDone<'_> {
    /// Lets something else come out this time, or nothing at all if it is empty.
    ///
    /// # Errors
    /// The container has no slots for it.
    pub fn set_outputs(&self, outputs: impl IntoIterator<Item = ContainerOutput>) -> Result<()> {
        self.event
            .set_recipe_outputs(outputs.into_iter().collect::<Vec<_>>())
    }

    /// Makes nothing of the inputs, which stay, and starts again.
    pub fn cancel(&self) {
        let _ = self.event.stop_recipe();
    }
}

trait Handler: Send + Sync {
    fn run<'a>(
        &'a self,
        event: &'a Event,
        container: PlacedContainer,
        action: ContainerAction,
    ) -> LocalBoxFuture<'a, ()>;
}

impl<F: AsyncFn(&Event, PlacedContainer, ContainerAction) + Send + Sync> Handler for F {
    fn run<'a>(
        &'a self,
        event: &'a Event,
        container: PlacedContainer,
        action: ContainerAction,
    ) -> LocalBoxFuture<'a, ()> {
        Box::pin(self(event, container, action))
    }
}

/// What all containers of a kind have in common, see the [module docs](self).
#[must_use = "nothing happens before it is registered"]
pub struct ContainerKind {
    name: String,
    title: TextComponent,
    screen: Screen,
    slots: Vec<(u32, ContainerSlot)>,
    recipes: Vec<ContainerRecipe>,
    fuels: Vec<(Ingredient, u32)>,
    handlers: Vec<(ContainerEvents, Box<dyn Handler>)>,
    ticks: u32,
}

impl ContainerKind {
    /// The name is like `example:crucible`. It is saved with every container, so it has to stay the
    /// same.
    pub fn new(name: impl Into<String>, title: impl Into<TextComponent>, screen: Screen) -> Self {
        Self {
            name: name.into(),
            title: title.into(),
            screen,
            slots: Vec::new(),
            recipes: Vec::new(),
            fuels: Vec::new(),
            handlers: Vec::new(),
            ticks: 1,
        }
    }

    /// Says what a slot is for. Nobody can put something into the ones that are left out.
    pub fn slot(mut self, slot: u32, options: ContainerSlot) -> Self {
        self.slots.push((slot, options));
        self
    }

    /// Says what several slots are for, such as `0..9`.
    pub fn slots(mut self, slots: impl IntoIterator<Item = u32>, options: &ContainerSlot) -> Self {
        let slots = slots.into_iter().map(|slot| (slot, options.clone()));
        self.slots.extend(slots);
        self
    }

    /// Adds a recipe. The first one whose inputs are there is made.
    pub fn recipe(mut self, recipe: ContainerRecipe) -> Self {
        self.recipes.push(recipe);
        self
    }

    /// Lets something burn for that many ticks. Then nothing else burns, also not coal.
    pub fn fuel(mut self, items: impl Into<Ingredient>, ticks: u32) -> Self {
        self.fuels.push((items.into(), ticks));
        self
    }

    /// Asks before a recipe begins and once a second while it is made. As long as the answer is no, the
    /// arrow goes back.
    pub fn works_while(
        self,
        may_work: impl AsyncFn(PlacedContainer) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.on(ContainerEvents::CHECK, async move |event, container, _| {
            if !may_work(container).await {
                let _ = event.stop_recipe();
            }
        })
    }

    /// Runs when a recipe begins, and can change how long it takes.
    pub fn on_start(
        self,
        handler: impl AsyncFn(PlacedContainer, RecipeStart<'_>) + Send + Sync + 'static,
    ) -> Self {
        self.on(
            ContainerEvents::START,
            async move |event, container, action| {
                if let ContainerAction::Start(host::ContainerStart { recipe, time }) = action {
                    let start = RecipeStart {
                        recipe,
                        time,
                        event,
                    };
                    handler(container, start).await;
                }
            },
        )
    }

    /// Runs when a recipe is ready, and can change what comes out.
    pub fn on_done(
        self,
        handler: impl AsyncFn(PlacedContainer, RecipeDone<'_>) + Send + Sync + 'static,
    ) -> Self {
        self.on(
            ContainerEvents::DONE,
            async move |event, container, action| {
                if let ContainerAction::Done(host::ContainerResult { recipe, outputs }) = action {
                    let done = RecipeDone {
                        recipe,
                        outputs,
                        event,
                    };
                    handler(container, done).await;
                }
            },
        )
    }

    /// Runs after a player, a hopper or a plugin has put something in or taken it out.
    pub fn on_change(
        self,
        handler: impl AsyncFn(PlacedContainer, ContainerChanges) + Send + Sync + 'static,
    ) -> Self {
        self.on(
            ContainerEvents::CHANGED,
            async move |_, container, action| {
                if let ContainerAction::Changed(changes) = action {
                    handler(container, changes).await;
                }
            },
        )
    }

    /// Runs when a player has opened it.
    pub fn on_open(
        self,
        handler: impl AsyncFn(PlacedContainer, Player) + Send + Sync + 'static,
    ) -> Self {
        self.on(
            ContainerEvents::OPENED,
            async move |_, container, action| {
                if let ContainerAction::Opened(player) = action {
                    handler(container, player).await;
                }
            },
        )
    }

    /// Runs when a player has closed it.
    pub fn on_close(
        self,
        handler: impl AsyncFn(PlacedContainer, Player) + Send + Sync + 'static,
    ) -> Self {
        self.on(
            ContainerEvents::CLOSED,
            async move |_, container, action| {
                if let ContainerAction::Closed(player) = action {
                    handler(container, player).await;
                }
            },
        )
    }

    /// Runs for each container every so many ticks, while its chunk is loaded.
    ///
    /// The server waits for it, so ask for as few ticks as possible.
    pub fn every(
        mut self,
        ticks: u32,
        handler: impl AsyncFn(PlacedContainer) + Send + Sync + 'static,
    ) -> Self {
        self.ticks = ticks;
        self.on(ContainerEvents::TICK, async move |_, container, _| {
            handler(container).await;
        })
    }

    fn on(
        mut self,
        event: ContainerEvents,
        handler: impl AsyncFn(&Event, PlacedContainer, ContainerAction) + Send + Sync + 'static,
    ) -> Self {
        self.handlers.retain(|(other, _)| *other != event);
        self.handlers.push((event, Box::new(handler)));
        self
    }

    /// Declares the kind until the plugin stops. Its containers in the world work from now on.
    ///
    /// Once more with the same name changes it, also for the containers that are there.
    ///
    /// # Errors
    /// It can't work like this, for example because an item does not exist, or another plugin has a
    /// kind with this name.
    pub async fn register(self) -> Result<()> {
        let kind = host::ContainerKind::new(&self.name, self.title, self.screen);
        for (slot, options) in &self.slots {
            kind.add_slot(*slot, options);
        }
        for (items, ticks) in self.fuels {
            kind.add_fuel(&items.into(), ticks);
        }
        for recipe in self.recipes {
            kind.add_recipe(recipe).await?;
        }
        let handler = (!self.handlers.is_empty()).then(|| {
            let wanted = self.handlers.iter().map(|(event, _)| *event);
            let wanted = wanted.fold(ContainerEvents::empty(), |all, event| all | event);
            let handler = register_handler(self.handlers);
            kind.set_handler(handler, wanted, self.ticks);
            handler
        });
        if let Err(error) = host::register_kind(kind) {
            if let Some(handler) = handler {
                events::unregister_event_handler(handler);
            }
            return Err(error);
        }
        remember_handler(self.name, handler);
        Ok(())
    }
}

fn register_handler(handlers: Vec<(ContainerEvents, Box<dyn Handler>)>) -> u32 {
    events::register_raw(async move |event| {
        let Ok(details) = event.container_event() else {
            return;
        };
        let wanted = kind_of(&details.action);
        let handler = handlers.iter().find(|(event, _)| *event == wanted);
        if let Some((_, handler)) = handler {
            handler.run(event, details.container, details.action).await;
        }
    })
}

const fn kind_of(action: &ContainerAction) -> ContainerEvents {
    match action {
        ContainerAction::Check => ContainerEvents::CHECK,
        ContainerAction::Start(_) => ContainerEvents::START,
        ContainerAction::Done(_) => ContainerEvents::DONE,
        ContainerAction::Changed(_) => ContainerEvents::CHANGED,
        ContainerAction::Opened(_) => ContainerEvents::OPENED,
        ContainerAction::Closed(_) => ContainerEvents::CLOSED,
        ContainerAction::Tick => ContainerEvents::TICK,
    }
}

/// Forgets the handler that the kind had before
fn remember_handler(name: String, handler: Option<u32>) {
    let mut handlers = lock(&HANDLERS);
    let handlers = handlers.get_or_insert_default();
    let previous = match handler {
        Some(handler) => handlers.insert(name, handler),
        None => handlers.remove(&name),
    };
    if let Some(previous) = previous {
        events::unregister_event_handler(previous);
    }
}

/// Takes a kind of this plugin back, so that its containers stay as if the plugin was missing.
pub fn unregister(name: &str) {
    host::unregister_kind(name);
    remember_handler(name.to_owned(), None);
}

/// Puts a container on a block, or returns the one that is there if it is of the same kind.
///
/// # Errors
/// There is no such kind, the block is air or already has a container or other data of its own, such as
/// a barrel, or its chunk is not loaded.
pub fn place(world: &World, position: BlockPos, kind: &str) -> Result<PlacedContainer> {
    host::place_container(world, position, kind)
}

/// The container that a plugin put on a block.
#[must_use]
pub fn get(world: &World, position: BlockPos) -> Option<PlacedContainer> {
    host::get_container(world, position)
}

/// Puts a container on an entity, or returns the one that is there if it is of the same kind.
///
/// A click on the entity opens it. A sneaking player uses the entity itself.
///
/// # Errors
/// There is no such kind, or the entity is a player, has a container of its own, such as a chest
/// minecart, or is gone.
pub fn place_on(entity: &Entity, kind: &str) -> Result<PlacedContainer> {
    host::place_container_on_entity(entity, kind)
}

/// The container that a plugin put on an entity.
#[must_use]
pub fn get_on(entity: &Entity) -> Option<PlacedContainer> {
    host::get_entity_container(entity)
}

impl PersistentDataHolder for PlacedContainer {
    async fn set_custom_data(&self, namespace: &str, key: &str, value: &NbtTree) {
        self.set_custom_data(namespace, key, value);
    }

    async fn get_custom_data(&self, namespace: &str, key: &str) -> Option<NbtTree> {
        self.get_custom_data(namespace, key)
    }

    async fn remove_custom_data(&self, namespace: &str, key: &str) {
        self.remove_custom_data(namespace, key);
    }

    async fn has_custom_data(&self, namespace: &str, key: &str) -> bool {
        self.has_custom_data(namespace, key)
    }
}
