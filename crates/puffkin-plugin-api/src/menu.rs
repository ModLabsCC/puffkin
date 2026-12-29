//! Menus with buttons
//!
//! A [`Menu`] shows items in the rows of a chest, and a button runs a closure when a player clicks
//! it. Players cannot take the items or put their own in, except in the
//! [`free_slots`](Menu::free_slots)
//!
//! ```rust,ignore
//! Menu::new("Shop", 3)
//!     .border(Item::of("gray_stained_glass_pane").hide_tooltip())
//!     .button(13, Item::of("diamond_sword").name("<aqua>Sword"), async |click| {
//!         click.player.send_system_message("<green>Bought!".into(), false);
//!         click.menu.close().await;
//!     })
//!     .open(&player)
//!     .await;
//! ```
//!
//! # Slots
//!
//! Slots count from 0 in the top left corner to the right, nine in a row. A `Menu` belongs to the
//! one player it is opened for, so build another one for the next player
//!
//! # While it is open
//!
//! [`open`](Menu::open) returns a [`MenuView`], and every click carries one. It changes items and
//! turns pages without closing the menu or moving the cursor
//!
//! The server does not wait for the closure of a button, so it may take its time. Until it is done,
//! more clicks on the same button do nothing, so nobody buys something twice by clicking fast
//!
//! A menu is over when the player closes it, opens another one or leaves, or when the plugin
//! unloads. [`on_close`](Menu::on_close) runs in all of these cases
//!
//! # Bedrock
//!
//! Bedrock players get a list with the buttons in the order of their slots, each with the name of
//! its item and the first line of its lore. Items without a button and free slots are missing. The
//! list closes with every click and comes back when the closure is done, so changes show up then,
//! and every click is a [`ClickType::Left`]

use std::{
    collections::BTreeMap,
    mem,
    sync::{
        Arc, Mutex, Once,
        atomic::{AtomicBool, Ordering},
    },
};

use crate::{
    Event, EventType, Inventory, Item, ItemStack, Player, Screen, TextComponent, events,
    ext::uuid::UuidKey,
    forms::{FormResponse, SimpleFormBuilder},
    gui::Gui,
    registry::{LocalBoxFuture, lock},
};

pub use crate::common::ClickType;

const COLUMNS: u32 = 9;
const SCREENS: [Screen; 6] = [
    Screen::Generic9x1,
    Screen::Generic9x2,
    Screen::Generic9x3,
    Screen::Generic9x4,
    Screen::Generic9x5,
    Screen::Generic9x6,
];

/// A click on a button of a [`Menu`]
#[non_exhaustive]
pub struct MenuClick {
    /// Who clicked
    pub player: Player,
    /// How they clicked, always [`ClickType::Left`] on Bedrock
    pub kind: ClickType,
    /// The slot of the button
    pub slot: u32,
    /// The menu, to change or close it
    pub menu: MenuView,
}

trait OnClick: Send + Sync {
    fn run(&self, click: MenuClick) -> LocalBoxFuture<'_, ()>;
}

impl<F: AsyncFn(MenuClick) + Send + Sync> OnClick for F {
    fn run(&self, click: MenuClick) -> LocalBoxFuture<'_, ()> {
        Box::pin(self(click))
    }
}

trait OnClose: Send + Sync {
    fn run(&self, menu: MenuView) -> LocalBoxFuture<'_, ()>;
}

impl<F: AsyncFn(MenuView) + Send + Sync> OnClose for F {
    fn run(&self, menu: MenuView) -> LocalBoxFuture<'_, ()> {
        Box::pin(self(menu))
    }
}

struct Button {
    is_running: AtomicBool,
    on_click: Box<dyn OnClick>,
}

impl Button {
    async fn press(&self, click: MenuClick) {
        struct Running<'a>(&'a AtomicBool);
        impl Drop for Running<'_> {
            fn drop(&mut self) {
                self.0.store(false, Ordering::Relaxed);
            }
        }

        if !self.is_running.swap(true, Ordering::Relaxed) {
            let _running = Running(&self.is_running);
            self.on_click.run(click).await;
        }
    }
}

/// An item in a [`Menu`], which can be a button
///
/// An [`ItemStack`] and an [`Item`] turn into one that does nothing on a click
#[derive(Clone)]
pub struct MenuItem {
    item: Arc<ItemStack>,
    button: Option<Arc<Button>>,
}

