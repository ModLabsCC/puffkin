//! Handlers that a plugin has for single kinds of packets.

use std::sync::Arc;

use bytes::Bytes;
use puffkin_core::{
    entity::player::Player,
    net::{bedrock::split_raw_packet, java::split_packet},
    plugin::{
        DynEventHandler, Payload, QueuedEvent,
        packet_filter::{FilteredHandler, PacketEdition, PacketFilter},
        server::packet::{PacketReceivedEvent, PacketSentEvent},
    },
};
use puffkin_data::packet::{CURRENT_MC_VERSION, clientbound, serverbound};
use puffkin_protocol::ConnectionState;
use wasmtime::component::Resource;

use crate::{
    context::from_wit_priority,
    events::lock_event,
    generated_packets as packets,
    puffkin::plugin::{
        event::{
            ClientboundPacket, Event as WitEvent, EventPriority, NewReceivedPacket, NewSentPacket,
            RawPacket, ReceivedPacketChange, SentPacketChange, ServerboundPacket,
        },
        packet_listeners::{Host, PacketDirection, PacketKind},
        player::Player as WitPlayer,
    },
    state::PluginHostState,
};

impl Host for PluginHostState {
    fn listen(
        &mut self,
        handler_id: u32,
        direction: PacketDirection,
        kinds: Vec<PacketKind>,
        priority: EventPriority,
        blocking: bool,
    ) -> wasmtime::Result<Result<(), String>> {
        let Some(context) = self.active_context() else {
            return Ok(Ok(()));
        };
        let filter = match filter_of(direction, kinds) {
            Ok(filter) => Arc::new(filter),
            Err(unknown) => return Ok(Err(unknown)),
        };
        let event = match direction {
            PacketDirection::Sent => PacketSentEvent::get_name_static(),
            PacketDirection::Received => PacketReceivedEvent::get_name_static(),
        };
        let handler = self.event_handler(
            &context,
            handler_id,
            event,
            from_wit_priority(priority),
            blocking,
        )?;
        let handler: Arc<dyn DynEventHandler> = Arc::new(FilteredHandler { filter, handler });
        context.register_event_dyn(event, &handler);
        Ok(Ok(()))
    }

    fn set_players(
        &mut self,
        handler_id: u32,
        players: Option<Vec<Resource<WitPlayer>>>,
    ) -> wasmtime::Result<()> {
        let players = players
            .map(|players| {
                (players.iter())
                    .map(|player| self.entity_id(player))
                    .collect()
            })
            .transpose()?;
        if let Some(filter) = self.packet_filter(handler_id) {
            filter.set_players(players);
        }
        Ok(())
    }

    fn include_player(
        &mut self,
        handler_id: u32,
        player: Resource<WitPlayer>,
    ) -> wasmtime::Result<()> {
        let player = self.entity_id(&player)?;
        if let Some(filter) = self.packet_filter(handler_id) {
            filter.add_player(player);
        }
        Ok(())
    }

    fn exclude_player(
        &mut self,
        handler_id: u32,
        player: Resource<WitPlayer>,
    ) -> wasmtime::Result<()> {
        let player = self.entity_id(&player)?;
        if let Some(filter) = self.packet_filter(handler_id) {
            filter.remove_player(player);
        }
        Ok(())
    }
}

/// The filter for these packets, or the name of one that does not exist.
fn filter_of(direction: PacketDirection, kinds: Vec<PacketKind>) -> Result<PacketFilter, String> {
    let names = match direction {
        PacketDirection::Sent => clientbound::play::NAMES,
        PacketDirection::Received => serverbound::play::NAMES,
    };
    let mut java = Vec::new();
    let mut bedrock = Vec::new();
    for kind in kinds {
        match kind {
            PacketKind::Java(name) => {
                let is_wanted = |known: &&str| known.strip_prefix("minecraft:") == Some(&*name);
                let Some(id) = names.iter().position(is_wanted) else {
                    return Err(name);
                };
                java.push(id as i32);
            }
            PacketKind::Bedrock(id) => bedrock.push(i32::from(id)),
        }
    }
    Ok(PacketFilter::new(java, bedrock))
}

