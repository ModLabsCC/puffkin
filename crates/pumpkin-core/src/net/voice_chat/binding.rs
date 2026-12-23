use std::{
    io,
    net::{Ipv4Addr, Ipv6Addr, SocketAddr},
};

use socket2::{Domain, Protocol, Socket, Type};
use tokio::net::UdpSocket;

/// Where voice chat listens.
#[derive(Clone, Copy)]
pub struct VoiceBinding {
    pub address: SocketAddr,
    /// Whether the socket also receives query datagrams.
    pub shares_query: bool,
}

/// Decides whether voice and the enabled query service need the same UDP port.
///
/// Returns `None` if sharing would answer queries on more interfaces than configured.
pub fn voice_binding(voice: SocketAddr, query: Option<SocketAddr>) -> Option<VoiceBinding> {
    let separate = VoiceBinding {
        address: voice,
        shares_query: false,
    };
    let shared = |address| VoiceBinding {
        address,
        shares_query: true,
    };
    let Some(query) = query.filter(|query| query.port() == voice.port()) else {
        return Some(separate);
    };
    if query == voice || covers(query, voice) {
        Some(shared(query))
    } else if !covers(voice, query) {
        Some(separate)
    } else if query.ip().is_unspecified() || query.ip().is_loopback() {
        // `accepts_query` keeps a loopback address private.
        Some(shared(voice))
    } else {
        None
    }
}

/// Whether a socket on the wildcard address `wide` also receives datagrams for `other`.
const fn covers(wide: SocketAddr, other: SocketAddr) -> bool {
    wide.ip().is_unspecified() && (wide.is_ipv6() || other.is_ipv4())
}

/// Whether query, configured for `configured`, may answer `from` on a shared socket.
pub const fn accepts_query(configured: SocketAddr, from: SocketAddr) -> bool {
    !configured.ip().is_loopback() || from.ip().to_canonical().is_loopback()
}

/// Whether clients can use `address` as a host, `host:port` or port. They silently fall back to
/// the address they joined with otherwise.
pub fn is_valid_public_address(address: &str) -> bool {
    let is_port = |port: &str| {
        port.bytes().all(|byte| byte.is_ascii_digit())
            && port.parse::<u16>().is_ok_and(|port| port > 0)
    };
    if is_port(address) {
        return true;
    }
    if let Some(rest) = address.strip_prefix('[') {
        return rest.split_once(']').is_some_and(|(host, port)| {
            host.parse::<Ipv6Addr>().is_ok()
                && (port.is_empty() || port.strip_prefix(':').is_some_and(is_port))
        });
    }
    let (host, port) = address
        .split_once(':')
        .map_or((address, None), |(host, port)| (host, Some(port)));
    // Java wants the last of several labels to start with a letter, except in an IPv4 address.
    let name = host.strip_suffix('.').unwrap_or(host);
    let is_name = name.split('.').all(|label| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    }) && name.rsplit_once('.').map_or_else(
        || !name.bytes().all(|byte| byte.is_ascii_digit()),
        |(_, last)| last.starts_with(|first: char| first.is_ascii_alphabetic()),
    );
    (is_name || host.parse::<Ipv4Addr>().is_ok()) && port.is_none_or(is_port)
}

/// Binds a UDP socket. An IPv6 wildcard also receives IPv4, which Windows leaves off.
pub fn bind(address: SocketAddr) -> io::Result<UdpSocket> {
    let socket = Socket::new(
        Domain::for_address(address),
        Type::DGRAM,
        Some(Protocol::UDP),
    )?;
    if address.is_ipv6() && address.ip().is_unspecified() {
        socket.set_only_v6(false)?;
    }
    socket.set_nonblocking(true)?;
    socket.bind(&address.into())?;
    UdpSocket::from_std(socket.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_and_query_share_a_socket_when_they_would_collide() {
        let shared = |address| Some((address, true));
        let separate = |address| Some((address, false));
        for (voice, query, expected) in [
            ("0.0.0.0:25565", None, separate("0.0.0.0:25565")),
            (
                "0.0.0.0:25565",
                Some("0.0.0.0:25565"),
                shared("0.0.0.0:25565"),
            ),
            (
                "127.0.0.1:25565",
                Some("0.0.0.0:25565"),
                shared("0.0.0.0:25565"),
            ),
            (
                "0.0.0.0:25565",
                Some("127.0.0.1:25565"),
                shared("0.0.0.0:25565"),
            ),
            (
                "127.0.0.1:25565",
                Some("127.0.0.2:25565"),
                separate("127.0.0.1:25565"),
            ),
            (
                "0.0.0.0:25565",
                Some("0.0.0.0:25566"),
                separate("0.0.0.0:25565"),
            ),
            // An IPv6 wildcard also covers IPv4.
            ("[::]:25565", Some("0.0.0.0:25565"), shared("[::]:25565")),
            ("0.0.0.0:25565", Some("[::]:25565"), shared("[::]:25565")),
            ("[::]:25565", Some("127.0.0.1:25565"), shared("[::]:25565")),
            (
                "0.0.0.0:25565",
                Some("[::1]:25565"),
                separate("0.0.0.0:25565"),
            ),
            // Sharing would answer queries on interfaces that the admin left out.
            ("0.0.0.0:25565", Some("192.0.2.1:25565"), None),
            ("[::]:25565", Some("192.0.2.1:25565"), None),
        ] {
            let binding = voice_binding(
                voice.parse().unwrap(),
                query.map(|query| query.parse().unwrap()),
            );
            assert_eq!(
                binding.map(|binding| (binding.address, binding.shares_query)),
                expected.map(|(address, shared)| (address.parse().unwrap(), shared)),
                "voice {voice}, query {query:?}"
            );
        }
    }

    #[test]
    fn local_query_stays_local_on_a_shared_socket() {
        for (configured, from, accepted) in [
            ("127.0.0.1:25565", "127.0.0.1:4000", true),
            ("127.0.0.1:25565", "[::ffff:127.0.0.1]:4000", true),
            ("127.0.0.1:25565", "192.0.2.1:4000", false),
            ("127.0.0.1:25565", "[::ffff:192.0.2.1]:4000", false),
            ("0.0.0.0:25565", "192.0.2.1:4000", true),
        ] {
            assert_eq!(
                accepts_query(configured.parse().unwrap(), from.parse().unwrap()),
                accepted,
                "query on {configured}, asked from {from}"
            );
        }
    }

    #[test]
    fn public_addresses_are_checked_like_the_mod_reads_them() {
        for address in [
            "de.voice.example.com:20425",
            "voice.example.com",
            "voice.example.com.:24454",
            "localhost",
            "203.0.113.7:24454",
            "24454",
            "[2001:db8::1]:24454",
            "[2001:db8::1]",
        ] {
            assert!(is_valid_public_address(address), "{address}");
        }
        for address in [
            "udp://voice.example.com",
            "voice.example.com/",
            "voice.example.com:",
            "voice.example.com:0",
            "voice.example.com:65536",
            "voice.example.com:+1",
            "voice_host.example.com",
            "voice example.com",
            "voice..example.com",
            "voice.example.1a",
            "300.1.1.1",
            "1.2.3",
            ".",
            "2001:db8::1",
            "[2001:db8::1]24454",
            "0",
            "65536",
            ":24454",
        ] {
            assert!(!is_valid_public_address(address), "{address}");
        }
    }
}