impl MenuItem {
    /// An item that runs a closure when a player clicks it
    #[must_use]
    pub fn button(
        item: impl Into<ItemStack>,
        on_click: impl AsyncFn(MenuClick) + Send + Sync + 'static,
    ) -> Self {
        Self {
            item: Arc::new(item.into()),
            button: Some(Arc::new(Button {
                is_running: AtomicBool::new(false),
                on_click: Box::new(on_click),
            })),
        }
    }
}

impl From<ItemStack> for MenuItem {
    fn from(item: ItemStack) -> Self {
        Self {
            item: Arc::new(item),
            button: None,
        }
    }
}

impl From<Item> for MenuItem {
    fn from(item: Item) -> Self {
        item.build().into()
    }
}

/// What a click does
#[derive(Clone)]
enum Action {
    Run(Arc<Button>),
    TurnTo(usize),
}

type Shown<I> = (I, Option<Action>);

/// What a menu shows, over an item type so that tests need no server
struct Content<I> {
    size: u32,
    fill: Option<I>,
    border: Option<I>,
    items: BTreeMap<u32, Shown<I>>,
    free_slots: Vec<u32>,
    list_slots: Vec<u32>,
    list: Vec<Shown<I>>,
    previous: Option<(u32, I)>,
    next: Option<(u32, I)>,
    page: usize,
}

impl<I> Content<I> {
    const fn new(size: u32) -> Self {
        Self {
            size,
            fill: None,
            border: None,
            items: BTreeMap::new(),
            free_slots: Vec::new(),
            list_slots: Vec::new(),
            list: Vec::new(),
            previous: None,
            next: None,
            page: 0,
        }
    }
}

impl<I: Clone> Content<I> {
    fn page_count(&self) -> usize {
        self.list
            .len()
            .div_ceil(self.list_slots.len().max(1))
            .max(1)
    }

    const fn is_border(&self, slot: u32) -> bool {
        let column = slot % COLUMNS;
        slot < COLUMNS || slot + COLUMNS >= self.size || column == 0 || column == COLUMNS - 1
    }

    /// The first slot in use that the menu does not have
    fn missing_slot(&self) -> Option<u32> {
        let turning = self.previous.iter().chain(&self.next).map(|(slot, _)| slot);
        let mut slots = self.items.keys().chain(&self.list_slots).chain(turning);
        let is_missing = |slot: &&u32| **slot >= self.size;
        slots
            .find(is_missing)
            .or_else(|| self.free_slots.iter().find(is_missing))
            .copied()
    }

    /// The page after the button in this slot, if it turns a page
    fn turn(&self, slot: u32) -> Option<(&I, usize)> {
        let button = |button: &Option<(u32, I)>| button.as_ref().is_some_and(|(at, _)| *at == slot);
        if self.page > 0 && button(&self.previous) {
            Some((&self.previous.as_ref()?.1, self.page - 1))
        } else if self.page + 1 < self.page_count() && button(&self.next) {
            Some((&self.next.as_ref()?.1, self.page + 1))
        } else {
            None
        }
    }

    fn shown(&self, slot: u32) -> Option<Shown<I>> {
        if let Some((item, page)) = self.turn(slot) {
            return Some((item.clone(), Some(Action::TurnTo(page))));
        }
        if let Some(shown) = self.items.get(&slot) {
            return Some(shown.clone());
        }
        if let Some(position) = self.list_slots.iter().position(|at| *at == slot)
            && let Some(shown) = self.list.get(self.page * self.list_slots.len() + position)
        {
            return Some(shown.clone());
        }
        if self.free_slots.contains(&slot) {
            return None;
        }
        self.border
            .as_ref()
            .filter(|_| self.is_border(slot))
            .or(self.fill.as_ref())
            .map(|item| (item.clone(), None))
    }

    /// The slots that look different after a change, with their new items
    fn change(
        &mut self,
        is_same: impl Fn(&I, &I) -> bool,
        change: impl FnOnce(&mut Self),
    ) -> Vec<(u32, Option<I>)> {
        let items = |content: &Self| -> Vec<Option<I>> {
            (0..content.size)
                .map(|slot| content.shown(slot).map(|(item, _)| item))
                .collect()
        };
        let before = items(self);
        change(self);
        self.page = self.page.min(self.page_count() - 1);
        (0..)
            .zip(before.into_iter().zip(items(self)))
            .filter(|(_, (before, after))| match (before, after) {
                (Some(before), Some(after)) => !is_same(before, after),
                (None, None) => false,
                _ => true,
            })
            .map(|(slot, (_, after))| (slot, after))
            .collect()
    }
}

