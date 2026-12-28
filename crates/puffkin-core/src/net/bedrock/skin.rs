//! The skins that Bedrock clients send.

use super::BedrockClient;
use crate::entity::player::Player;
use base64::prelude::*;
use puffkin_protocol::bedrock::{
    client::{
        MAX_SKIN_PARTS, PersonaPiece, PieceTintColor, Skin, SkinAnimation, player_list::parse_color,
    },
    server::{login::ClientData, player_skin::SPlayerSkin},
};
use serde::de::IgnoredAny;
use serde_json::Value;
use std::{sync::Arc, time::Duration};
use tracing::debug;
use uuid::Uuid;

/// More than a client can put into its login. Everyone who sees the player gets the skin, and a
/// client with too much waiting for it is disconnected.
const MAX_SHOWN_BYTES: usize = 4 * 1024 * 1024;
const MAX_RESOURCE_PATCH_BYTES: usize = 32767;
const MAX_JSON_DEPTH: u32 = 64;

/// Collects the skins of a player who tries several.
const SKIN_CHANGE_DELAY: Duration = Duration::from_millis(250);
const SKIN_CHANGE_COOLDOWN: Duration = Duration::from_secs(5);

/// Proves to the skin API that a skin belongs to a player. These are credentials, so they are
/// never logged or stored.
pub struct SkinLogin {
    pub xuid: String,
    /// The player's signed identity.
    pub token: String,
    /// The token with the skin, signed by the player's client.
    pub client_data: String,
}

#[derive(Default)]
pub(super) struct SkinChanges {
    latest: Option<Skin>,
    waiting: bool,
}

impl BedrockClient {
    /// The skin from the login, unless other clients could not load it.
    pub(crate) fn login_skin(&self) -> Option<Skin> {
        let client_data = self.client_data.load();
        let skin = skin_from_login((**client_data).as_ref()?).filter(is_loadable);
        if skin.is_none() {
            debug!(
                "Bedrock client {} logged in with an invalid skin",
                self.address
            );
        }
        skin
    }

    /// Shows the new skin to everyone. Each one goes to all players, so a client that sends more
    /// of them only gets its latest shown.
    pub(crate) fn handle_player_skin(self: &Arc<Self>, player: &Arc<Player>, packet: SPlayerSkin) {
        {
            let mut changes = self.lock_skin_changes();
            changes.latest = Some(packet.skin);
            if std::mem::replace(&mut changes.waiting, true) {
                return;
            }
        }
        let client = self.clone();
        let player = player.clone();
        self.spawn_task(async move {
            let mut delay = SKIN_CHANGE_DELAY;
            loop {
                tokio::time::sleep(delay).await;
                let mut skin = {
                    let mut changes = client.lock_skin_changes();
                    let Some(skin) = changes.latest.take() else {
                        changes.waiting = false;
                        return;
                    };
                    skin
                };
                if let Some(own) = player.own_bedrock_skin() {
                    skin.play_fab_id.clone_from(&own.play_fab_id);
                }
                // As in the login, the player does not decide about these.
                skin.is_trusted = true;
                skin.override_appearance = false;
                if is_loadable(&skin) {
                    player.change_own_bedrock_skin(skin).await;
                } else {
                    debug!("{} changed to an invalid skin", player.gameprofile.name);
                }
                delay = SKIN_CHANGE_COOLDOWN;
            }
        });
    }

