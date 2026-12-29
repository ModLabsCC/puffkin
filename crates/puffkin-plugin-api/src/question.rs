//! Questions that a player answers in a window
//!
//! ```rust,ignore
//! async fn create_realm(player: &Player) -> Option<()> {
//!     let name = player
//!         .ask_text("What is your realm called?")
//!         .check(|name| if name.is_empty() { Err("<red>It needs a name") } else { Ok(()) })
//!         .await?;
//!     let size = player.ask_number("How many chunks wide?", 4..=32).await?;
//!     let biome = player.ask_choice("What grows there?", ["Forest", "Desert"]).await?;
//!     if player.ask_yes_no(format!("Create {size} chunks?")).await? {
//!         // ...
//!     }
//!     Some(())
//! }
//!
//! scheduler::spawn(async move {
//!     if create_realm(&player).await.is_none() {
//!         player.send_system_message("Maybe later".into(), false);
//!     }
//! });
//! ```
//!
//! # Ask in a task of its own
//!
//! An answer can take minutes. The server counts a command as done after one second, and an event
//! goes on after one second at most. [`scheduler::spawn`](crate::scheduler::spawn) lets both end at
//! once while the question waits
//!
//! # No answer
//!
//! A question gives `None` if the player closes it, leaves or takes longer than its
//! [`time_limit`](Question::time_limit). It also does if the plugin asks the same player something
//! else, or unloads. So nothing waits without end
//!
//! # Java and Bedrock
//!
//! Java players see a dialog and Bedrock players a form. Java Edition has dialogs since 1.21.6. For
//! older clients, a question with buttons is a [`Menu`], and the others are answered in the chat.
//! That answer is not sent to anyone, and `cancel` closes the question
//!
//! With Escape, Java players answer a yes or no question with no. A question with several answers
//! only closes with its button there

use std::{
    collections::BTreeMap,
    future::{IntoFuture, poll_fn},
    mem,
    ops::RangeInclusive,
    str::FromStr,
    sync::{
        Arc, Mutex, Once, OnceLock,
        atomic::{AtomicU32, Ordering},
    },
    task::{Poll, Waker},
    time::Duration,
};

use crate::{
    Event, EventType, Item, JavaMinecraftVersion, JavaPlayer, Menu, MenuItem, MenuView, Player,
    TextComponent,
    common::{NamedColor, NbtTag, read_nbt},
    events,
    ext::uuid::UuidKey,
    forms::{CustomFormBuilder, FormResponse, ModalFormBuilder, SimpleFormBuilder},
    java_dialog::{
        Action, ActionButton, CustomClickAction, Dialog, DialogBody, DialogInput, DialogInputText,
        DialogType,
    },
    registry::{LocalBoxFuture, lock},
    runtime, scheduler,
};

const TIME_LIMIT: Duration = Duration::from_mins(5);
const TICK: Duration = Duration::from_millis(50);
/// As much as the input of a dialog takes
const MAX_ANSWER_LENGTH: usize = 256;
/// What closes a question in the chat
const CANCEL: &str = "cancel";
const MENU_ROWS: u32 = 6;

impl Player {
    /// Asks for a text, see [`question`](crate::question)
    pub fn ask_text(&self, question: impl Into<TextComponent>) -> Question<'_, String> {
        Question::new(self, question, Kind::Text, |answer| Ok(answer.text))
    }

    /// Asks for a number in a range, and again if it is not one
    pub fn ask_number<N: Number>(
        &self,
        question: impl Into<TextComponent>,
        range: RangeInclusive<N>,
    ) -> Question<'_, N> {
        Question::new(self, question, Kind::Text, move |answer| {
            read_number(answer.text.trim(), &range).map_err(|(key, with)| {
                let with = with.iter().map(|text| TextComponent::text(text));
                TextComponent::translate(&key, with.collect())
            })
        })
    }

    /// Asks for a yes or a no
    pub fn ask_yes_no(&self, question: impl Into<TextComponent>) -> Question<'_, bool> {
        Question::new(self, question, Kind::YesNo, |answer| Ok(answer.button == 0))
    }

    /// Asks for one of several answers and gives its index
    pub fn ask_choice<C: Into<TextComponent>>(
        &self,
        question: impl Into<TextComponent>,
        choices: impl IntoIterator<Item = C>,
    ) -> Question<'_, usize> {
        let choices = choices.into_iter().map(Into::into).collect();
        Question::new(self, question, Kind::Choice(choices), |answer| {
            Ok(answer.button)
        })
    }
}