/// A menu to be opened, see the [module docs](self)
#[must_use = "a menu shows up once it is opened"]
pub struct Menu {
    title: TextComponent,
    content: Content<Arc<ItemStack>>,
    on_close: Option<Box<dyn OnClose>>,
}

impl Menu {
    /// A menu with 1 to 6 rows of nine slots
    pub fn new(title: impl Into<TextComponent>, rows: u32) -> Self {
        let rows = rows.clamp(1, SCREENS.len() as u32);
        Self {
            title: title.into(),
            content: Content::new(rows * COLUMNS),
            on_close: None,
        }
    }

    /// Shows an item in the outer slots where nothing else is
    pub fn border(mut self, item: impl Into<ItemStack>) -> Self {
        self.content.border = Some(Arc::new(item.into()));
        self
    }

    /// Shows an item in every slot where nothing else is
    pub fn fill(mut self, item: impl Into<ItemStack>) -> Self {
        self.content.fill = Some(Arc::new(item.into()));
        self
    }

    /// Shows an item or a [`MenuItem::button`]
    pub fn item(mut self, slot: u32, item: impl Into<MenuItem>) -> Self {
        self.content.items.insert(slot, item.into().into_shown());
        self
    }

    /// Shows an item that runs a closure when a player clicks it
    pub fn button(
        self,
        slot: u32,
        item: impl Into<ItemStack>,
        on_click: impl AsyncFn(MenuClick) + Send + Sync + 'static,
    ) -> Self {
        self.item(slot, MenuItem::button(item, on_click))
    }

    /// Spreads items over these slots, on as many pages as it takes
    ///
    /// [`previous_page`](Self::previous_page) and [`next_page`](Self::next_page) let the player
    /// turn them
    pub fn list<T: Into<MenuItem>>(
        mut self,
        slots: impl IntoIterator<Item = u32>,
        items: impl IntoIterator<Item = T>,
    ) -> Self {
        self.content.list_slots = slots.into_iter().collect();
        self.content.list = into_list(items);
        self
    }

    /// Shows a button to the page before, as long as there is one
    pub fn previous_page(mut self, slot: u32, item: impl Into<ItemStack>) -> Self {
        self.content.previous = Some((slot, Arc::new(item.into())));
        self
    }

    /// Shows a button to the page after, as long as there is one
    pub fn next_page(mut self, slot: u32, item: impl Into<ItemStack>) -> Self {
        self.content.next = Some((slot, Arc::new(item.into())));
        self
    }

    /// Lets the player take items out of these slots and put some in
    ///
    /// A button can look at them with [`MenuView::get_item`] or take them with
    /// [`MenuView::take_free_items`]. What is left when the menu closes goes back to the player
    /// before [`on_close`](Self::on_close) runs
    pub fn free_slots(mut self, slots: impl IntoIterator<Item = u32>) -> Self {
        self.content.free_slots = slots.into_iter().collect();
        self
    }

    /// Runs a closure once when the menu closes, whatever the reason
    pub fn on_close(mut self, on_close: impl AsyncFn(MenuView) + Send + Sync + 'static) -> Self {
        self.on_close = Some(Box::new(on_close));
        self
    }

    /// Shows the menu to a player in place of the one they have open
    pub async fn open(self, player: &Player) -> MenuView {
        listen();
        if let Some(slot) = self.content.missing_slot() {
            tracing::warn!(
                "A menu uses slot {slot}, but only has {}",
                self.content.size
            );
        }
        let view = if player.as_bedrock().is_some() {
            self.open_form(player).await
        } else {
            self.open_screen(player).await
        };
        // No event ends the menu of a player who left before
        if !player.as_entity().is_valid() {
            view.close().await;
        }
        view
    }

    async fn open_screen(self, player: &Player) -> MenuView {
        let screen = SCREENS[(self.content.size / COLUMNS - 1) as usize];
        let gui = Gui::new(screen, self.title);
        gui.set_allow_grab_items(false).await;
        gui.set_allow_put_items(false).await;
        if !self.content.free_slots.is_empty() {
            gui.set_free_slots(self.content.free_slots.clone()).await;
        }
        let items = (0..self.content.size)
            .filter_map(|slot| Some((slot, Some(self.content.shown(slot)?.0))))
            .collect();
        let id = gui.get_id().await;
        let screen = Target::Screen {
            id,
            inventory: gui.get_inventory().await,
        };
        let view = MenuView::new(player, screen, self.content, self.on_close);
        view.send(items).await;
        lock(&SCREEN_VIEWS).insert(id, view.clone());
        player.open_gui(gui).await;
        view
    }