    fn lock_skin_changes(&self) -> std::sync::MutexGuard<'_, SkinChanges> {
        self.skin_changes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

fn skin_from_login(data: &ClientData) -> Option<Skin> {
    let decode = |text: &str| BASE64_STANDARD.decode(text).ok();
    let size = |size: i32| u32::try_from(size).ok();
    Some(Skin {
        skin_id: data.skin_id.clone(),
        play_fab_id: data.play_fab_id.clone(),
        resource_patch: decode(&data.skin_resource_patch)?,
        image_width: size(data.skin_image_width)?,
        image_height: size(data.skin_image_height)?,
        skin_data: decode(&data.skin_data)?,
        animations: data
            .animated_image_data
            .iter()
            .map(|animation| {
                Some(SkinAnimation {
                    image_width: size(animation.image_width)?,
                    image_height: size(animation.image_height)?,
                    image_data: decode(&animation.image)?,
                    animation_type: size(animation.animation_type)?,
                    frames: animation.frames as f32,
                    expression_type: size(animation.animation_expression)?,
                })
            })
            .collect::<Option<_>>()?,
        cape_width: size(data.cape_image_width)?,
        cape_height: size(data.cape_image_height)?,
        cape_data: decode(&data.cape_data)?,
        geometry_data: decode(&data.skin_geometry)?,
        animation_data: decode(&data.skin_animation_data)?,
        geometry_data_engine_version: decode(&data.skin_geometry_version)?,
        cape_id: data.cape_id.clone(),
        full_id: format!("{}{}", data.skin_id, data.cape_id),
        arm_size: data.arm_size.clone(),
        skin_color: data.skin_colour.clone(),
        persona_pieces: data
            .persona_pieces
            .iter()
            .map(|piece| PersonaPiece {
                piece_id: piece.piece_id.clone(),
                piece_type: PersonaPiece::type_from_login(&piece.piece_type),
                pack_id: Uuid::parse_str(&piece.pack_id).unwrap_or_default(),
                is_default: piece.is_default,
                product_id: piece.product_id.clone(),
            })
            .collect(),
        piece_tint_colors: data
            .piece_tint_colours
            .iter()
            .map(|tint| PieceTintColor {
                piece_type: tint.piece_type.clone(),
                colors: std::array::from_fn(|i| parse_color(&tint.colours[i])),
            })
            .collect(),
        is_premium: data.premium_skin,
        is_persona: data.persona_skin,
        persona_cape_on_classic: data.cape_on_classic_skin,
        is_primary_user: false,
        override_appearance: false,
        is_trusted: true,
        profile_hash: String::new(),
    })
}

/// Whether other clients can load the skin. A malformed one could disconnect them.
fn is_loadable(skin: &Skin) -> bool {
    let animation_bytes: usize = skin.animations.iter().map(|a| a.image_data.len()).sum();
    let bytes = skin.skin_data.len()
        + skin.cape_data.len()
        + skin.geometry_data.len()
        + skin.animation_data.len()
        + animation_bytes;
    !skin.skin_id.trim().is_empty()
        && skin.image_width >= 64
        && skin.image_height >= 32
        && skin.has_valid_images()
        && bytes <= MAX_SHOWN_BYTES
        && skin.animations.len() <= MAX_SKIN_PARTS
        && skin.persona_pieces.len() <= MAX_SKIN_PARTS
        && skin.piece_tint_colors.len() <= MAX_SKIN_PARTS
        && skin.resource_patch.len() <= MAX_RESOURCE_PATCH_BYTES
        && serde_json::from_slice::<Value>(&skin.resource_patch)
            .is_ok_and(|patch| patch["geometry"]["default"].is_string())
        && is_shallow(&skin.resource_patch)
        && (skin.geometry_data.is_empty()
            || std::str::from_utf8(&skin.geometry_data)
                .is_ok_and(|json| serde_json::from_str::<IgnoredAny>(json).is_ok())
                && is_shallow(&skin.geometry_data))
        && std::str::from_utf8(&skin.geometry_data_engine_version).is_ok()
        && std::str::from_utf8(&skin.animation_data).is_ok()
}

/// Whether valid JSON is not nested deeper than clients can parse.
fn is_shallow(json: &[u8]) -> bool {
    let mut depth = 0u32;
    let mut in_string = false;
    let mut escaped = false;
    json.iter().all(|byte| {
        if in_string {
            in_string = escaped || *byte != b'"';
            escaped = !escaped && *byte == b'\\';
        } else {
            match byte {
                b'"' => in_string = true,
                b'[' | b'{' => depth += 1,
                b']' | b'}' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        depth <= MAX_JSON_DEPTH
    })
}

#[cfg(test)]
mod tests {
    use super::{Skin, is_loadable};

    #[test]
    fn skins_that_could_disconnect_others_are_not_shown() {
        let nested = |depth| format!("{}{}", "[".repeat(depth), "]".repeat(depth)).into_bytes();
        let geometry = |json: &[u8]| {
            let mut skin = Skin::steve();
            skin.geometry_data = json.to_vec();
            skin
        };
        assert!(is_loadable(&Skin::steve()));
        // Classic skins refer to the geometry that every client has.
        assert!(is_loadable(&geometry(b"null\n")));
        assert!(is_loadable(&geometry(&nested(64))));
        assert!(is_loadable(&geometry(
            format!(r#"["\"{}"]"#, "[".repeat(100)).as_bytes()
        )));
        assert!(!is_loadable(&geometry(&nested(65))));
        assert!(!is_loadable(&geometry(b"{\"bones\":")));
        assert!(!is_loadable(&geometry(b"\"\xff\"")));

        let mut without_default = Skin::steve();
        without_default.resource_patch = br#"{"geometry":{}}"#.to_vec();
        assert!(!is_loadable(&without_default));
    }
}