/// A question to a player, which `.await` asks
///
/// See the [module](crate::question)
#[must_use = "a question is only asked with .await"]
pub struct Question<'a, T> {
    player: &'a Player,
    title: TextComponent,
    details: Option<TextComponent>,
    kind: Kind,
    read: Box<dyn Fn(Answer) -> Result<T, TextComponent> + 'a>,
    time_limit: Duration,
}

impl<'a, T: 'a> Question<'a, T> {
    fn new(
        player: &'a Player,
        question: impl Into<TextComponent>,
        kind: Kind,
        read: impl Fn(Answer) -> Result<T, TextComponent> + 'a,
    ) -> Self {
        Self {
            player,
            title: question.into(),
            details: None,
            kind,
            read: Box::new(read),
            time_limit: TIME_LIMIT,
        }
    }

    /// Shows a longer text below the question
    pub fn details(mut self, details: impl Into<TextComponent>) -> Self {
        self.details = Some(details.into());
        self
    }

    /// Checks the answer
    ///
    /// With an `Err`, the player sees the message in it and the question once more. Text from a
    /// player in the message has to go through [`TextComponent::escape_mini_message`]
    pub fn check<M: Into<TextComponent>>(
        mut self,
        check: impl Fn(&T) -> Result<(), M> + 'a,
    ) -> Self {
        let read = self.read;
        self.read = Box::new(move |answer| {
            let value = read(answer)?;
            check(&value).map_err(Into::into)?;
            Ok(value)
        });
        self
    }

    /// How long the player has for each try, five minutes unless it is set
    pub const fn time_limit(mut self, limit: Duration) -> Self {
        self.time_limit = limit;
        self
    }

    async fn ask(self) -> Option<T> {
        let mut mistake = None;
        let mut before = String::new();
        loop {
            let answer = self.wait(mistake.as_ref(), &before).await?;
            before.clone_from(&answer.text);
            match (self.read)(answer) {
                Ok(value) => return Some(value),
                Err(message) => {
                    let red = TextComponent::text("").color_named(NamedColor::Red);
                    mistake = Some(red.add_child(message));
                }
            }
        }
    }

    async fn wait(&self, mistake: Option<&TextComponent>, before: &str) -> Option<Answer> {
        static NUMBERS: AtomicU32 = AtomicU32::new(0);

        listen();
        let key = self.player.get_id().key();
        let number = NUMBERS.fetch_add(1, Ordering::Relaxed);
        let slot = Arc::new(Slot::new());
        let open = Open {
            number,
            window: Window::Opening,
            answer: Arc::clone(&slot),
        };
        let replaced = lock(&OPEN).insert(key, open);
        if let Some(replaced) = replaced {
            replaced.answer.fill(None);
        }
        // Someone who left before that gets no event any more
        if !self.player.as_entity().is_valid() {
            end(key, number, None);
            return None;
        }
        let window = self.show(number, mistake, before).await;
        if let Some(open) = lock(&OPEN).get_mut(&key)
            && open.number == number
        {
            open.window = window;
        }

        let ticks = self.time_limit.as_nanos().div_ceil(TICK.as_nanos());
        let timer = scheduler::schedule_delayed_task(ticks as u64, move |_| async move {
            if let Some(open) = take(key, number) {
                open.cancel().await;
            }
        });
        let answer = slot.wait().await;
        scheduler::cancel_task(timer);
        // A changed client can press a button that is not there
        answer.filter(|answer| answer.button < self.kind.buttons())
    }

    async fn show(&self, number: u32, mistake: Option<&TextComponent>, before: &str) -> Window {
        if let Some(java) = self.player.as_java() {
            if java.get_version() >= JavaMinecraftVersion::V1216 {
                java.show_dialog(self.dialog(number, mistake, before)).await;
                return Window::Dialog(java);
            }
            return match &self.kind {
                Kind::Text => {
                    self.show_in_chat(mistake);
                    Window::Chat
                }
                Kind::YesNo => {
                    let answers = [("lime_dye", "gui.yes"), ("red_dye", "gui.no")];
                    let answers = answers.map(|(item, key)| (item, translate(key)));
                    Window::Menu(self.show_menu(number, answers).await)
                }
                Kind::Choice(choices) => {
                    let answers = choices.iter().map(|choice| ("paper", copy(choice)));
                    Window::Menu(self.show_menu(number, answers).await)
                }
            };
        }
        let Some(bedrock) = self.player.as_bedrock() else {
            return Window::Opening;
        };
        let title = copy(&self.title);
        // Once more, because a form cuts off a long title
        let text = [Some(&self.title), self.details.as_ref(), mistake];
        let text = text.into_iter().flatten().zip(0..);
        let text = text.fold(TextComponent::text(""), |text, (line, index)| {
            let text = if index == 0 {
                text
            } else {
                text.add_text("\n\n")
            };
            text.add_child(copy(line))
        });
        let form = match &self.kind {
            Kind::Text => CustomFormBuilder::new(title)
                .label(text)
                .input("", "", before)
                .build(),
            Kind::YesNo => ModalFormBuilder::new(title, text).build(),
            Kind::Choice(choices) => choices
                .iter()
                .fold(SimpleFormBuilder::new(title, text), |form, choice| {
                    form.button(copy(choice), None)
                })
                .build(),
        };
        Window::Form(bedrock.open_form(form).await)
    }

    fn dialog(&self, number: u32, mistake: Option<&TextComponent>, before: &str) -> Dialog {
        let button = |text, answer: Option<usize>| ActionButton {
            text,
            tooltip: None,
            width: None,
            action: Action::CustomClick(CustomClickAction {
                id: action_id(number, answer),
                payload: None,
            }),
        };
        let mut inputs = Vec::new();
        let mut can_close_with_escape = true;
        // Escape presses the second button of a confirmation
        let (type_, buttons) = match &self.kind {
            Kind::Text => {
                inputs.push(DialogInput::Text(DialogInputText {
                    label: TextComponent::text(""),
                    placeholder: TextComponent::text(""),
                    default_value: before.to_owned(),
                }));
                let buttons = [("gui.ok", Some(0)), ("gui.cancel", None)];
                (DialogType::Confirmation, Vec::from(buttons))
            }
            Kind::YesNo => {
                let buttons = [("gui.yes", Some(0)), ("gui.no", Some(1))];
                (DialogType::Confirmation, Vec::from(buttons))
            }
            Kind::Choice(_) => {
                can_close_with_escape = false;
                (DialogType::MultiAction, vec![("gui.cancel", None)])
            }
        };
        let choices = match &self.kind {
            Kind::Choice(choices) => &choices[..],
            _ => &[],
        };
        let choices = choices.iter().enumerate();
        let choices = choices.map(|(index, choice)| button(copy(choice), Some(index)));
        let buttons = buttons.into_iter();
        let buttons = buttons.map(|(key, answer)| button(translate(key), answer));
        Dialog {
            title: copy(&self.title),
            type_,
            body: [self.details.as_ref(), mistake]
                .into_iter()
                .flatten()
                .map(|text| DialogBody::PlainMessage(copy(text)))
                .collect(),
            inputs,
            buttons: choices.chain(buttons).collect(),
            links: Vec::new(),
            after_action: None,
            can_close_with_escape,
            external_title: None,
        }
    }

    fn show_in_chat(&self, mistake: Option<&TextComponent>) {
        listen_to_chat();
        let lines = [mistake, self.details.as_ref(), Some(&self.title)];
        let mut lines = lines.into_iter().flatten().map(copy).collect::<Vec<_>>();
        if let Some(question) = lines.pop() {
            let cancel = TextComponent::text("[")
                .add_child(translate("gui.cancel"))
                .add_text("]")
                .color_named(NamedColor::Gray)
                .click_suggest_command(CANCEL);
            let question = TextComponent::text("").add_child(question);
            lines.push(question.add_text(" ").add_child(cancel));
        }
        for line in lines {
            self.player.send_system_message(line, false);
        }
    }

    async fn show_menu(
        &self,
        number: u32,
        answers: impl IntoIterator<Item = (&'static str, TextComponent)>,
    ) -> MenuView {
        let key = self.player.get_id().key();
        let answers = answers.into_iter().enumerate();
        let answers = answers.map(|(button, (item, text))| {
            let item = Item::of(item)
                .name(text)
                .lore(self.details.as_ref().map(copy));
            MenuItem::button(item, async move |click| {
                // The next question may open a menu as soon as this one has its answer
                if let Some(open) = take(key, number) {
                    click.menu.close().await;
                    open.answer.fill(Some(Answer::button(button)));
                }
            })
        });
        let last_row = (MENU_ROWS - 1) * 9;
        Menu::new(copy(&self.title), MENU_ROWS)
            .list(0..last_row, answers)
            .previous_page(last_row, Item::of("arrow").name("<gray>\u{ab}"))
            .next_page(last_row + 8, Item::of("arrow").name("<gray>\u{bb}"))
            .on_close(async move |_| {
                end(key, number, None);
            })
            .open(self.player)
            .await
    }
}

