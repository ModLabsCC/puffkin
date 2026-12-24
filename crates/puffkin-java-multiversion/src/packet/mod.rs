use puffkin_util::version::JavaMinecraftVersion;

#[cfg(test)]
mod parity;
pub mod translator;

/// Whether the client's packets are the current ones, except for `SET_GAME_RULE`, which clients send:
/// 26.4.1 changed nothing else.
#[must_use]
pub const fn shares_current_layouts(version: JavaMinecraftVersion) -> bool {
    version as usize >= JavaMinecraftVersion::V_26_4 as usize
}