type Packet<P> = wasmtime::Result<Result<(Resource<WitPlayer>, P), ()>>;

/// The packet of an event, which plugins see and change in the same way in both directions.
trait PacketEvent: Payload + 'static {
    fn player(&self) -> &Arc<Player>;
    fn packet(&self) -> (i32, &Bytes);
    fn replace(&mut self, packet: (i32, Bytes));
}

macro_rules! packet_event {
    ($event:ty) => {
        impl PacketEvent for $event {
            fn player(&self) -> &Arc<Player> {
                &self.player
            }

            fn packet(&self) -> (i32, &Bytes) {
                (self.packet_id, &self.payload)
            }

            fn replace(&mut self, (id, payload): (i32, Bytes)) {
                self.packet_id = id;
                self.payload = payload;
            }
        }
    };
}

packet_event!(PacketSentEvent);
packet_event!(PacketReceivedEvent);

impl PluginHostState {
    fn entity_id(&self, player: &Resource<WitPlayer>) -> wasmtime::Result<i32> {
        Ok(self.get(player)?.entity_id())
    }

    fn packet_filter(&self, handler_id: u32) -> Option<Arc<PacketFilter>> {
        let server = self.server.as_ref()?;
        (server.plugin_manager).packet_filter(self.name.as_deref()?, handler_id)
    }

    /// Reads the packet of an event. The event is free again before the player gets a handle.
    fn read_packet<E: PacketEvent, P>(
        &mut self,
        event: &Resource<WitEvent>,
        read: impl Fn(PacketEdition, i32, &Bytes) -> Option<P>,
    ) -> Option<wasmtime::Result<(Resource<WitPlayer>, P)>> {
        let (player, packet) = {
            let event = match self.get(event) {
                Ok(event) => lock_event(event),
                Err(error) => return Some(Err(error)),
            };
            let event = event.as_ref()?.read::<E>()?;
            let (id, payload) = event.packet();
            let packet = read(PacketEdition::of(event.player())?, id, payload)?;
            (event.player().clone(), packet)
        };
        Some(self.add(player).map(|player| (player, packet)))
    }

    pub(crate) fn sent_packet(&mut self, event: &Resource<WitEvent>) -> Packet<ClientboundPacket> {
        let packet = self.read_packet::<PacketSentEvent, _>(event, |edition, id, payload| {
            Some(match edition {
                PacketEdition::Java => {
                    let version = CURRENT_MC_VERSION;
                    let packet = packets::deserialize_java_clientbound_packet(id, payload, version);
                    ClientboundPacket::Java(packet?)
                }
                PacketEdition::Bedrock => {
                    let packet = packets::deserialize_bedrock_clientbound_packet(id, payload);
                    ClientboundPacket::Bedrock(packet?)
                }
            })
        });
        Ok(packet.transpose()?.ok_or(()))
    }

    pub(crate) fn received_packet(
        &mut self,
        event: &Resource<WitEvent>,
    ) -> Packet<ServerboundPacket> {
        let packet = self.read_packet::<PacketReceivedEvent, _>(event, |edition, id, payload| {
            Some(match edition {
                PacketEdition::Java => {
                    ServerboundPacket::Java(packets::deserialize_java_serverbound_packet(
                        ConnectionState::Play,
                        id,
                        payload,
                        CURRENT_MC_VERSION,
                    )?)
                }
                PacketEdition::Bedrock => {
                    let packet = packets::deserialize_bedrock_serverbound_packet(id, payload);
                    ServerboundPacket::Bedrock(packet?)
                }
            })
        });
        Ok(packet.transpose()?.ok_or(()))
    }

