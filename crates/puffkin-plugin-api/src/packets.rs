//! Look at packets, change them and stop them
//!
//! ```rust,ignore
//! // The server does not wait for this one
//! context.on_packet_received::<java_packets::SRenameItem>(async |player, packet| {
//!     tracing::info!("{} types {}", player.get_name(), packet.item_name);
//! });
//!
//! // It waits for this one, which can change the packet
//! context.on_packet_sent_mut::<java_packets::CSetExperience>(async |_player, packet| {
//!     packet.level = 100;
//! });
//! ```
//!
//! The server calls the plugin only for the kinds of packets that it listens to. So listening to a rare
//! packet costs next to nothing, however many players there are
//!
//! # Java and Bedrock
//!
//! The two editions have packets of their own, in [`java_packets`] and [`bedrock_packets`]. Those that
//! the server sends start with a `C`, those that it receives with an `S`. Something that has to work
//! for both needs a listener for each
//!
//! Java packets are always the ones of the newest version, also for older clients. The server
//! translates them afterwards
//!
//! # Packets without a type
//!
//! Some packets, such as chunks, are only there as bytes. [`on_raw_sent`] and [`on_raw_received`]
//! take the names of Java packets and the numbers of Bedrock packets
//!
//! # Texts
//!
//! A text in a packet is JSON. Plain text works as well when you change it
//!
//! # Only while they are playing
//!
//! Listeners get the packets of players in the world, not those of the login before it. The packets
//! that a plugin sends count too, except for those from [`send_after`](PacketMut::send_after)

use std::{
    marker::PhantomData,
    ops::{Deref, DerefMut},
};

pub use crate::host::{event::RawPacket, packet_listeners::PacketKind};
use crate::{
    Context, Player, Result, bedrock_packets,
    events::{self, Event, EventPriority},
    host::{
        event::{
            ClientboundPacket, NewReceivedPacket, NewSentPacket, ReceivedPacketChange,
            SentPacketChange, ServerboundPacket,
        },
        packet_listeners::{self as host, PacketDirection},
    },
    java_packets,
};

/// From the server to the client
pub struct Sent;

/// From the client to the server
pub struct Received;

/// A packet of [`java_packets`] or [`bedrock_packets`] that goes in the direction `D`
pub trait Packet<D: Direction>: Sized + 'static {
    #[doc(hidden)]
    fn kind() -> PacketKind;
    #[doc(hidden)]
    fn from_packet(packet: D::Packet) -> Option<Self>;
    #[doc(hidden)]
    fn into_packet(self) -> D::Packet;
}

/// [`Sent`] or [`Received`]
pub trait Direction: sealed::Direction {}

impl Direction for Sent {}
impl Direction for Received {}

mod sealed {
    use super::{Event, NewSentPacket, PacketDirection, Player, RawPacket, Result};

    pub trait Direction: 'static {
        /// The packets of both editions
        type Packet;

        const DIRECTION: PacketDirection;

        fn read(event: &Event) -> Result<(Player, Self::Packet), ()>;

        fn change(
            event: &Event,
            cancel: bool,
            replacement: Option<NewPacket<Self::Packet>>,
            after: Vec<NewSentPacket>,
        ) -> Result<()>;
    }

    pub enum NewPacket<P> {
        Typed(P),
        Raw(RawPacket),
    }
}

use sealed::NewPacket;

impl sealed::Direction for Sent {
    type Packet = ClientboundPacket;

    const DIRECTION: PacketDirection = PacketDirection::Sent;

    fn read(event: &Event) -> Result<(Player, ClientboundPacket), ()> {
        event.sent_packet()
    }

    fn change(
        event: &Event,
        cancel: bool,
        replacement: Option<NewPacket<ClientboundPacket>>,
        after: Vec<NewSentPacket>,
    ) -> Result<()> {
        event.change_sent_packet(&SentPacketChange {
            cancel,
            replacement: replacement.map(|packet| match packet {
                NewPacket::Typed(packet) => NewSentPacket::Typed(packet),
                NewPacket::Raw(packet) => NewSentPacket::Raw(packet),
            }),
            after,
        })
    }
}

impl sealed::Direction for Received {
    type Packet = ServerboundPacket;

    const DIRECTION: PacketDirection = PacketDirection::Received;

    fn read(event: &Event) -> Result<(Player, ServerboundPacket), ()> {
        event.received_packet()
    }

