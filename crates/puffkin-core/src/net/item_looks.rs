//! How plugins make items look to a player.
//!
//! The server only knows the items as they are. The task that writes a client's packets asks the
//! plugins for each kind of item once, and changes it on the way to the client.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use puffkin_data::{item_look::ItemLook, item_stack::ItemStack};
use puffkin_inventory::screen_handler::ScreenHandlerBehaviour;
use puffkin_protocol::{
    codec::item_stack_seralizer::ItemStackSerializer,
    java::client::play::CMerchantOffers,
    ser::{NetworkReadExt, NetworkWriteExt},
};

use crate::{entity::player::Player, server::Server};

/// How many kinds of items to remember for a player.
const MAX_KINDS: usize = 4096;

/// An item as the network has it, however many there are.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct Kind {
    item: Box<[u8]>,
    /// Buttons in the menus of plugins look like other items only to plugins that want that.
    is_button: bool,
}

impl Kind {
    /// From an encoded stack. None if that is empty.
    pub fn read(stack: &[u8], is_button: bool) -> Option<Self> {
        let item = without_count(stack)?;
        let item = item.into();
        Some(Self { item, is_button })
    }

    pub fn of(stack: &ItemStack, is_button: bool) -> Option<Self> {
        Self::read(&encode(stack)?, is_button)
    }
}

/// The items that plugins still have to be asked for.
pub(super) type Unknown = Vec<(Kind, ItemStack)>;

fn encode(stack: &ItemStack) -> Option<Vec<u8>> {
    let mut encoded = Vec::new();
    let stack = ItemStackSerializer::from(stack.clone());
    stack.write(&mut encoded).ok()?;
    Some(encoded)
}

fn without_count(mut stack: &[u8]) -> Option<&[u8]> {
    let count = stack.get_var_int().ok()?.0;
    (count > 0).then_some(stack)
}

/// An item as a client sees it.
pub(super) struct Dressed {
    pub stack: ItemStack,
    encoded: Box<[u8]>,
}

struct Answer {
    /// The [`Seen::round`] in which the plugins gave it.
    round: u32,
    /// None if they left the item as it is.
    dressed: Option<Arc<Dressed>>,
}

/// The slots of an open menu of a plugin.
struct Menu {
    slots: usize,
    /// Players may put items of their own into these.
    free_slots: Vec<usize>,
}

/// Recipes that show a player what they make. There are so many that they only look like other
/// items once the player opens the screen with them.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Recipes {
    Book,
    Stonecutter,
}

/// What a player sees instead of the items that the server has.
pub struct ItemLooks(Mutex<Seen>);

#[derive(Default)]
struct Seen {
    /// Counts up when the plugins have to be asked again. The client still shows the older
    /// answers for a moment.
    round: u32,
    /// The [changes](crate::plugin::PluginManager::item_look_changes) that led to this round.
    changes: u32,
    is_outdated: bool,
    answers: HashMap<Kind, Answer>,
    /// The items with values instead of their placeholders, by what they were before.
    filled: HashMap<Box<[u8]>, Arc<ItemStack>>,
    /// By the number of their window.
    menus: HashMap<i32, Menu>,
    /// The last trade that the client got.
    trade: Option<CMerchantOffers>,
    /// The round in which the client got these recipes with their looks.
    book: Option<u32>,
    stonecutter: Option<u32>,
    /// The kinds of recipe books that the player keeps open, one bit for each.
    open_books: u32,
}

impl Seen {
    const fn ask_again(&mut self) {
        self.round = self.round.wrapping_add(1);
        self.is_outdated = true;
    }

    const fn recipes(&mut self, recipes: Recipes) -> &mut Option<u32> {
        match recipes {
            Recipes::Book => &mut self.book,
            Recipes::Stonecutter => &mut self.stonecutter,
        }
    }
}

impl ItemLooks {
    /// For a player who joins after so many `changes`, see [`Self::is_outdated`].
    pub fn new(changes: u32) -> Self {
        Self(Mutex::new(Seen {
            changes,
            ..Seen::default()
        }))
    }

