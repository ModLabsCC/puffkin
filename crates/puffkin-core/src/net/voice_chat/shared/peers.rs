//! The servers that share voice channels with this one.

use std::{
    collections::HashMap,
    net::SocketAddr,
    time::{Duration, Instant},
};

use puffkin_protocol::voice_chat::shared::{NetworkSecret, Opener, SharedPacket, claimed_server};

use crate::net::voice_chat::registry::SILENCE;

/// One run of another server.
struct Peer {
    opener: Opener,
    /// Where its packets come from, which can be a relay.
    address: SocketAddr,
    seen: Instant,
    /// When it last said that it hears this server. Nobody else can know the number of this run,
    /// so that also shows that its packets are not a recording.
    confirmed: Option<Instant>,
    /// The channels it wants to hear, and when it last said so.
    wanted: HashMap<u64, Instant>,
}

impl Peer {
    fn is_confirmed(&self, now: Instant) -> bool {
        self.confirmed.is_some_and(|at| is_recent(at, now))
    }

    fn wants(&self, channels: &[u64], now: Instant) -> bool {
        let wants = |channel| (self.wanted.get(channel)).is_some_and(|at| is_recent(*at, now));
        self.is_confirmed(now) && channels.iter().any(wants)
    }
}

/// How often to repeat everything, so that several packets in a row can get lost.
pub const REPEAT: Duration = Duration::from_secs(2);

fn is_recent(at: Instant, now: Instant) -> bool {
    now.saturating_duration_since(at) < SILENCE
}

/// What a packet of another server means.
#[derive(Debug, PartialEq, Eq)]
pub enum Arrival {
    /// Nothing to do.
    Nothing,
    /// The server does not know this one yet, or only since now.
    Answer { is_connected: bool },
    /// Members or a voice of a server.
    Packet { server: u64, packet: SharedPacket },
    /// The sender does not know the secret, or the packet is broken.
    Unreadable,
}

/// Everybody who has sent something lately, and where the configured servers are.
#[derive(Default)]
pub struct Peers {
    /// The number of this server.
    own: u64,
    configured: Vec<SocketAddr>,
    servers: HashMap<u64, Peer>,
}

impl Peers {
    pub fn new(own: u64) -> Self {
        Self {
            own,
            ..Self::default()
        }
    }

    pub fn set_configured(&mut self, addresses: Vec<SocketAddr>) {
        self.configured = addresses;
    }

    pub fn receive(
        &mut self,
        secret: &NetworkSecret,
        datagram: &[u8],
        from: SocketAddr,
        now: Instant,
    ) -> Arrival {
        let Some(server) = claimed_server(datagram) else {
            return Arrival::Nothing;
        };
        // A relay can send the packets of a server back to it.
        if server == self.own {
            return Arrival::Nothing;
        }
        let Some(peer) = self.servers.get_mut(&server) else {
            return self.meet(secret, server, datagram, from, now);
        };
        let Some(packet) = peer.opener.open(datagram) else {
            return Arrival::Nothing;
        };
        peer.address = from;
        peer.seen = now;
        let was_confirmed = peer.is_confirmed(now);
        let SharedPacket::Hello { wanted, heard } = packet else {
            return if was_confirmed {
                Arrival::Packet { server, packet }
            } else {
                Arrival::Nothing
            };
        };
        peer.wanted
            .extend(wanted.into_iter().map(|channel| (channel, now)));
        if heard.contains(&self.own) {
            peer.confirmed = Some(now);
        }
        if was_confirmed || peer.confirmed.is_none() {
            return Arrival::Nothing;
        }
        Arrival::Answer { is_connected: true }
    }

    fn meet(
        &mut self,
        secret: &NetworkSecret,
        server: u64,
        datagram: &[u8],
        from: SocketAddr,
        now: Instant,
    ) -> Arrival {
        let Some(mut opener) = Opener::new(secret, server) else {
            return Arrival::Unreadable;
        };
        let Some(packet) = opener.open(datagram) else {
            return Arrival::Unreadable;
        };
        let mut peer = Peer {
            opener,
            address: from,
            seen: now,
            confirmed: None,
            wanted: HashMap::new(),
        };
        if let SharedPacket::Hello { wanted, heard } = packet {
            peer.wanted = wanted.into_iter().map(|channel| (channel, now)).collect();
            peer.confirmed = heard.contains(&self.own).then_some(now);
        }
        let is_connected = peer.confirmed.is_some();
        self.servers.insert(server, peer);
        Arrival::Answer { is_connected }
    }

    /// The numbers of all servers this one hears.
    pub fn heard(&self) -> Vec<u64> {
        self.servers.keys().copied().collect()
    }

    /// Where every server is, once for each address.
    pub fn addresses(&self) -> Vec<SocketAddr> {
        let found = self.servers.values().map(|peer| peer.address);
        once(self.configured.iter().copied().chain(found))
    }

    /// Where the servers are that know this one.
    pub fn connected(&self, now: Instant) -> Vec<SocketAddr> {
        let peers = self.servers.values().filter(|peer| peer.is_confirmed(now));
        once(peers.map(|peer| peer.address))
    }