    fn change(
        event: &Event,
        cancel: bool,
        replacement: Option<NewPacket<ServerboundPacket>>,
        _after: Vec<NewSentPacket>,
    ) -> Result<()> {
        event.change_received_packet(&ReceivedPacketChange {
            cancel,
            replacement: replacement.map(|packet| match packet {
                NewPacket::Typed(packet) => NewReceivedPacket::Typed(packet),
                NewPacket::Raw(packet) => NewReceivedPacket::Raw(packet),
            }),
        })
    }
}

macro_rules! packet_kinds {
    (
        $direction:ident, $edition:ident, $packets:ident::$any:ident;
        $($packet:ident => $key:expr;)+
    ) => {
        $(impl Packet<$direction> for $packets::$packet {
            fn kind() -> PacketKind {
                PacketKind::$edition($key.into())
            }

            fn from_packet(packet: $any) -> Option<Self> {
                match packet {
                    $any::$edition($packets::$any::$packet(packet)) => Some(packet),
                    _ => None,
                }
            }

            fn into_packet(self) -> $any {
                $any::$edition($packets::$any::$packet(self))
            }
        })+
    };
}

mod kinds;

/// A packet that a listener may change
///
/// It reads and writes like the packet itself. The server only gets it back if something in it was
/// borrowed mutably
pub struct PacketMut<P, D> {
    packet: P,
    is_changed: bool,
    is_cancelled: bool,
    after: Vec<NewSentPacket>,
    _direction: PhantomData<fn() -> D>,
}

impl<P, D: Direction> PacketMut<P, D> {
    const fn new(packet: P) -> Self {
        Self {
            packet,
            is_changed: false,
            is_cancelled: false,
            after: Vec::new(),
            _direction: PhantomData,
        }
    }

    /// Stops the packet. A client does not see it, and the server does not act on it
    pub const fn cancel(&mut self) {
        self.is_cancelled = true;
    }

    /// Gives the packet back to the server if the listener did something with it
    fn finish(
        self,
        event: &Event,
        name: impl FnOnce() -> String,
        into_new: impl FnOnce(P) -> NewPacket<D::Packet>,
    ) {
        if !self.is_changed && !self.is_cancelled && self.after.is_empty() {
            return;
        }
        let replacement = self.is_changed.then(|| into_new(self.packet));
        if let Err(reason) = D::change(event, self.is_cancelled, replacement, self.after) {
            tracing::warn!("A change to the packet {} was lost: it {reason}", name());
        }
    }
}

impl<P> PacketMut<P, Sent> {
    /// Sends another packet right after this one, even if this one is [cancelled](Self::cancel)
    ///
    /// It has to be one of the same edition. No listener sees it
    pub fn send_after(&mut self, packet: impl Packet<Sent>) {
        self.after.push(NewSentPacket::Typed(packet.into_packet()));
    }

    /// Like [`send_after`](Self::send_after), for a packet as bytes
    pub fn send_raw_after(&mut self, packet: RawPacket) {
        self.after.push(NewSentPacket::Raw(packet));
    }
}

impl<P, D> Deref for PacketMut<P, D> {
    type Target = P;

    fn deref(&self) -> &P {
        &self.packet
    }
}

impl<P, D> DerefMut for PacketMut<P, D> {
    fn deref_mut(&mut self) -> &mut P {
        self.is_changed = true;
        &mut self.packet
    }
}

/// A running listener
///
/// It runs until it is [removed](Self::remove) or the plugin unloads, also if this handle is dropped
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PacketListener(u32);

impl PacketListener {
    /// Listens only to the packets of these players, who take the place of all before them
    ///
    /// A player who leaves is taken off the list and has to be [included](Self::include) again when
    /// they come back
    ///
    /// ```rust,ignore
    /// let listener = packets::on_sent::<java_packets::CSetHealth>(watch_health);
    /// listener.only_for(&[]);
    /// // As soon as somebody opens the menu
    /// listener.include(&player);
    /// ```
    pub fn only_for(self, players: &[&Player]) {
        host::set_players(self.0, Some(players));
    }

    /// Listens to the packets of all players again
    pub fn for_everyone(self) {
        host::set_players(self.0, None);
    }

    /// Listens to this player too. Changes nothing for a listener that has all players anyway
    pub fn include(self, player: &Player) {
        host::include_player(self.0, player);
    }