impl<'a, T: 'a> IntoFuture for Question<'a, T> {
    type Output = Option<T>;
    type IntoFuture = LocalBoxFuture<'a, Option<T>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(self.ask())
    }
}

enum Kind {
    Text,
    YesNo,
    Choice(Vec<TextComponent>),
}

impl Kind {
    const fn buttons(&self) -> usize {
        match self {
            Self::Text => 1,
            Self::YesNo => 2,
            Self::Choice(choices) => choices.len(),
        }
    }
}

/// What the player typed, or the button they pressed
#[derive(Default)]
struct Answer {
    text: String,
    button: usize,
}

impl Answer {
    fn button(button: usize) -> Self {
        Self {
            button,
            ..Self::default()
        }
    }

    fn text(text: &str) -> Self {
        Self {
            // The game stops there, but nothing makes a client do so
            text: text.chars().take(MAX_ANSWER_LENGTH).collect(),
            ..Self::default()
        }
    }
}

/// A number that [`Player::ask_number`] can ask for
pub trait Number: FromStr + PartialOrd + ToString + sealed::Sealed + 'static {
    /// The game's messages for a text that is no number, and for one outside of the range
    #[doc(hidden)]
    const MESSAGES: [&'static str; 2];
}

mod sealed {
    pub trait Sealed {}
}