    /// Where somebody listens in one of these channels.
    pub fn listening(&self, channels: &[u64], now: Instant) -> Vec<SocketAddr> {
        let peers = self
            .servers
            .values()
            .filter(|peer| peer.wants(channels, now));
        once(peers.map(|peer| peer.address))
    }

    /// Forgets those who are silent, and returns where nobody is anymore.
    pub fn expire(&mut self, now: Instant) -> Vec<SocketAddr> {
        let mut gone = Vec::new();
        self.servers.retain(|_, peer| {
            peer.wanted.retain(|_, at| is_recent(*at, now));
            let stays = is_recent(peer.seen, now);
            if !stays && peer.confirmed.is_some() {
                gone.push(peer.address);
            }
            stays
        });
        let is_empty = |address: &SocketAddr| {
            let mut peers = self.servers.values();
            !peers.any(|peer| peer.address == *address)
        };
        once(gone.into_iter().filter(is_empty))
    }
}

fn once(addresses: impl Iterator<Item = SocketAddr>) -> Vec<SocketAddr> {
    let mut addresses: Vec<_> = addresses.collect();
    addresses.sort_unstable();
    addresses.dedup();
    addresses
}

#[cfg(test)]
mod tests {
    use puffkin_protocol::voice_chat::shared::Sealer;
    use uuid::Uuid;

    use super::*;

    const ANSWER: Arrival = Arrival::Answer {
        is_connected: false,
    };
    const CONNECTED: Arrival = Arrival::Answer { is_connected: true };

    struct Network {
        secret: NetworkSecret,
        /// The other server.
        sealer: Sealer,
        peers: Peers,
        start: Instant,
    }

    impl Network {
        fn new() -> Self {
            let secret = NetworkSecret::new("secret");
            Self {
                sealer: Sealer::new(&secret).unwrap(),
                secret,
                peers: Peers::new(1),
                start: Instant::now(),
            }
        }

        fn at(&self, seconds: u64) -> Instant {
            self.start + Duration::from_secs(seconds)
        }

        fn receive(&mut self, seconds: u64, packet: &SharedPacket) -> Arrival {
            let datagram = self.sealer.seal(packet).unwrap();
            let now = self.at(seconds);
            self.peers.receive(&self.secret, &datagram, address(2), now)
        }
    }

    fn address(host: u8) -> SocketAddr {
        SocketAddr::from(([10, 0, 0, host], 24455))
    }

    fn hello(wanted: &[u64], heard: &[u64]) -> SharedPacket {
        SharedPacket::Hello {
            wanted: wanted.to_vec(),
            heard: heard.to_vec(),
        }
    }

    fn voice() -> SharedPacket {
        SharedPacket::Voice {
            channels: vec![7],
            speaker: Uuid::from_bytes([1; 16]),
            sequence: 0,
            audio: vec![1],
        }
    }

    #[test]
    fn only_a_server_that_hears_this_one_is_heard() {
        let mut network = Network::new();
        network.peers.set_configured(vec![address(2), address(3)]);
        assert_eq!(network.receive(0, &hello(&[7], &[])), ANSWER);
        assert_eq!(network.receive(0, &voice()), Arrival::Nothing);
        assert!(network.peers.connected(network.start).is_empty());
        assert!(network.peers.listening(&[7], network.start).is_empty());

        assert_eq!(network.receive(1, &hello(&[], &[5, 1])), CONNECTED);
        assert_eq!(network.receive(1, &hello(&[], &[1])), Arrival::Nothing);
        let (server, packet) = (network.sealer.server(), voice());
        assert_eq!(
            network.receive(1, &voice()),
            Arrival::Packet { server, packet }
        );
        assert_eq!(network.peers.heard(), [server]);
        assert_eq!(network.peers.addresses(), [address(2), address(3)]);
        assert_eq!(network.peers.connected(network.at(1)), [address(2)]);
        assert_eq!(
            network.peers.listening(&[6, 7], network.at(1)),
            [address(2)]
        );
        assert!(network.peers.listening(&[6], network.at(1)).is_empty());
        // It has not wanted this channel for too long.
        assert!(network.peers.listening(&[7], network.at(10)).is_empty());
        assert!(network.peers.expire(network.at(10)).is_empty());
        assert_eq!(network.peers.heard(), [server]);
        assert_eq!(network.peers.expire(network.at(11)), [address(2)]);
        assert!(network.peers.heard().is_empty());
    }

    #[test]
    fn strangers_and_the_own_packets_change_nothing() {
        let mut network = Network::new();
        let stranger = Sealer::new(&NetworkSecret::new("another")).unwrap();
        let datagram = stranger.seal(&hello(&[7], &[1])).unwrap();
        let (from, now) = (address(4), network.start);
        let peers = &mut network.peers;
        assert_eq!(
            peers.receive(&network.secret, &datagram, from, now),
            Arrival::Unreadable
        );
        assert_eq!(
            peers.receive(&network.secret, b"GET / HTTP/1.1", from, now),
            Arrival::Nothing
        );
        *peers = Peers::new(network.sealer.server());
        assert_eq!(network.receive(0, &hello(&[7], &[1])), Arrival::Nothing);
        assert!(network.peers.addresses().is_empty());
    }
}
