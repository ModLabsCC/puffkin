#[allow(clippy::wildcard_imports)]
use super::*;

impl BedrockClient {
    pub fn handle_container_close(&self, player: &Arc<Player>, packet: &SContainerClose) {
        if packet.container_id == 0 || packet.container_id == 0xff {
            self.inventory_opened.store(false, Ordering::Relaxed);
        }
        let opens_again = self.confirm_close(player, packet.container_id);
        // The client also confirms the last screen, when the next one can be there already.
        let is_current = packet.container_id == 0xff || packet.container_id == player.screen_id();
        if is_current && !opens_again {
            player.on_handled_screen_closed();
        }

        self.try_enqueue_client_packet(&SContainerClose {
            container_id: packet.container_id,
            container_type: packet.container_type,
            server_initiated_close: false,
        });

        // Sync the cursor (make it empty) to Bedrock client
        self.show_cursor(ItemStack::EMPTY);

        // Sync the inventory content to Bedrock client
        self.show_main_inventory(player);
    }
}
