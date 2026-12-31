use std::sync::Arc;

use puffkin_macros::Event;

use crate::entity::player::Player;

/// What a player started or stopped to do in the voice chat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoiceChatChange {
    /// They can speak and hear now.
    Connected,
    /// They left, lost the connection or turned the voice chat off.
    Disconnected,
    StartedSpeaking,
    StoppedSpeaking,
}

impl VoiceChatChange {
    /// What takes this back.
    #[must_use]
    pub const fn opposite(self) -> Self {
        match self {
            Self::Connected => Self::Disconnected,
            Self::Disconnected => Self::Connected,
            Self::StartedSpeaking => Self::StoppedSpeaking,
            Self::StoppedSpeaking => Self::StartedSpeaking,
        }
    }
}

/// An event that occurs when a player enters or leaves the voice chat, or starts or stops speaking.
///
/// Those of one player come in order.
#[derive(Event, Clone)]
pub struct PlayerVoiceChatEvent {
    pub player: Arc<Player>,
    pub change: VoiceChatChange,
}