    async fn open_form(self, player: &Player) -> MenuView {
        let form = Target::Form {
            title: self.title.to_json(),
            shown: Mutex::new(None),
        };
        let view = MenuView::new(player, form, self.content, self.on_close);
        let previous = lock(&FORM_VIEWS).insert(player.get_id().key(), view.clone());
        if let Some(previous) = previous {
            previous.end().await;
        }
        view.show_form().await;
        view
    }
}

impl MenuItem {
    fn into_shown(self) -> Shown<Arc<ItemStack>> {
        (self.item, self.button.map(Action::Run))
    }
}

fn into_list<T: Into<MenuItem>>(items: impl IntoIterator<Item = T>) -> Vec<Shown<Arc<ItemStack>>> {
    items
        .into_iter()
        .map(|item| item.into().into_shown())
        .collect()
}

/// A form with the buttons in the order the player sees
struct ShownForm {
    id: u32,
    buttons: Vec<(u32, Action)>,
}

enum Target {
    Screen {
        id: u64,
        inventory: Inventory,
    },
    Form {
        title: String,
        shown: Mutex<Option<ShownForm>>,
    },
}

struct View {
    player: Player,
    target: Target,
    content: Mutex<Content<Arc<ItemStack>>>,
    on_close: Mutex<Option<Box<dyn OnClose>>>,
    is_over: AtomicBool,
}

/// An open [`Menu`]
///
/// Cloning it is cheap. Once the menu is closed, its methods do nothing
#[derive(Clone)]
pub struct MenuView(Arc<View>);

impl MenuView {
    fn new(
        player: &Player,
        target: Target,
        content: Content<Arc<ItemStack>>,
        on_close: Option<Box<dyn OnClose>>,
    ) -> Self {
        Self(Arc::new(View {
            player: player.clone(),
            target,
            content: Mutex::new(content),
            on_close: Mutex::new(on_close),
            is_over: AtomicBool::new(false),
        }))
    }

    /// The player who has the menu open
    #[must_use]
    pub fn player(&self) -> &Player {
        &self.0.player
    }

    /// Whether the player still has the menu open
    #[must_use]
    pub fn is_open(&self) -> bool {
        !self.0.is_over.load(Ordering::Relaxed)
    }

    /// Shows an item or a [`MenuItem::button`] in place of the one in this slot
    pub async fn set_item(&self, slot: u32, item: impl Into<MenuItem>) {
        let shown = item.into().into_shown();
        self.change(|content| {
            content.items.insert(slot, shown);
        })
        .await;
    }

    /// Takes away the item that was set for this slot, so that the background or list shows again
    pub async fn remove_item(&self, slot: u32) {
        self.change(|content| {
            content.items.remove(&slot);
        })
        .await;
    }

    /// Replaces the items of the [`list`](Menu::list) and stays on the page if there still is one
    pub async fn set_list<T: Into<MenuItem>>(&self, items: impl IntoIterator<Item = T>) {
        let list = into_list(items);
        self.change(|content| content.list = list).await;
    }

    /// The number of the page, counted from 0
    #[must_use]
    pub fn page(&self) -> usize {
        lock(&self.0.content).page
    }

    /// How many pages the [`list`](Menu::list) takes, at least 1
    #[must_use]
    pub fn page_count(&self) -> usize {
        lock(&self.0.content).page_count()
    }

    /// Turns to a page, or to the last one if there are not that many
    pub async fn turn_to_page(&self, page: usize) {
        self.change(|content| content.page = page).await;
    }

    /// The item in a slot, which the player may have put there
    #[must_use]
    pub fn get_item(&self, slot: u32) -> Option<ItemStack> {
        match &self.0.target {
            Target::Screen { inventory, .. } => inventory.get_item(slot),
            Target::Form { .. } => None,
        }
    }

    /// Takes all items out of the [`free_slots`](Menu::free_slots)
    pub async fn take_free_items(&self) -> Vec<ItemStack> {
        let Target::Screen { inventory, .. } = &self.0.target else {
            return Vec::new();
        };
        let slots = lock(&self.0.content).free_slots.clone();
        let mut items = Vec::new();
        for slot in slots {
            items.extend(inventory.remove_item(slot).await);
        }
        items
    }

