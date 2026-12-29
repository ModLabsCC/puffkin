use std::borrow::Cow;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

/// Turns the items in a dialog that no client knows into ones that they do, and tells if there
/// were any.
pub static DIALOG_FOR_CLIENTS: OnceLock<fn(&mut puffkin_nbt::compound::NbtCompound) -> bool> =
    OnceLock::new();

/// A JSON payload kept verbatim for `show_dialog` and custom click actions.
///
/// The value is boxed to keep [`super::style::Style`] small.
#[derive(Clone, Debug, Serialize, PartialEq, Eq, Hash)]
#[serde(transparent)]
pub struct ClickPayload(pub Box<serde_json::Value>);

impl<'de> Deserialize<'de> for ClickPayload {
    /// NBT has no null payload, so a null cannot round-trip.
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        if value.is_null() {
            return Err(serde::de::Error::custom("click payload cannot be null"));
        }
        Ok(Self(Box::new(value)))
    }
}

impl ClickPayload {
    /// The payload as NBT, as the network writes it.
    #[must_use]
    pub fn to_nbt(&self) -> puffkin_nbt::tag::NbtTag {
        super::hover::json_to_nbt(&self.0)
    }

    /// The dialog with items that clients know.
    pub(super) fn dialog_for_client(&self) -> Cow<'_, Self> {
        if let Some(dialog_for_clients) = DIALOG_FOR_CLIENTS.get()
            && let puffkin_nbt::tag::NbtTag::Compound(mut dialog) = self.to_nbt()
            && dialog_for_clients(&mut dialog)
        {
            let dialog = super::hover::nbt_to_json(&dialog.into());
            return Cow::Owned(Self(Box::new(dialog)));
        }
        Cow::Borrowed(self)
    }
}

/// Action to take on click of the text.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize, Eq, Hash)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ClickEvent {
    /// Opens a URL.
    OpenUrl { url: Cow<'static, str> },
    /// Opens a file.
    OpenFile { path: Cow<'static, str> },
    /// Works in signs but only on the root text component.
    RunCommand { command: Cow<'static, str> },
    /// Shows a dialog.
    ShowDialog { dialog: ClickPayload },
    /// Runs a custom click action.
    Custom {
        id: Cow<'static, str>,
        payload: Option<ClickPayload>,
    },
    /// Replaces the contents of the chat box with the text, not necessarily a
    /// command.
    SuggestCommand { command: Cow<'static, str> },
    /// Only usable within written books. Changes the page of the book. Indexing
    /// starts at 1.
    ChangePage { page: u32 },
    /// Copies the given text to the system clipboard.
    CopyToClipboard { value: Cow<'static, str> },
}
