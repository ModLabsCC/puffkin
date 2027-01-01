//! Wire formats spoken by clients with the Simple Voice Chat mod.

pub mod channel;
pub mod datagram;
pub mod shared;

/// Version sent by 2.6.x clients. Other versions use a different wire format.
pub const COMPATIBILITY_VERSION: i32 = 20;

/// Largest Opus packet a client may send.
pub const MAX_AUDIO_SIZE: usize = 1275;

/// How a group exchanges audio with players outside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupType {
    /// Members hear nearby players, but only members hear them.
    Normal,
    /// Members and nearby players hear each other.
    Open,
    /// Members and nearby players do not hear each other.
    Isolated,
}

impl GroupType {
    const fn from_id(id: i16) -> Self {
        match id {
            1 => Self::Open,
            2 => Self::Isolated,
            _ => Self::Normal,
        }
    }

    const fn id(self) -> i16 {
        match self {
            Self::Normal => 0,
            Self::Open => 1,
            Self::Isolated => 2,
        }
    }
}
