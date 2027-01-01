//! Dialogs of Java Edition, and the key and the button that open them
//!
//! ```rust,ignore
//! async fn on_load(&self, context: Context) -> Result<()> {
//!     let menu = Dialog {
//!         buttons: vec![
//!             ActionButton::new("Survival", "example:join/survival"),
//!             ActionButton::new("Lobby", "example:join/lobby"),
//!         ],
//!         ..Dialog::new("Where to?", DialogType::MultiAction)
//!     };
//!     java_dialog::register("example:menu/servers", menu)?;
//!
//!     context.listen::<PlayerJoinEvent>(async |_server, join| {
//!         if let Err(error) = join.player.set_quick_actions(&["example:menu/servers"]) {
//!             tracing::warn!("{error}");
//!         }
//!     });
//!     context.listen::<DialogClickActionEvent>(async |_server, click| {
//!         if let Some(name) = click.id.strip_prefix("example:join/") {
//!             // Send click.player there
//!         }
//!     });
//!     Ok(())
//! }
//! ```
//!
//! # The key for quick actions
//!
//! It is G unless the player changed it. [`Player::set_quick_actions`] decides what it opens, for each
//! player, and works at any time without joining again. The pause screen also has a button for dialogs,
//! see [`Player::set_pause_screen_additions`]
//!
//! The client opens these dialogs by itself, so the server doesn't hear about it. There is no event for
//! it, only the [`DialogClickActionEvent`] once the player presses a button
//!
//! # Registered dialogs
//!
//! Both only open dialogs that the client knows by name, from a data pack or from [`register`]. Clients
//! learn them when they join. After that, a dialog can't change for them, but the key can open another
//! one. So register all that a player could need while the plugin loads, for example one for each rank
//! or language
//!
//! Text in a registered dialog is the same for everybody, also what the server otherwise fills in for
//! each player, such as placeholders. For something that changes all the time, let a button open a
//! dialog with [`JavaPlayer::show_dialog`], which doesn't need a name
//!
//! A player only gets to another server without a loading screen if it has the same dialogs, see
//! [`transfer`](crate::transfer)
//!
//! # Bedrock and older clients
//!
//! Java Edition has dialogs since 1.21.6. [`Player::has_quick_actions_key`] says who has the key. For
//! everybody else nothing happens, so give them a command or an item as well
//!
//! [`DialogClickActionEvent`]: crate::events::DialogClickActionEvent
//! [`JavaPlayer::show_dialog`]: crate::JavaPlayer::show_dialog

pub use crate::host::java_dialogs::{
    Action, ActionButton, AfterAction, CustomClickAction, Dialog, DialogBody, DialogInput,
    DialogInputBool, DialogInputNumberRange, DialogInputSingleOption, DialogInputText, DialogType,
    Link, LinkLabel, LinkType,
};

use crate::{Player, TextComponent, host::dialog_registry as host};

impl Dialog {
    /// A dialog with only a title, that the player can close with Escape
    pub fn new(title: impl Into<TextComponent>, type_: DialogType) -> Self {
        Self {
            title: title.into(),
            type_,
            body: Vec::new(),
            inputs: Vec::new(),
            buttons: Vec::new(),
            links: Vec::new(),
            after_action: None,
            can_close_with_escape: true,
            external_title: None,
        }
    }
}

impl ActionButton {
    /// A button that sends `id` to the server, such as `shop:buy`
    pub fn new(text: impl Into<TextComponent>, id: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            tooltip: None,
            width: None,
            action: Action::CustomClick(CustomClickAction {
                id: id.into(),
                payload: None,
            }),
        }
    }
}

/// Adds a dialog with a name such as `example:menu/lobby`, or changes the one with this name
///
/// # Errors
/// Fails if the name can't be used, and once a player has joined. A plugin that is loaded again can
/// still register the same dialog as before
pub fn register(name: &str, dialog: Dialog) -> Result<(), String> {
    host::register(name, dialog)
}

impl Player {
    /// Changes what the key for quick actions opens for this player until they leave, see the
    /// [module](crate::java_dialog)
    ///
    /// With several dialogs it opens a list of them, and with none it does nothing. If several plugins
    /// change it, the last one counts
    ///
    /// # Errors
    /// Fails if there is no dialog with one of the names
    pub fn set_quick_actions(&self, dialogs: &[&str]) -> Result<(), String> {
        host::set_quick_actions(self, &owned(dialogs))
    }

    /// Changes which dialogs the pause screen has a button for, until this player leaves
    ///
    /// The button has the text of [`Dialog::external_title`]. With several dialogs it opens a list of
    /// them, and with none it leads to the links of the server if there are some
    ///
    /// # Errors
    /// Fails if there is no dialog with one of the names
    pub fn set_pause_screen_additions(&self, dialogs: &[&str]) -> Result<(), String> {
        host::set_pause_screen_additions(self, &owned(dialogs))
    }

    /// Whether this player has the key for quick actions and the button on the pause screen
    ///
    /// Java players do since 1.21.6, Bedrock players don't
    pub fn has_quick_actions_key(&self) -> bool {
        host::has_quick_actions_key(self)
    }
}

fn owned(names: &[&str]) -> Vec<String> {
    names.iter().map(|&name| name.to_owned()).collect()
}