    fn seen(&self) -> MutexGuard<'_, Seen> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Notes whether a window that opens is a menu of a plugin.
    pub fn open(&self, window: u8, menu: Option<&ScreenHandlerBehaviour>) {
        let mut seen = self.seen();
        match menu {
            Some(menu) => {
                let menu = Menu {
                    slots: menu.container_slots,
                    free_slots: menu.free_slots.clone(),
                };
                seen.menus.insert(window.into(), menu);
            }
            None => {
                seen.menus.remove(&window.into());
            }
        }
    }

    pub fn is_button(&self, window: i32, slot: i32) -> bool {
        let slot = usize::try_from(slot);
        self.seen().menus.get(&window).is_some_and(|menu| {
            slot.is_ok_and(|slot| slot < menu.slots && !menu.free_slots.contains(&slot))
        })
    }

    /// Asks the plugins again, once the client gets its items again.
    pub fn ask_again(&self) {
        self.seen().ask_again();
    }

    /// Whether the client has to get its items again, until [`Self::note_shown`]. `changes` count
    /// up when another plugin wants to change how they look.
    pub fn is_outdated(&self, changes: u32) -> bool {
        let mut seen = self.seen();
        if std::mem::replace(&mut seen.changes, changes) != changes {
            seen.ask_again();
        }
        seen.is_outdated
    }

    /// Notes that the client gets its items again.
    pub fn note_shown(&self) {
        self.seen().is_outdated = false;
    }

    /// Forgets what items looked like when no plugin changes that any more.
    pub fn undress(&self) {
        self.seen().answers.clear();
    }

    /// The trade in a window. Its offers may have changed since the client got it.
    pub fn take_trade(&self, window: u8) -> Option<CMerchantOffers> {
        let trade = self.seen().trade.take();
        trade.filter(|trade| trade.window_id.0 == i32::from(window))
    }

    pub(super) fn set_trade(&self, trade: CMerchantOffers) {
        self.seen().trade = Some(trade);
    }

    /// Notes whether the player keeps a kind of recipe book open.
    pub fn set_book_open(&self, book: i32, is_open: bool) {
        let bit = u32::try_from(book)
            .ok()
            .and_then(|book| 1u32.checked_shl(book));
        let mut seen = self.seen();
        if is_open {
            seen.open_books |= bit.unwrap_or(0);
        } else {
            seen.open_books &= !bit.unwrap_or(0);
        }
    }

    pub fn is_book_open(&self) -> bool {
        self.seen().open_books != 0
    }

    /// Whether the client has to get these recipes again, now that the player sees them. They get
    /// their looks if there are any.
    pub fn see_recipes(&self, recipes: Recipes, has_looks: bool) -> bool {
        let mut seen = self.seen();
        let round = has_looks.then_some(seen.round);
        std::mem::replace(seen.recipes(recipes), round) != round
    }

    pub(super) fn sees_recipes(&self, recipes: Recipes) -> bool {
        self.seen().recipes(recipes).is_some()
    }

    /// Remembers the item that the client gets instead of an encoded one, because of the values
    /// in it.
    pub(super) fn filled(&self, stack: &[u8], shown: &ItemStack) {
        if let Some(item) = without_count(stack) {
            let mut seen = self.seen();
            if seen.filled.len() >= MAX_KINDS {
                seen.filled.clear();
            }
            seen.filled.insert(item.into(), Arc::new(shown.clone()));
        }
    }

    /// What the client shows instead of a stack. None if it shows the stack itself.
    pub fn shown(&self, stack: &ItemStack, is_button: bool) -> Option<ItemStack> {
        let is_known = |seen: &Seen| !seen.answers.is_empty() || !seen.filled.is_empty();
        if stack.is_empty() || !is_known(&self.seen()) {
            return None;
        }
        let kind = Kind::of(stack, is_button)?;
        let seen = self.seen();
        let answer = seen.answers.get(&kind);
        let dressed = answer.and_then(|answer| answer.dressed.as_ref());
        let encoded = dressed.map_or(&kind.item, |dressed| &dressed.encoded);
        let shown = seen.filled.get(encoded).map(Arc::as_ref);
        let shown = shown.or_else(|| Some(&dressed?.stack));
        shown.map(|shown| shown.copy_with_count(stack.item_count))
    }