    /// Does not listen to this player anymore. Changes nothing for a listener that has all players
    pub fn exclude(self, player: &Player) {
        host::exclude_player(self.0, player);
    }

    /// Stops listening for good
    pub fn remove(self) {
        events::unregister_event_handler(self.0);
    }
}

/// Like [`Context::on_packet_sent`], for a listener that starts later
pub fn on_sent<P: Packet<Sent>>(
    handler: impl AsyncFn(Player, P) + Send + Sync + 'static,
) -> PacketListener {
    watch(handler)
}

/// Like [`Context::on_packet_sent_mut`], for a listener that starts later
pub fn on_sent_mut<P: Packet<Sent>>(
    handler: impl AsyncFn(Player, &mut PacketMut<P, Sent>) + Send + Sync + 'static,
) -> PacketListener {
    edit(handler)
}

/// Like [`Context::on_packet_received`], for a listener that starts later
pub fn on_received<P: Packet<Received>>(
    handler: impl AsyncFn(Player, P) + Send + Sync + 'static,
) -> PacketListener {
    watch(handler)
}

/// Like [`Context::on_packet_received_mut`], for a listener that starts later
pub fn on_received_mut<P: Packet<Received>>(
    handler: impl AsyncFn(Player, &mut PacketMut<P, Received>) + Send + Sync + 'static,
) -> PacketListener {
    edit(handler)
}

/// Listens to the bytes of packets that the server sends, and can change them
///
/// Java packets have the vanilla name without `minecraft:`, Bedrock packets their number. Fails with
/// the name of a packet that does not exist
///
/// ```rust,ignore
/// let chunks = [PacketKind::Java("level_chunk_with_light".into()), PacketKind::Bedrock(58)];
/// packets::on_raw_sent(&chunks, async |player, packet| {
///     tracing::info!("{} gets {} bytes", player.get_name(), packet.payload.len());
/// })?;
/// ```
pub fn on_raw_sent(
    kinds: &[PacketKind],
    handler: impl AsyncFn(Player, &mut PacketMut<RawPacket, Sent>) + Send + Sync + 'static,
) -> Result<PacketListener> {
    edit_raw(kinds, handler)
}

/// Listens to the bytes of packets that the server receives, and can change them
///
/// It takes the same names and numbers as [`on_raw_sent`]
pub fn on_raw_received(
    kinds: &[PacketKind],
    handler: impl AsyncFn(Player, &mut PacketMut<RawPacket, Received>) + Send + Sync + 'static,
) -> Result<PacketListener> {
    edit_raw(kinds, handler)
}

fn watch<D: Direction, P: Packet<D>>(
    handler: impl AsyncFn(Player, P) + Send + Sync + 'static,
) -> PacketListener {
    listen_to_type::<D, P>(false, async move |event| {
        if let Some((player, packet)) = read::<D, P>(event) {
            handler(player, packet).await;
        }
    })
}

fn edit<D: Direction, P: Packet<D>>(
    handler: impl AsyncFn(Player, &mut PacketMut<P, D>) + Send + Sync + 'static,
) -> PacketListener {
    listen_to_type::<D, P>(true, async move |event| {
        if let Some((player, packet)) = read::<D, P>(event) {
            let mut packet = PacketMut::new(packet);
            handler(player, &mut packet).await;
            let into_new = |packet: P| NewPacket::Typed(packet.into_packet());
            packet.finish(event, || format!("{:?}", P::kind()), into_new);
        }
    })
}

fn edit_raw<D: Direction>(
    kinds: &[PacketKind],
    handler: impl AsyncFn(Player, &mut PacketMut<RawPacket, D>) + Send + Sync + 'static,
) -> Result<PacketListener> {
    listen(D::DIRECTION, kinds, true, async move |event| {
        if let Ok((player, packet)) = event.packet_bytes() {
            let id = packet.packet_id;
            let mut packet = PacketMut::new(packet);
            handler(player, &mut packet).await;
            packet.finish(event, || id.to_string(), NewPacket::Raw);
        }
    })
}

fn read<D: Direction, P: Packet<D>>(event: &Event) -> Option<(Player, P)> {
    let Ok((player, packet)) = D::read(event) else {
        tracing::warn!("The server could not read the packet {:?}", P::kind());
        return None;
    };
    Some((player, P::from_packet(packet)?))
}