macro_rules! number {
    ($($type:ty => $invalid:literal, $range:literal;)*) => {
        $(
            impl sealed::Sealed for $type {}
            impl Number for $type {
                const MESSAGES: [&'static str; 2] = [$invalid, $range];
            }
        )*
    };
}

number! {
    i32 => "parsing.int.invalid", "argument.integer";
    i64 => "parsing.long.invalid", "argument.long";
    f64 => "parsing.double.invalid", "argument.double";
}

/// The error is the key of a message of the game with the texts in it.
fn read_number<N: Number>(
    text: &str,
    range: &RangeInclusive<N>,
) -> Result<N, (String, Vec<String>)> {
    let [invalid, out_of_range] = N::MESSAGES;
    let number = text
        .parse::<N>()
        .map_err(|_| (invalid.to_owned(), vec![text.to_owned()]))?;
    let (limit, side) = if range.contains(&number) {
        return Ok(number);
    } else if number > *range.end() {
        (range.end(), "big")
    } else {
        (range.start(), "low")
    };
    let with = vec![limit.to_string(), number.to_string()];
    Err((format!("{out_of_range}.{side}"), with))
}

fn translate(key: &str) -> TextComponent {
    TextComponent::translate(key, Vec::new())
}

fn copy(text: &TextComponent) -> TextComponent {
    TextComponent::from_json(&text.to_json())
        .unwrap_or_else(|_| TextComponent::text(&text.get_text()))
}

/// Where a waiting question finds its answer
struct Slot(Mutex<State>);

enum State {
    Waiting(Option<Waker>),
    Over(Option<Answer>),
}

impl Slot {
    const fn new() -> Self {
        Self(Mutex::new(State::Waiting(None)))
    }

    fn fill(&self, answer: Option<Answer>) {
        let before = mem::replace(&mut *lock(&self.0), State::Over(answer));
        if let State::Waiting(Some(waker)) = before {
            waker.wake();
        }
    }

    async fn wait(&self) -> Option<Answer> {
        poll_fn(|context| match &mut *lock(&self.0) {
            State::Waiting(waker) => {
                *waker = Some(context.waker().clone());
                Poll::Pending
            }
            State::Over(answer) => Poll::Ready(answer.take()),
        })
        .await
    }
}

/// A question that waits for its answer
struct Open {
    number: u32,
    window: Window,
    answer: Arc<Slot>,
}

enum Window {
    /// Nothing the player could answer yet
    Opening,
    Dialog(JavaPlayer),
    Form(u32),
    Chat,
    Menu(MenuView),
}

impl Open {
    async fn cancel(self) {
        match self.window {
            Window::Dialog(java) => java.clear_dialog().await,
            Window::Menu(menu) => menu.close().await,
            // Bedrock cannot close a form
            Window::Opening | Window::Form(_) | Window::Chat => {}
        }
        self.answer.fill(None);
    }
}

/// A player has one question at a time
static OPEN: Mutex<BTreeMap<UuidKey, Open>> = Mutex::new(BTreeMap::new());

/// The question, unless it is over already
fn take(player: UuidKey, number: u32) -> Option<Open> {
    let mut all = lock(&OPEN);
    if all.get(&player)?.number != number {
        return None;
    }
    all.remove(&player)
}

fn end(player: UuidKey, number: u32, answer: Option<Answer>) {
    if let Some(open) = take(player, number) {
        open.answer.fill(answer);
    }
}

/// Ends the questions that are still open when the plugin unloads
pub(crate) async fn close_all() {
    let all = mem::take(&mut *lock(&OPEN));
    for open in all.into_values() {
        open.cancel().await;
    }
}

fn listen() {
    static LISTENING: Once = Once::new();
    LISTENING.call_once(|| {
        events::listen_raw(EventType::DialogClickAction, false, clicked);
        events::listen_raw(EventType::BedrockFormResponse, false, answered);
        events::listen_raw(EventType::PlayerLeave, false, left);
    });
}

fn listen_to_chat() {
    static LISTENING: Once = Once::new();
    // Blocking, so that nobody else sees the answer
    LISTENING.call_once(|| events::listen_raw(EventType::PlayerChat, true, said));
}

/// The ID of the plugin's own, so that no plugin takes the answer for another
fn namespace() -> &'static str {
    static NAMESPACE: OnceLock<String> = OnceLock::new();
    NAMESPACE.get_or_init(|| {
        let name = runtime::metadata().name.to_lowercase();
        name.replace(
            |c: char| !matches!(c, 'a'..='z' | '0'..='9' | '_' | '-' | '.'),
            "_",
        )
    })
}