    /// The stack as plugins want it to look, still with its placeholders.
    pub fn with_look(&self, stack: &ItemStack, is_button: bool) -> Option<ItemStack> {
        if stack.is_empty() || self.seen().answers.is_empty() {
            return None;
        }
        let dressed = self.dressed(&Kind::of(stack, is_button)?)?;
        Some(dressed.stack.copy_with_count(stack.item_count))
    }

    /// Whether a stack looks different from the one that the client put into its inventory, or may
    /// do so.
    pub fn differs_from(&self, stack: &ItemStack, client: &ItemStack) -> bool {
        let Some(kind) = Kind::of(stack, false) else {
            return false;
        };
        let shown = self.shown(stack, false);
        let shown = shown.as_ref().unwrap_or(stack).for_client();
        !self.is_known(&kind) || !shown.are_equal(client)
    }

    pub(super) fn dressed(&self, kind: &Kind) -> Option<Arc<Dressed>> {
        self.seen().answers.get(kind)?.dressed.clone()
    }

    /// Whether the plugins said how an item looks, since they were last asked again.
    pub(super) fn is_known(&self, kind: &Kind) -> bool {
        let seen = self.seen();
        let answer = seen.answers.get(kind);
        answer.is_some_and(|answer| answer.round == seen.round)
    }

    /// Adds a stack to the `unknown` ones if the plugins didn't say yet how it looks.
    pub(super) fn want(&self, stack: &ItemStack, is_button: bool, unknown: &mut Unknown) {
        if let Some(kind) = Kind::of(stack, is_button) {
            self.want_kind(kind, || stack.clone(), unknown);
        }
    }

    /// Like [`Self::want`], for a kind of which the `stack` is not there yet.
    pub(super) fn want_kind(
        &self,
        kind: Kind,
        stack: impl FnOnce() -> ItemStack,
        unknown: &mut Unknown,
    ) {
        if self.is_known(&kind) {
            return;
        }
        let stack = stack();
        // What is in it comes first, because the look of the whole contains it.
        stack.clone().change_stacks_inside(&mut |inside| {
            self.want(inside, kind.is_button, unknown);
            false
        });
        unknown.push((kind, stack));
    }

    /// Asks the plugins how the `unknown` items look.
    pub(super) async fn ask(&self, server: &Arc<Server>, player: &Arc<Player>, unknown: Unknown) {
        for (kind, mut stack) in unknown {
            // The same item can be there more than once.
            if self.is_known(&kind) {
                continue;
            }
            let round = self.seen().round;
            let plugins = &server.plugin_manager;
            let look = plugins
                .item_look(server, player, &stack, kind.is_button)
                .await;
            let look = player.client.look_for_client(look, &stack);
            let is_dressed_inside = stack.change_stacks_inside(&mut |inside| {
                let kind = Kind::of(inside, kind.is_button);
                let Some(dressed) = kind.and_then(|kind| self.dressed(&kind)) else {
                    return false;
                };
                *inside = dressed.stack.copy_with_count(inside.item_count);
                true
            });
            let dressed = if is_dressed_inside || look != ItemLook::default() {
                let stack = look.put_on(&stack);
                encode(&stack).and_then(|encoded| {
                    let encoded = without_count(&encoded)?.into();
                    Some(Arc::new(Dressed { stack, encoded }))
                })
            } else {
                None
            };
            let mut seen = self.seen();
            if seen.answers.len() >= MAX_KINDS {
                seen.answers.clear();
            }
            seen.answers.insert(kind, Answer { round, dressed });
        }
    }
}

impl Dressed {
    /// Writes as many of these as there are in an encoded stack.
    pub fn write_like(&self, stack: &[u8], written: &mut Vec<u8>) -> Option<()> {
        let count = { stack }.get_var_int().ok()?;
        written.write_var_int(&count).ok()?;
        written.extend_from_slice(&self.encoded);
        Some(())
    }
}
