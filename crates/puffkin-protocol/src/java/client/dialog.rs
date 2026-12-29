use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
use puffkin_util::{identifier::Identifier, text::TextComponent, version::JavaMinecraftVersion};

use crate::ser::NetworkWriteExt;

/// `CommonButtonData.width` and its limit, `Dialog.WIDTH_CODEC`
const MAX_WIDTH: u32 = 1024;
/// As much as fits into a chat message. Vanilla only allows 32 unless the dialog says otherwise.
const MAX_TEXT_LENGTH: usize = 256;

pub struct DialogNBT<'a>(pub DialogNBTSource<'a>);

impl<'a> DialogNBT<'a> {
    #[must_use]
    pub const fn from_dialog(dialog: &'a Dialog) -> Self {
        Self(DialogNBTSource::Struct(dialog))
    }

    #[must_use]
    pub const fn from_nbt(compound: &'a puffkin_nbt::compound::NbtCompound) -> Self {
        Self(DialogNBTSource::Nbt(compound))
    }

    pub fn write_packet_data(
        &self,
        mut write: impl std::io::Write,
        version: &JavaMinecraftVersion,
    ) -> Result<(), crate::ser::WritingError> {
        let mut nbt = match &self.0 {
            DialogNBTSource::Struct(dialog) => dialog.to_nbt(),
            DialogNBTSource::Nbt(nbt) => (*nbt).clone(),
        };
        puffkin_data::custom_item::show_items(&mut nbt);
        write.write_nbt_with_version(Some(&NbtTag::Compound(nbt)), version)
    }
}