    pub(crate) fn packet_bytes(&mut self, event: &Resource<WitEvent>) -> Packet<RawPacket> {
        let copy = |_, packet_id, payload: &Bytes| {
            Some(RawPacket {
                packet_id,
                payload: payload.to_vec(),
            })
        };
        let mut packet = self.read_packet::<PacketSentEvent, _>(event, copy);
        if packet.is_none() {
            packet = self.read_packet::<PacketReceivedEvent, _>(event, copy);
        }
        Ok(packet.transpose()?.ok_or(()))
    }

    pub(crate) fn change_sent(
        &self,
        event: &Resource<WitEvent>,
        change: SentPacketChange,
    ) -> wasmtime::Result<Result<(), String>> {
        self.change_packet::<PacketSentEvent>(event, |event, edition| {
            let write = |packet| write_sent(edition, packet).ok_or("does not fit");
            let after: Result<Vec<_>, _> = change.after.into_iter().map(write).collect();
            let after = after?;
            if let Some(packet) = change.replacement {
                event.replace(write(packet)?);
            }
            event.extra_packets.extend(after);
            event.cancelled |= change.cancel;
            Ok(())
        })
    }

    pub(crate) fn change_received(
        &self,
        event: &Resource<WitEvent>,
        change: ReceivedPacketChange,
    ) -> wasmtime::Result<Result<(), String>> {
        self.change_packet::<PacketReceivedEvent>(event, |event, edition| {
            if let Some(packet) = change.replacement {
                event.replace(write_received(edition, packet).ok_or("does not fit")?);
            }
            event.cancelled |= change.cancel;
            Ok(())
        })
    }

    fn change_packet<E: PacketEvent>(
        &self,
        event: &Resource<WitEvent>,
        change: impl FnOnce(&mut E, PacketEdition) -> Result<(), &'static str>,
    ) -> wasmtime::Result<Result<(), String>> {
        let mut event = lock_event(self.get(event)?);
        let Some(event) = event.as_mut().and_then(QueuedEvent::write::<E>) else {
            return Ok(Err("came too late".to_owned()));
        };
        let Some(edition) = PacketEdition::of(event.player()) else {
            return Ok(Ok(()));
        };
        Ok(change(event, edition).map_err(str::to_owned))
    }
}

fn write_sent(edition: PacketEdition, packet: NewSentPacket) -> Option<(i32, Bytes)> {
    let packet = match packet {
        NewSentPacket::Typed(packet) => packet,
        NewSentPacket::Raw(packet) => return Some((packet.packet_id, packet.payload.into())),
    };
    match (edition, packet) {
        (PacketEdition::Java, ClientboundPacket::Java(packet)) => split_packet(
            &packets::serialize_java_packet(&packet, CURRENT_MC_VERSION)?,
        ),
        (PacketEdition::Bedrock, ClientboundPacket::Bedrock(packet)) => {
            split_bedrock(&packets::serialize_bedrock_packet(&packet)?)
        }
        _ => None,
    }
}

fn write_received(edition: PacketEdition, packet: NewReceivedPacket) -> Option<(i32, Bytes)> {
    let packet = match packet {
        NewReceivedPacket::Typed(packet) => packet,
        NewReceivedPacket::Raw(packet) => return Some((packet.packet_id, packet.payload.into())),
    };
    match (edition, packet) {
        (PacketEdition::Java, ServerboundPacket::Java(packet)) => split_packet(
            &packets::serialize_java_serverbound_packet(&packet, CURRENT_MC_VERSION)?,
        ),
        (PacketEdition::Bedrock, ServerboundPacket::Bedrock(packet)) => {
            split_bedrock(&packets::serialize_bedrock_serverbound_packet(&packet)?)
        }
        _ => None,
    }
}

fn split_bedrock(packet: &Bytes) -> Option<(i32, Bytes)> {
    let (id, payload) = split_raw_packet(packet)?;
    Some((i32::from(id), payload))
}
