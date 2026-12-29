use crate::TextComponent;

/// Reads `MiniMessage` markup such as `<red>Hello`, see
/// [`from_mini_message`](TextComponent::from_mini_message)
///
/// Put text that a player wrote through [`escape_mini_message`](TextComponent::escape_mini_message)
/// first
impl From<&str> for TextComponent {
    fn from(text: &str) -> Self {
        Self::from_mini_message(text)
    }
}

/// Reads `MiniMessage` markup, like the conversion from `&str`
impl From<String> for TextComponent {
    fn from(text: String) -> Self {
        Self::from_mini_message(&text)
    }
}