    /// Closes the menu
    pub async fn close(&self) {
        if !self.is_open() {
            return;
        }
        if matches!(self.0.target, Target::Screen { .. }) {
            self.0.player.close_inventory().await;
        }
        // The event does this as well, but does not arrive while the plugin unloads
        self.end().await;
    }

    async fn change(&self, change: impl FnOnce(&mut Content<Arc<ItemStack>>)) {
        let changed = lock(&self.0.content).change(Arc::ptr_eq, change);
        self.send(changed).await;
    }

    async fn send(&self, items: Vec<(u32, Option<Arc<ItemStack>>)>) {
        if let Target::Screen { inventory, .. } = &self.0.target
            && !items.is_empty()
        {
            let items = items
                .iter()
                .map(|(slot, item)| (*slot, item.as_deref()))
                .collect();
            inventory.set_items(items).await;
        }
    }

    async fn press(&self, slot: u32, action: Action, player: Player, kind: ClickType) {
        match action {
            Action::TurnTo(page) => self.turn_to_page(page).await,
            Action::Run(button) => {
                let click = MenuClick {
                    player,
                    kind,
                    slot,
                    menu: self.clone(),
                };
                button.press(click).await;
            }
        }
    }

    async fn show_form(&self) {
        let Target::Form { title, shown } = &self.0.target else {
            return;
        };
        let (Some(player), Ok(title)) =
            (self.0.player.as_bedrock(), TextComponent::from_json(title))
        else {
            return;
        };
        let items: Vec<_> = {
            let content = lock(&self.0.content);
            (0..content.size)
                .filter_map(|slot| {
                    let (item, action) = content.shown(slot)?;
                    Some((slot, item, action?))
                })
                .collect()
        };
        let mut form = SimpleFormBuilder::new(title, TextComponent::text(""));
        let mut buttons = Vec::with_capacity(items.len());
        for (slot, item, action) in items {
            let mut label = item.get_name().await;
            if let Some(line) = item.get_lore().await.into_iter().next() {
                label = label.add_text("\n").add_child(line);
            }
            form = form.button(label, None);
            buttons.push((slot, action));
        }
        if self.is_open() {
            let id = player.open_form(form.build()).await;
            *lock(shown) = Some(ShownForm { id, buttons });
        }
    }

    /// Forgets the menu, which the player no longer sees
    async fn end(&self) {
        if self.0.is_over.swap(true, Ordering::Relaxed) {
            return;
        }
        match &self.0.target {
            Target::Screen { id, .. } => {
                lock(&SCREEN_VIEWS).remove(id);
            }
            Target::Form { .. } => {
                let key = self.0.player.get_id().key();
                let mut views = lock(&FORM_VIEWS);
                if views
                    .get(&key)
                    .is_some_and(|view| Arc::ptr_eq(&view.0, &self.0))
                {
                    views.remove(&key);
                }
            }
        }
        let on_close = lock(&self.0.on_close).take();
        if let Some(on_close) = on_close {
            on_close.run(self.clone()).await;
        }
        // The buttons may hold on to this view
        let content = mem::replace(&mut *lock(&self.0.content), Content::new(0));
        drop(content);
    }
}

/// The open menus by the ID the server gave them
static SCREEN_VIEWS: Mutex<BTreeMap<u64, MenuView>> = Mutex::new(BTreeMap::new());
/// The menus of Bedrock players, who have one at a time
static FORM_VIEWS: Mutex<BTreeMap<UuidKey, MenuView>> = Mutex::new(BTreeMap::new());

/// Closes the menus that are still open when the plugin unloads
pub(crate) async fn close_all() {
    let screens = mem::take(&mut *lock(&SCREEN_VIEWS));
    let forms = mem::take(&mut *lock(&FORM_VIEWS));
    for view in screens.into_values().chain(forms.into_values()) {
        view.close().await;
    }
}

fn listen() {
    static LISTENING: Once = Once::new();
    LISTENING.call_once(|| {
        events::listen_raw(EventType::InventoryClick, false, clicked);
        events::listen_raw(EventType::InventoryClose, false, closed);
        events::listen_raw(EventType::BedrockFormResponse, false, answered);
        events::listen_raw(EventType::PlayerLeave, false, left);
    });
}

fn clicked_view(event: &Event) -> Option<MenuView> {
    let id = event.menu()?;
    lock(&SCREEN_VIEWS).get(&id).cloned()
}

