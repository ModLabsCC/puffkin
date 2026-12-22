//! Built-in server for the Simple Voice Chat mod.

use std::net::SocketAddr;

pub mod registry;

/// Where voice chat listens.
pub struct VoiceBinding {
    pub address: SocketAddr,
    /// Whether the socket also receives query datagrams.
    pub shares_query: bool,
}

/// Decides whether voice and the enabled query service need the same UDP port.
#[must_use]
pub fn voice_binding(voice: SocketAddr, query: Option<SocketAddr>) -> VoiceBinding {
    let Some(query) = query.filter(|query| {
        query.port() == voice.port()
            && query.is_ipv4() == voice.is_ipv4()
            && (query.ip() == voice.ip()
                || query.ip().is_unspecified()
                || voice.ip().is_unspecified())
    }) else {
        return VoiceBinding {
            address: voice,
            shares_query: false,
        };
    };
    VoiceBinding {
        address: if query.ip().is_unspecified() {
            query
        } else {
            voice
        },
        shares_query: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_and_query_share_a_socket_when_their_ports_match() {
        for (voice, query, address, shares_query) in [
            ("0.0.0.0:25565", None, "0.0.0.0:25565", false),
            (
                "0.0.0.0:25565",
                Some("0.0.0.0:25565"),
                "0.0.0.0:25565",
                true,
            ),
            (
                "127.0.0.1:25565",
                Some("0.0.0.0:25565"),
                "0.0.0.0:25565",
                true,
            ),
            (
                "0.0.0.0:25565",
                Some("127.0.0.1:25565"),
                "0.0.0.0:25565",
                true,
            ),
            (
                "127.0.0.1:25565",
                Some("127.0.0.2:25565"),
                "127.0.0.1:25565",
                false,
            ),
            (
                "0.0.0.0:25565",
                Some("0.0.0.0:25566"),
                "0.0.0.0:25565",
                false,
            ),
            ("0.0.0.0:25565", Some("[::]:25565"), "0.0.0.0:25565", false),
        ] {
            let binding = voice_binding(
                voice.parse().unwrap(),
                query.map(|query| query.parse().unwrap()),
            );
            assert_eq!(
                (binding.address.to_string().as_str(), binding.shares_query),
                (address, shares_query),
                "voice {voice}, query {query:?}"
            );
        }
    }
}