pub enum DialogNBTSource<'a> {
    Struct(&'a Dialog),
    Nbt(&'a puffkin_nbt::compound::NbtCompound),
}

#[derive(Clone, Debug)]
pub struct Dialog {
    pub r#type: String,
    pub title: TextComponent,
    pub body: Vec<DialogBody>,
    pub inputs: Vec<DialogInput>,
    pub buttons: Vec<ActionButton>,
    pub links: Vec<DialogLink>,
    pub exit_action: Option<DialogAction>,
    pub after_action: Option<String>,
    pub can_close_with_escape: bool,
    pub external_title: Option<TextComponent>,
}

impl Dialog {
    /// The dialog in the format of `Dialog.DIRECT_CODEC`, without what no client would accept.
    ///
    /// The number of an input is the key of its value in the answer.
    #[must_use]
    pub fn to_nbt(&self) -> NbtCompound {
        let mut nbt = NbtCompound::new();
        nbt.put("title", text(&self.title));
        if let Some(title) = &self.external_title {
            nbt.put("external_title", text(title));
        }
        nbt.put("can_close_with_escape", self.can_close_with_escape);
        let body = self.body.iter().filter_map(DialogBody::to_nbt);
        nbt.put_list("body", body.collect());
        let inputs = self.inputs.iter().enumerate();
        let inputs = inputs.filter_map(|(index, input)| input.to_nbt(index));
        nbt.put_list("inputs", inputs.collect());

        let has_inputs = !self.inputs.is_empty();
        let mut buttons = self.buttons.iter().map(|button| button.to_nbt(has_inputs));
        let r#type = match self.r#type.as_str() {
            "minecraft:confirmation" => {
                for (key, label) in [("yes", "gui.yes"), ("no", "gui.no")] {
                    let button = buttons.next().unwrap_or_else(|| default_button(label));
                    nbt.put_compound(key, button);
                }
                "minecraft:confirmation"
            }
            "minecraft:server_links" => "minecraft:server_links",
            "minecraft:multi_action" | "minecraft:dialog_list" if !self.buttons.is_empty() => {
                nbt.put_list("actions", buttons.map(NbtTag::Compound).collect());
                "minecraft:multi_action"
            }
            _ => {
                if let Some(button) = buttons.next() {
                    nbt.put_compound("action", button);
                }
                "minecraft:notice"
            }
        };
        nbt.put("type", r#type);
        nbt
    }
}

fn text(text: &TextComponent) -> NbtTag {
    NbtTag::Compound(text.0.to_nbt_compound())
}

fn default_button(label: &str) -> NbtCompound {
    let mut translation = NbtCompound::new();
    translation.put("translate", label);
    let mut nbt = NbtCompound::new();
    nbt.put_compound("label", translation);
    nbt
}

#[derive(Clone, Debug)]
pub enum DialogBody {
    PlainMessage { contents: TextComponent },
    Item { item: i32 }, // TODO: ItemStack serialization to NBT
}

impl DialogBody {
    fn to_nbt(&self) -> Option<NbtTag> {
        let Self::PlainMessage { contents } = self else {
            return None;
        };
        let mut nbt = NbtCompound::new();
        nbt.put("type", "minecraft:plain_message");
        nbt.put("contents", text(contents));
        Some(NbtTag::Compound(nbt))
    }
}

#[derive(Clone, Debug)]
pub enum DialogInput {
    Boolean {
        label: TextComponent,
        default_value: bool,
    },
    Text {
        label: TextComponent,
        placeholder: TextComponent,
        default_value: String,
    },
    NumberRange {
        label: TextComponent,
        min: f32,
        max: f32,
        initial: f32,
        step: f32,
        label_format: Option<String>,
    },
    SingleOption {
        label: TextComponent,
        options: Vec<TextComponent>,
        initial_index: u32,
    },
}

impl DialogInput {
    fn to_nbt(&self, index: usize) -> Option<NbtTag> {
        let mut nbt = NbtCompound::new();
        nbt.put("key", index.to_string().as_str());
        let label = match self {
            Self::Boolean {
                label,
                default_value,
            } => {
                nbt.put("type", "minecraft:boolean");
                nbt.put("initial", *default_value);
                label
            }
            Self::Text {
                label,
                default_value,
                ..
            } => {
                nbt.put("type", "minecraft:text");
                nbt.put("initial", default_value.as_str());
                let length = default_value.encode_utf16().count().max(MAX_TEXT_LENGTH);
                nbt.put_int("max_length", length as i32);
                label
            }
            Self::NumberRange {
                label,
                min,
                max,
                initial,
                step,
                label_format,
            } => {
                nbt.put("type", "minecraft:number_range");
                nbt.put_float("start", *min);
                nbt.put_float("end", *max);
                nbt.put_float("initial", initial.max(min.min(*max)).min(max.max(*min)));
                if *step > 0.0 {
                    nbt.put_float("step", *step);
                }
                if let Some(format) = label_format {
                    nbt.put("label_format", format.as_str());
                }
                label
            }
            Self::SingleOption {
                label,
                options,
                initial_index,
            } => {
                if options.is_empty() {
                    return None;
                }
                let options = options.iter().zip(0..).map(|(option, index)| {
                    let mut entry = NbtCompound::new();
                    entry.put("id", index.to_string().as_str());
                    entry.put("display", text(option));
                    entry.put("initial", index == *initial_index);
                    NbtTag::Compound(entry)
                });
                nbt.put("type", "minecraft:single_option");
                nbt.put_list("options", options.collect());
                label
            }
        };
        nbt.put("label", text(label));
        Some(NbtTag::Compound(nbt))
    }
}

#[derive(Clone, Debug)]
pub struct ActionButton {
    pub text: TextComponent,
    pub tooltip: Option<TextComponent>,
    pub width: Option<u32>,
    pub action: DialogAction,
}

impl ActionButton {
    fn to_nbt(&self, has_inputs: bool) -> NbtCompound {
        let mut nbt = NbtCompound::new();
        nbt.put("label", text(&self.text));
        if let Some(tooltip) = &self.tooltip {
            nbt.put("tooltip", text(tooltip));
        }
        if let Some(width) = self.width {
            nbt.put_int("width", width.clamp(1, MAX_WIDTH) as i32);
        }
        if let Some(action) = self.action.to_nbt(has_inputs) {
            nbt.put_compound("action", action);
        }
        nbt
    }
}

#[derive(Clone, Debug)]
pub enum DialogAction {
    OpenUrl {
        url: String,
    },
    Custom {
        id: String,
        payload: Option<Vec<u8>>,
    },
}

impl DialogAction {
    /// `None` for what a client would leave the server over.
    fn to_nbt(&self, has_inputs: bool) -> Option<NbtCompound> {
        let mut nbt = NbtCompound::new();
        match self {
            Self::OpenUrl { url } => {
                if !["https://", "http://"]
                    .iter()
                    .any(|web| url.starts_with(web))
                {
                    return None;
                }
                nbt.put("type", "minecraft:open_url");
                nbt.put("url", url.as_str());
            }
            Self::Custom { id, payload } => {
                Identifier::parse(id).ok()?;
                nbt.put("id", id.as_str());
                let payload = payload
                    .as_ref()
                    .map(|bytes| NbtTag::ByteArray(bytes.iter().map(|byte| *byte as i8).collect()));
                // Only the dynamic action sends what the player put in
                if has_inputs {
                    nbt.put("type", "minecraft:dynamic/custom");
                    if let Some(payload) = payload {
                        let mut additions = NbtCompound::new();
                        additions.put("payload", payload);
                        nbt.put_compound("additions", additions);
                    }
                } else {
                    nbt.put("type", "minecraft:custom");
                    if let Some(payload) = payload {
                        nbt.put("payload", payload);
                    }
                }
            }
        }
        Some(nbt)
    }
}

#[derive(Clone, Debug)]
pub struct DialogLink {
    pub label: crate::Label,
    pub url: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As text with the keys of each compound in order.
    fn sorted(tag: &NbtTag) -> String {
        match tag {
            NbtTag::Compound(compound) => {
                let entries = compound.child_tags.iter();
                let mut entries = entries
                    .map(|(key, value)| format!("{key}: {}", sorted(value)))
                    .collect::<Vec<_>>();
                entries.sort();
                format!("{{{}}}", entries.join(", "))
            }
            NbtTag::List(list) => {
                format!(
                    "[{}]",
                    list.iter().map(sorted).collect::<Vec<_>>().join(", ")
                )
            }
            tag => tag.to_string(),
        }
    }

    fn dialog(r#type: &str, inputs: Vec<DialogInput>, buttons: Vec<ActionButton>) -> String {
        let dialog = Dialog {
            r#type: r#type.into(),
            title: TextComponent::text("Shop"),
            body: vec![DialogBody::PlainMessage {
                contents: TextComponent::text("Name?"),
            }],
            inputs,
            buttons,
            links: Vec::new(),
            exit_action: None,
            after_action: None,
            can_close_with_escape: true,
            external_title: None,
        };
        sorted(&NbtTag::Compound(dialog.to_nbt()))
    }

    fn button(id: &str, payload: Option<Vec<u8>>) -> ActionButton {
        ActionButton {
            text: TextComponent::text("OK"),
            tooltip: None,
            width: Some(5000),
            action: DialogAction::Custom {
                id: id.into(),
                payload,
            },
        }
    }

    const BODY: &str = r#"body: [{contents: {text: "Name?"}, type: "minecraft:plain_message"}], can_close_with_escape: 1b, inputs: ["#;
    const TITLE: &str = r#"title: {text: "Shop"}, type: "minecraft:"#;

    /// Vanilla's `Dialog.DIRECT_CODEC` reads each of these.
    #[test]
    fn dialogs_have_the_format_of_vanilla() {
        let inputs = vec![
            DialogInput::Text {
                label: TextComponent::text("Name"),
                placeholder: TextComponent::text(""),
                default_value: "Steve".into(),
            },
            DialogInput::SingleOption {
                label: TextComponent::text("Colour"),
                options: vec![TextComponent::text("Red"), TextComponent::text("Blue")],
                initial_index: 1,
            },
            DialogInput::Boolean {
                label: TextComponent::text("Sure"),
                default_value: true,
            },
            DialogInput::NumberRange {
                label: TextComponent::text("Count"),
                min: 1.0,
                max: 9.0,
                initial: 20.0,
                step: 0.0,
                label_format: None,
            },
        ];
        let buttons = vec![button("shop:ok", Some(vec![1, 255]))];
        assert_eq!(
            dialog("minecraft:confirmation", inputs, buttons),
            [
                "{",
                BODY,
                r#"{initial: "Steve", key: "0", label: {text: "Name"}, max_length: 256, type: "minecraft:text"}, "#,
                r#"{key: "1", label: {text: "Colour"}, options: [{display: {text: "Red"}, id: "0", initial: 0b}, {display: {text: "Blue"}, id: "1", initial: 1b}], type: "minecraft:single_option"}, "#,
                r#"{initial: 1b, key: "2", label: {text: "Sure"}, type: "minecraft:boolean"}, "#,
                r#"{end: 9f, initial: 9f, key: "3", label: {text: "Count"}, start: 1f, type: "minecraft:number_range"}], "#,
                r#"no: {label: {translate: "gui.no"}}, "#,
                TITLE,
                r#"confirmation", yes: {action: {additions: {payload: [B; 1b, -1b]}, id: "shop:ok", type: "minecraft:dynamic/custom"}, label: {text: "OK"}, width: 1024}}"#,
            ]
            .concat()
        );
    }

    /// The client leaves the server when it gets a dialog that it cannot read.
    #[test]
    fn dialogs_leave_out_what_no_client_accepts() {
        let buttons = vec![button("shop:ok", None), button("Not an id", None)];
        assert_eq!(
            dialog("minecraft:multi_action", Vec::new(), buttons),
            [
                r#"{actions: [{action: {id: "shop:ok", type: "minecraft:custom"}, label: {text: "OK"}, width: 1024}, "#,
                r#"{label: {text: "OK"}, width: 1024}], "#,
                BODY,
                "], ",
                TITLE,
                r#"multi_action"}"#,
            ]
            .concat()
        );
        assert_eq!(
            dialog("minecraft:multi_action", Vec::new(), Vec::new()),
            ["{", BODY, "], ", TITLE, r#"notice"}"#].concat()
        );
    }
}