fn listen_to_type<D: Direction, P: Packet<D>>(
    blocking: bool,
    handler: impl AsyncFn(&Event) + Send + Sync + 'static,
) -> PacketListener {
    let listener = listen(D::DIRECTION, &[P::kind()], blocking, handler);
    listener.unwrap_or_else(|name| {
        // The server is for another version of the game
        tracing::warn!("This server has no packet {name} to listen to");
        PacketListener(u32::MAX)
    })
}

fn listen(
    direction: PacketDirection,
    kinds: &[PacketKind],
    blocking: bool,
    handler: impl AsyncFn(&Event) + Send + Sync + 'static,
) -> Result<PacketListener> {
    let id = events::register_raw(handler);
    if let Err(name) = host::listen(id, direction, kinds, EventPriority::Normal, blocking) {
        events::unregister_event_handler(id);
        return Err(name);
    }
    Ok(PacketListener(id))
}

impl Context {
    /// Calls a closure for every packet of one kind that the server sends
    ///
    /// The server does not wait for it. To change or cancel packets, use
    /// [`on_packet_sent_mut`](Self::on_packet_sent_mut)
    ///
    /// ```rust,ignore
    /// context.on_packet_sent::<java_packets::CSetEntityMetadata>(async |player, packet| {
    ///     tracing::info!("{} hears about {}", player.get_name(), packet.entity_id);
    /// });
    /// ```
    pub fn on_packet_sent<P: Packet<Sent>>(
        &self,
        handler: impl AsyncFn(Player, P) + Send + Sync + 'static,
    ) -> PacketListener {
        on_sent(handler)
    }

    /// Calls a closure that can change, cancel or follow up every packet of one kind that the server
    /// sends
    ///
    /// The packets of the player wait for the closure, so it should be quick
    ///
    /// ```rust,ignore
    /// // Nobody sees a hurt entity tilt
    /// context.on_packet_sent_mut::<java_packets::CHurtAnimation>(async |_player, packet| {
    ///     packet.cancel();
    /// });
    /// ```
    pub fn on_packet_sent_mut<P: Packet<Sent>>(
        &self,
        handler: impl AsyncFn(Player, &mut PacketMut<P, Sent>) + Send + Sync + 'static,
    ) -> PacketListener {
        on_sent_mut(handler)
    }

    /// Calls a closure for every packet of one kind that the server receives
    ///
    /// The server does not wait for it. To change or cancel packets, use
    /// [`on_packet_received_mut`](Self::on_packet_received_mut)
    ///
    /// ```rust,ignore
    /// context.on_packet_received::<java_packets::SRenameItem>(async |player, packet| {
    ///     tracing::info!("{} types {}", player.get_name(), packet.item_name);
    /// });
    /// ```
    pub fn on_packet_received<P: Packet<Received>>(
        &self,
        handler: impl AsyncFn(Player, P) + Send + Sync + 'static,
    ) -> PacketListener {
        on_received(handler)
    }

    /// Calls a closure that can change or cancel every packet of one kind that the server receives
    ///
    /// The tick of the server waits for the closure, so it should be quick
    ///
    /// ```rust,ignore
    /// context.on_packet_received_mut::<java_packets::SPlayerInput>(async |player, packet| {
    ///     if is_frozen(&player) {
    ///         packet.cancel();
    ///     }
    /// });
    /// ```
    pub fn on_packet_received_mut<P: Packet<Received>>(
        &self,
        handler: impl AsyncFn(Player, &mut PacketMut<P, Received>) + Send + Sync + 'static,
    ) -> PacketListener {
        on_received_mut(handler)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn experience() -> PacketMut<java_packets::CSetExperience, Sent> {
        PacketMut::new(java_packets::CSetExperience {
            progress: 0.5,
            level: 3,
            total_experience: 40,
        })
    }

    #[test]
    fn only_a_mutable_borrow_changes_a_packet() {
        let mut packet = experience();
        assert_eq!((packet.level, packet.is_changed), (3, false));
        packet.level += 1;
        assert_eq!((packet.level, packet.is_changed), (4, true));
    }

    #[test]
    fn a_packet_only_becomes_the_type_it_is() {
        let packet = experience().packet.into_packet();
        assert!(java_packets::CSetCamera::from_packet(packet).is_none());
        let packet = java_packets::CSetExperience::from_packet(experience().packet.into_packet());
        assert_eq!(packet.map(|packet| packet.total_experience), Some(40));
    }
}
