#[allow(clippy::wildcard_imports)]
use super::*;

impl PendingConnection {
    pub async fn handle_login_cookie_response(&mut self, packet: &SLoginCookieResponse<'_>) {
        debug!(
            "Received cookie_response[login]: key: \"{}\", payload_length: \"{:?}\"",
            packet.key,
            packet.payload.as_ref().map(|p| p.len())
        );
        if packet.key == PACK_COOKIE
            && std::mem::take(&mut self.awaiting_pack_cookie)
            && let Some(cookie) = packet.payload
            && let Some(packs) = read_pack_cookie(
                cookie,
                &self.server_address,
                self.server_port,
                self.version.load(),
            )
            .await
        {
            self.resource_packs = packs;
            self.has_unknown_packs = false;
        }
    }
}