async fn clicked(event: &Event) {
    let Some(view) = clicked_view(event) else {
        return;
    };
    let Ok(click) = event.get_inventory_click() else {
        return;
    };
    // The clicks that make up a double click have arrived on their own
    if event.is_drag_step() || click.click_type == ClickType::DoubleClick {
        return;
    }
    let Ok(slot) = u32::try_from(click.slot) else {
        return;
    };
    let shown = lock(&view.0.content).shown(slot);
    if let Some((_, Some(action))) = shown {
        view.press(slot, action, click.player, click.click_type)
            .await;
    }
}

async fn closed(event: &Event) {
    if let Some(view) = clicked_view(event) {
        view.end().await;
    }
}

async fn answered(event: &Event) {
    let Ok(answer) = event.get_bedrock_form_response() else {
        return;
    };
    let key = answer.player.get_id().key();
    let Some(view) = lock(&FORM_VIEWS).get(&key).cloned() else {
        return;
    };
    let Target::Form { shown, .. } = &view.0.target else {
        return;
    };
    let Some(form) = lock(shown).take_if(|form| form.id == answer.form_id) else {
        return;
    };
    let pressed = match FormResponse::parse(answer.response_data) {
        FormResponse::Simple(index) => form.buttons.into_iter().nth(index as usize),
        _ => None,
    };
    if let Some((slot, action)) = pressed {
        view.press(slot, action, answer.player, ClickType::Left)
            .await;
        view.show_form().await;
    } else {
        view.end().await;
    }
}

async fn left(event: &Event) {
    let Ok(leave) = event.get_player_leave() else {
        return;
    };
    let player = leave.player.get_id();
    let form = lock(&FORM_VIEWS).get(&player.key()).cloned();
    let screens = lock(&SCREEN_VIEWS).clone();
    for view in screens.into_values().chain(form) {
        if view.0.player.get_id() == player {
            view.end().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, Content};

    fn content(entries: usize) -> Content<String> {
        let mut content = Content::new(27);
        content.fill = Some("fill".into());
        content.border = Some("border".into());
        content.items.insert(18, ("info".into(), None));
        content.free_slots = vec![15, 0];
        content.list_slots = vec![10, 12];
        content.list = (0..entries)
            .map(|entry| (entry.to_string(), None))
            .collect();
        content.previous = Some((18, "previous".into()));
        content.next = Some((26, "next".into()));
        content
    }

    fn item(content: &Content<String>, slot: u32) -> String {
        content.shown(slot).unwrap_or_default().0
    }

    fn turn_to(content: &mut Content<String>, page: usize) -> Vec<(u32, Option<String>)> {
        content.change(String::eq, |content| content.page = page)
    }

    #[test]
    fn the_background_only_shows_where_nothing_else_is() {
        let content = content(1);
        for (slot, expected) in [
            (8, "border"),
            (9, "border"),
            (17, "border"),
            (22, "border"),
            (10, "0"),
            (11, "fill"),
            (12, "fill"),
            (18, "info"),
            // Players put their items here
            (0, ""),
            (15, ""),
        ] {
            assert_eq!(item(&content, slot), expected, "slot {slot}");
        }
    }

    #[test]
    fn turning_a_page_sends_the_slots_that_change() {
        let mut content = content(5);
        assert_eq!(content.page_count(), 3);
        assert_eq!(item(&content, 18), "info");
        assert!(matches!(
            content.shown(26),
            Some((_, Some(Action::TurnTo(1))))
        ));

        assert_eq!(
            turn_to(&mut content, 1),
            [
                (10, Some("2".into())),
                (12, Some("3".into())),
                (18, Some("previous".into())),
            ]
        );
        assert!(matches!(
            content.shown(18),
            Some((_, Some(Action::TurnTo(0))))
        ));

        // The last page is not full and has none after it
        assert_eq!(
            turn_to(&mut content, 9),
            [
                (10, Some("4".into())),
                (12, Some("fill".into())),
                (26, Some("border".into())),
            ]
        );
        assert_eq!(content.page, 2);
        assert!(turn_to(&mut content, 2).is_empty());
    }

    #[test]
    fn a_shorter_list_goes_back_to_its_last_page() {
        let mut content = content(5);
        turn_to(&mut content, 2);
        content.change(String::eq, |content| content.list.clear());
        assert_eq!((content.page, content.page_count()), (0, 1));
        assert_eq!(item(&content, 10), "fill");
        assert_eq!(item(&content, 26), "border");
    }
}