fn action_id(number: u32, answer: Option<usize>) -> String {
    let answer = answer.map_or_else(|| CANCEL.to_owned(), |answer| answer.to_string());
    format!("{}:question/{number}/{answer}", namespace())
}

async fn clicked(event: &Event) {
    let Ok(click) = event.get_dialog_click_action() else {
        return;
    };
    let id = click.id.strip_prefix(namespace());
    let id = id.and_then(|id| id.strip_prefix(":question/")?.split_once('/'));
    let Some((Ok(number), button)) = id.map(|(number, button)| (number.parse(), button)) else {
        return;
    };
    let answer = button.parse().ok().map(|button| Answer {
        button,
        ..typed(click.payload.as_deref()).unwrap_or_default()
    });
    end(click.player.get_id().key(), number, answer);
}

/// The text in the only input of a dialog
fn typed(payload: Option<&[u8]>) -> Option<Answer> {
    let tree = read_nbt(payload?).ok()?;
    let NbtTag::Compound(inputs) = tree.tags.get(tree.root as usize)? else {
        return None;
    };
    let input = inputs.iter().find(|input| input.key == "0")?;
    let NbtTag::StringTag(text) = tree.tags.get(input.value as usize)? else {
        return None;
    };
    Some(Answer::text(text))
}

async fn answered(event: &Event) {
    let Ok(answer) = event.get_bedrock_form_response() else {
        return;
    };
    let key = answer.player.get_id().key();
    let number = lock(&OPEN).get(&key).and_then(|open| {
        matches!(open.window, Window::Form(id) if id == answer.form_id).then_some(open.number)
    });
    let Some(number) = number else {
        return;
    };
    let answer = match FormResponse::parse(answer.response_data) {
        FormResponse::Simple(button) => Some(Answer::button(button as usize)),
        FormResponse::Modal(is_yes) => Some(Answer::button(usize::from(!is_yes))),
        // Some clients leave out the label above
        FormResponse::Custom(values) => values
            .last()
            .and_then(|value| value.as_str())
            .map(Answer::text),
        FormResponse::Closed => None,
    };
    end(key, number, answer);
}

