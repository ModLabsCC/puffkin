//! What is in front of the servers and passes on the bytes of the players, if it can lead them to
//! another server.
//!
//! The relay names an address in the PROXY header of each connection. The server sends a [`Switch`]
//! there once the player may go.

use std::{sync::LazyLock, time::Duration};

use base64::prelude::*;
use serde::Serialize;

const LIMIT: Duration = Duration::from_secs(3);

static CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
    puffkin_auth::build_client(|builder| builder.timeout(LIMIT)).unwrap_or_default()
});

#[derive(Serialize)]
struct Switch<'a> {
    host: &'a str,
    port: u16,
    /// What the relay has to send to the server before the bytes of the player, in Base64.
    start: String,
}

/// Asks the relay to lead the connection to another server. Afterwards it closes its side.
pub(super) async fn switch(relay: &str, host: &str, port: u16, start: &[u8]) -> Result<(), String> {
    let switch = Switch {
        host,
        port,
        start: BASE64_STANDARD.encode(start),
    };
    let response = CLIENT.post(relay).json(&switch).send().await;
    response
        .and_then(reqwest::Response::error_for_status)
        .map(|_| ())
        .map_err(|err| err.without_url().to_string())
}
