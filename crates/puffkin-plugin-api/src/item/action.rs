use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, Once, OnceLock},
    time::{Duration, Instant},
};

use crate::{
    Context, Event, EventType, ItemStack, PersistentDataHolder, Player,
    common::{BlockPos, ClickType},
    events,
    ext::uuid::UuidKey,
    host::event::InteractAction,
    registry::{LocalBoxFuture, lock},
    runtime, scheduler,
};

/// Where an item keeps the name of its action, below the name of the plugin
pub(super) const ACTION: &str = "action";

/// A right-click on a block arrives as a use of the block and one of the item right after it
const SAME_CLICK: Duration = Duration::from_millis(100);

/// A player who right-clicked with an item that has an [`action`](super::Item::action)
#[non_exhaustive]
pub struct ItemUse {
    /// Who used it
    pub player: Player,
    /// The item in their hand
    pub item: ItemStack,
    /// The block they looked at, if it was within reach
    pub block: Option<BlockPos>,
}

/// A click in an inventory on an item that has an [`action`](super::Item::action)
#[non_exhaustive]
pub struct ItemClick {
    /// Who clicked
    pub player: Player,
    /// The item they clicked
    pub item: ItemStack,
    /// How they clicked
    pub kind: ClickType,
}

type Action<T> = Arc<dyn Fn(T) -> LocalBoxFuture<'static, ()> + Send + Sync>;

struct Actions<T> {
    by_name: Mutex<BTreeMap<String, Action<T>>>,
    listening: Once,
}

impl<T: 'static> Actions<T> {
    const fn new() -> Self {
        Self {
            by_name: Mutex::new(BTreeMap::new()),
            listening: Once::new(),
        }
    }

    fn insert(&self, name: &str, action: impl AsyncFn(T) + Send + Sync + 'static) {
        let action = Arc::new(action);
        let action: Action<T> = Arc::new(move |value| {
            let action = Arc::clone(&action);
            Box::pin(async move { action(value).await })
        });
        lock(&self.by_name).insert(name.to_owned(), action);
    }

    async fn of(&self, item: &ItemStack) -> Option<Action<T>> {
        let name = item.get_string(plugin_name(), ACTION).await?;
        lock(&self.by_name).get(&name).cloned()
    }
}

static USES: Actions<ItemUse> = Actions::new();
static CLICKS: Actions<ItemClick> = Actions::new();

pub(super) fn plugin_name() -> &'static str {
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(|| runtime::metadata().name)
}

impl Context {
    /// Runs a closure when a player right-clicks with an item that has this
    /// [`action`](super::Item::action) in their hand
    ///
    /// The item does not do what it does otherwise, such as placing a block. The server does not
    /// wait for the closure. It takes the place of an earlier one for the same name
    pub fn on_item_use(&self, name: &str, action: impl AsyncFn(ItemUse) + Send + Sync + 'static) {
        USES.insert(name, action);
        USES.listening
            .call_once(|| events::listen_raw(EventType::PlayerInteract, true, used));
    }

    /// Runs a closure when a player clicks an item that has this [`action`](super::Item::action)
    /// in an inventory
    ///
    /// The item stays where it is, so players cannot move it any more. The server does not wait for
    /// the closure. It takes the place of an earlier one for the same name
    pub fn on_item_click(
        &self,
        name: &str,
        action: impl AsyncFn(ItemClick) + Send + Sync + 'static,
    ) {
        CLICKS.insert(name, action);
        CLICKS
            .listening
            .call_once(|| events::listen_raw(EventType::InventoryClick, true, clicked));
    }
}

async fn used(event: &Event) {
    let Ok(mut interact) = event.get_player_interact() else {
        return;
    };
    if !matches!(
        interact.action,
        InteractAction::RightClickAir | InteractAction::RightClickBlock
    ) {
        return;
    }
    let inventory = interact.player.get_inventory();
    let Some(item) = inventory.get_item_in_hand(interact.hand) else {
        return;
    };
    let Some(action) = USES.of(&item).await else {
        return;
    };
    let player = interact.player.clone();
    let block = interact.clicked_pos;
    interact.cancelled = true;
    let _ = event.set_player_interact(interact);
    if is_new_click(&player) {
        scheduler::spawn(action(ItemUse {
            player,
            item,
            block,
        }));
    }
}

fn is_new_click(player: &Player) -> bool {
    static LAST: Mutex<BTreeMap<UuidKey, Instant>> = Mutex::new(BTreeMap::new());
    let mut last = lock(&LAST);
    last.retain(|_, click| click.elapsed() < SAME_CLICK);
    last.insert(player.get_id().key(), Instant::now()).is_none()
}

async fn clicked(event: &Event) {
    let Ok(mut click) = event.get_inventory_click() else {
        return;
    };
    let Some(item) = click.clicked_item.take() else {
        return;
    };
    let Some(action) = CLICKS.of(&item).await else {
        return;
    };
    let player = click.player.clone();
    let kind = click.click_type;
    click.cancelled = true;
    let _ = event.set_inventory_click(click);
    // The clicks that make up a double click have arrived on their own
    if kind != ClickType::DoubleClick {
        scheduler::spawn(action(ItemClick { player, item, kind }));
    }
}
