pub mod discovery;
mod endpoint;
mod ice_router;
pub mod ice_socket;
mod identity;
mod peer;
mod session;
mod state;

pub use endpoint::NetherNetListener;
pub use ice_socket::IceSocket;
pub use identity::load_or_create_identity_key;
pub use session::MAX_FRAME_SIZE;
pub use session::NetherNetSession;

#[cfg(test)]
pub(crate) use scoreboard_tests::test_client;

#[cfg(test)]
pub(crate) async fn test_packets(client: &super::BedrockClient) -> Vec<bytes::Bytes> {
    let mut packets = Vec::new();
    let mut guard = client.outgoing_packet_queue_recv.lock().await;
    let queue = guard.as_mut().unwrap();
    while let Ok(packet) = queue.try_recv() {
        packets.push(packet.data);
    }
    packets
}