async fn said(event: &Event) {
    let is_asked = |player: &Player| {
        let key = player.get_id().key();
        let number = lock(&OPEN)
            .get(&key)
            .and_then(|open| matches!(open.window, Window::Chat).then_some(open.number))?;
        Some((key, number))
    };
    let Ok(mut chat) = event.get_player_chat() else {
        return;
    };
    let Some((key, number)) = is_asked(&chat.player) else {
        return;
    };
    let answer = (chat.message != CANCEL).then(|| Answer::text(&chat.message));
    chat.cancelled = true;
    let _ = event.set_player_chat(chat);
    end(key, number, answer);
}

async fn left(event: &Event) {
    let Ok(leave) = event.get_player_leave() else {
        return;
    };
    let open = lock(&OPEN).remove(&leave.player.get_id().key());
    if let Some(open) = open {
        open.answer.fill(None);
    }
}

#[cfg(test)]
mod tests {
    use super::read_number;

    #[test]
    fn numbers_outside_of_the_range_get_the_message_of_the_game() {
        let read = |text: &str| {
            read_number(text, &(1..=64)).map_err(|(key, with)| format!("{key} {}", with.join(" ")))
        };
        assert_eq!(read("64"), Ok(64));
        for (text, message) in [
            ("a", "parsing.int.invalid a"),
            ("0", "argument.integer.low 1 0"),
            ("65", "argument.integer.big 64 65"),
        ] {
            assert_eq!(read(text), Err(message.to_owned()));
        }
        // Neither smaller nor larger than anything
        assert!(read_number("NaN", &(0.0..=1.0)).is_err());
    }
}
