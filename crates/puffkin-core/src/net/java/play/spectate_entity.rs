#[allow(clippy::wildcard_imports)]
use super::*;
use puffkin_protocol::java::server::play::SSpectateEntity;
use puffkin_util::GameMode;

/// Extra reach vanilla allows for a target that moved since the click.
const INTERACTION_RANGE_BUFFER: f64 = 3.0;

impl JavaClient {
    pub fn handle_spectate_entity(&self, player: &Arc<Player>, packet: &SSpectateEntity) {
        if !player.has_client_loaded() {
            return;
        }
        player.update_last_action_time();

        if player.gamemode.load() != GameMode::Spectator {
            return;
        }

        let Some(target_id) = packet.target_entity_id() else {
            return;
        };

        let world = player.world();
        let Some(target) = world.get_entity_or_part(target_id) else {
            return;
        };
        let entity = target.get_entity();
        let block_pos = entity.block_pos.load().0;
        let in_border = world
            .worldborder
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains(f64::from(block_pos.x), f64::from(block_pos.z));
        if in_border
            && player.can_interact_with_entity(target.as_ref(), INTERACTION_RANGE_BUFFER)
            && target.can_hit()
        {
            player.set_camera(entity);
        }
    }
}
