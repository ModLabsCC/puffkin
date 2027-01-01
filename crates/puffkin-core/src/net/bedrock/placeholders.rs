//! The texts in packets for Bedrock clients, in the current version's format.

use std::{
    collections::HashSet,
    sync::{Arc, LazyLock},
};

use bytes::Bytes;
use futures::future::select_all;
use puffkin_data::{
    Block, BlockState, BlockStateId,
    tag::{self, Taggable},
};
use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
use puffkin_protocol::{
    BClientPacket,
    bedrock::{
        client::{
            CAddActor, CAddPlayer, CBlockActorData, CBossEvent, CChangeDimension, CDisconnect,
            CInventoryContent, CInventorySlot, CNetworkChunkPublisherUpdate, CPrimitiveShapes,
            CRemoveActor, CRemoveObjective, CSetActorData, CSetDisplayObjective, CSetScore,
            CSetTitle, CStartGame, CUpdateBlock, MetadataValue, PrimitiveShape,
            PrimitiveShapePayload, PropertySyncData, SyncedActorDataList, boss_event,
            entity_data_key,
        },
        network_item::change_text,
        server::{container_close::SContainerClose, text::SText},
    },
    codec::{var_int::VarInt, var_uint::VarUInt, var_ulong::VarULong},
    packet::Packet,
    serial::PacketRead,
};
use puffkin_util::{
    math::position::BlockPos, text::placeholder::fill_bedrock, translation::Locale,
};

use super::{
    BedrockClient, OutgoingPacket, frame_raw_packet, scope_packet_writer, split_raw_packet,
};
use crate::net::placeholders::ShownPlaceholders;

/// The action of `CSetScore` that removes the entries.
const REMOVE: i32 = 1;
/// The id of the player's own inventory, which stays when a container is closed.
const OWN_INVENTORY: u8 = 0;

/// Where a client shows a text. The ones of an objective are sent again in this order.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Place {
    BossBar(i64),
    /// Nothing changes a title, so that the objective is removed first.
    ObjectiveTitle(String),
    ObjectiveDisplay {
        objective: String,
        slot: String,
    },
    Score {
        objective: String,
        id: i64,
    },
    /// By the runtime id of the entity.
    Name(u64),
    Shape(u64),
    BlockActor([i32; 3]),
    Slot {
        container: u32,
        slot: usize,
    },
}

impl Place {
    const fn block_actor(at: BlockPos) -> Self {
        Self::BlockActor([at.0.x, at.0.y, at.0.z])
    }

    const fn is_in_world(&self) -> bool {
        matches!(self, Self::Name(_) | Self::Shape(_) | Self::BlockActor(_))
    }

    fn is_of(&self, removed: &str) -> bool {
        match self {
            Self::ObjectiveTitle(objective)
            | Self::ObjectiveDisplay { objective, .. }
            | Self::Score { objective, .. } => objective == removed,
            _ => false,
        }
    }
}

/// The placeholders that the players of a connection see, as each has a part of the screen.
#[derive(Default)]
pub(super) struct Placeholders(Vec<PlayerPlaceholders>);

struct PlayerPlaceholders {
    client: Arc<BedrockClient>,
    shown: ShownPlaceholders<Place>,
}

impl Placeholders {
    /// The packet `data` with values instead of placeholders.
    pub async fn fill(
        &mut self,
        client: &Arc<BedrockClient>,
        packet: &OutgoingPacket,
        data: Bytes,
    ) -> Bytes {
        let receiver = packet.sender_client_id;
        let known = self.0.iter().position(|of| of.client.id == receiver);
        let names = names_in(&data);
        if (names.is_empty() && known.is_none()) || !client.is_current_protocol() {
            return data;
        }
        let index = if let Some(index) = known {
            index
        } else {
            let Some(client) = client.with_id(receiver) else {
                return data;
            };
            self.0.push(PlayerPlaceholders {
                client,
                shown: ShownPlaceholders::new(),
            });
            self.0.len() - 1
        };
        self.0[index].fill(names, data).await
    }

    /// Waits until values change, and returns the packets with them, still to be filled in.
    ///
    /// Nothing gets lost if this is dropped while it waits.
    pub async fn changed(&mut self) -> Vec<OutgoingPacket> {
        self.0.retain(|of| !of.client.is_closed());
        if self.0.is_empty() {
            return std::future::pending().await;
        }
        let changes = self.0.iter_mut().map(|of| {
            Box::pin(async {
                let packets = of.shown.changed(&of.client.player).await.into_iter();
                let (sub_client, id) = (of.client.sub_client_id, of.client.id);
                packets
                    .map(|data| OutgoingPacket::normal(data, sub_client, id))
                    .collect()
            })
        });
        select_all(changes).await.0
    }
}

impl PlayerPlaceholders {
    async fn fill(&mut self, names: HashSet<String>, data: Bytes) -> Bytes {
        let fixed = is_fixed(&data);
        let unknown = names.into_iter();
        let unknown: HashSet<_> = unknown
            .filter(|name| self.shown.is_unknown(name, fixed))
            .collect();
        if !unknown.is_empty() {
            // Plugins that send something to this client can't wait for their own answer.
            let _callback = self.client.writer_callback.lock().await;
            let asked = self.shown.ask(&self.client.player, unknown);
            scope_packet_writer(self.client.writer_id, asked).await;
        }
        if !self.shown.is_empty() || !names_in(&data).is_empty() {
            // Nothing stays of a packet that can't be read.
            let _ = track(&mut self.shown, &data);
        }
        let locale = self.client.locale();
        let mut value = |name: &str| self.shown.value(name);
        let filled = change_texts(&data, &mut |text| fill_bedrock(text, &mut value, locale));
        filled.unwrap_or(data)
    }
}

/// The names of the placeholders in a packet.
fn names_in(data: &Bytes) -> HashSet<String> {
    names_of(|change| change_texts(data, change))
}

/// The names of the placeholders in the texts that `visit` calls its argument with.
fn names_of<T>(visit: impl FnOnce(&mut Change) -> T) -> HashSet<String> {
    let mut names = HashSet::new();
    let mut value = |name: &str| {
        names.insert(name.to_owned());
        None
    };
    visit(&mut |text| fill_bedrock(text, &mut value, Locale::EnUs));
    names
}

/// Whether the client keeps the text of a packet as it is, until it gets another one.
fn is_fixed(data: &Bytes) -> bool {
    split_raw_packet(data).is_some_and(|(id, _)| {
        matches!(
            id.into(),
            CSetTitle::PACKET_ID | CDisconnect::PACKET_ID | SText::PACKET_ID
        )
    })
}

/// Returns the new text, if it is another one.
type Change<'a> = dyn FnMut(&str) -> Option<String> + 'a;

/// The packet with its changed texts. None if there are none.
fn change_texts(data: &Bytes, change: &mut Change) -> Option<Bytes> {
    let (id, payload) = split_raw_packet(data)?;
    let payload = &payload[..];
    match id.into() {
        CSetTitle::PACKET_ID => {
            changed::<CSetTitle>(payload, |packet| set(&mut packet.title_text, change))
        }
        CDisconnect::PACKET_ID => changed::<CDisconnect>(payload, |packet| {
            set(&mut packet.message, change) | set(&mut packet.filtered_message, change)
        }),
        // Chat has what players write in its message. Translated messages have names inserted.
        SText::PACKET_ID => changed::<SText>(payload, |packet| {
            let mut is_changed = set(packet.source_name.to_mut(), change);
            for parameter in &mut packet.parameters {
                is_changed |= set(parameter.to_mut(), change);
            }
            is_changed
        }),
        CBossEvent::PACKET_ID => changed::<CBossEvent>(payload, |packet| {
            set(&mut packet.title, change) | set(&mut packet.filtered_title, change)
        }),
        CSetDisplayObjective::PACKET_ID => changed::<CSetDisplayObjective>(payload, |packet| {
            set(&mut packet.objective_display_name, change)
        }),
        CSetScore::PACKET_ID => changed::<CSetScore>(payload, |packet| {
            let mut is_changed = false;
            for entry in &mut packet.entries {
                is_changed |= set(&mut entry.custom_name, change);
            }
            is_changed
        }),
        CSetActorData::PACKET_ID => {
            changed::<CSetActorData>(payload, |packet| set_name(&mut packet.actor_data, change))
        }
        CAddActor::PACKET_ID => {
            changed::<CAddActor>(payload, |packet| set_name(&mut packet.actor_data, change))
        }
        CAddPlayer::PACKET_ID => changed::<CAddPlayer>(payload, |packet| {
            set(&mut packet.player_name, change) | set_name(&mut packet.entity_data, change)
        }),
        CPrimitiveShapes::PACKET_ID => changed::<CPrimitiveShapes>(payload, |packet| {
            let mut is_changed = false;
            for shape in &mut packet.shapes {
                if let PrimitiveShapePayload::Text(shape) = &mut shape.payload {
                    is_changed |= set(&mut shape.text, change);
                }
            }
            is_changed
        }),
        CBlockActorData::PACKET_ID => changed::<CBlockActorData>(payload, |packet| {
            set_block_actor(&mut packet.actor_data_tags, change)
        }),
        CInventoryContent::PACKET_ID => changed::<CInventoryContent>(payload, |packet| {
            let mut is_changed = false;
            for item in &mut packet.slots {
                is_changed |= item.change_texts(change);
            }
            is_changed
        }),
        CInventorySlot::PACKET_ID => {
            changed::<CInventorySlot>(payload, |packet| packet.item.change_texts(change))
        }
        _ => None,
    }
}

/// Like [`rewritten`], for a packet with `%` in it.
fn changed<P: BClientPacket + PacketRead>(
    payload: &[u8],
    change: impl FnOnce(&mut P) -> bool,
) -> Option<Bytes> {
    let has_placeholder = payload.contains(&b'%');
    has_placeholder.then(|| rewritten(payload, change))?
}

/// Reads a packet, and writes it again if `change` has changed it.
pub(super) fn rewritten<P: BClientPacket + PacketRead>(
    mut payload: &[u8],
    change: impl FnOnce(&mut P) -> bool,
) -> Option<Bytes> {
    let mut packet = P::read(&mut payload).ok()?;
    change(&mut packet).then(|| write(&packet)).flatten()
}

fn write<P: BClientPacket>(packet: &P) -> Option<Bytes> {
    let mut payload = Vec::new();
    packet.write_packet(&mut payload).ok()?;
    frame_raw_packet(P::PACKET_ID, &payload)
}

fn set(text: &mut String, change: &mut Change) -> bool {
    let Some(changed) = change(text) else {
        return false;
    };
    *text = changed;
    true
}

fn set_name(data: &mut SyncedActorDataList, change: &mut Change) -> bool {
    match data.0.get_mut(&entity_data_key::NAME) {
        Some(MetadataValue::String(name)) => set(name, change),
        _ => false,
    }
}

/// Changes the lines of a sign or the name of a container.
fn set_block_actor(data: &mut NbtCompound, change: &mut Change) -> bool {
    let mut is_changed = false;
    if let Some(name) = data.child_tags.get_mut("CustomName") {
        is_changed |= change_text(name, change);
    }
    for side in ["FrontText", "BackText"] {
        if let Some(NbtTag::Compound(side)) = data.child_tags.get_mut(side)
            && let Some(lines) = side.child_tags.get_mut("Text")
        {
            is_changed |= change_text(lines, change);
        }
    }
    is_changed
}

/// The packet for a block actor whose texts have placeholders. Clients share their chunks, so
/// that those are never filled.
pub(super) fn block_actor_with_placeholders(mut data: NbtCompound) -> Option<Bytes> {
    if names_of(|change| set_block_actor(&mut data, change)).is_empty() {
        return None;
    }
    let at = |axis| data.get_int(axis);
    let at = BlockPos::new(at("x")?, at("y")?, at("z")?);
    write(&CBlockActorData::new(at, data))
}

/// Remembers what the client shows after a packet, and forgets what it no longer shows.
#[expect(clippy::too_many_lines, reason = "one arm for each packet")]
fn track(shown: &mut ShownPlaceholders<Place>, data: &Bytes) -> Option<()> {
    let (id, payload) = split_raw_packet(data)?;
    let mut payload = &payload[..];
    match id.into() {
        CStartGame::PACKET_ID => shown.hide_all(|_| true),
        CChangeDimension::PACKET_ID => shown.hide_all(Place::is_in_world),
        CBossEvent::PACKET_ID => {
            let packet = CBossEvent::read(&mut payload).ok()?;
            let bar = Place::BossBar(packet.boss_entity_id.0);
            match packet.event_type {
                boss_event::BOSS_EVENT_SHOW | boss_event::BOSS_EVENT_TITLE => {
                    let title = CBossEvent::update_title(packet.boss_entity_id, packet.title);
                    show(shown, bar, write(&title)?);
                }
                boss_event::BOSS_EVENT_HIDE => shown.hide(&bar),
                _ => {}
            }
        }
        CSetDisplayObjective::PACKET_ID => {
            let packet = CSetDisplayObjective::read(&mut payload).ok()?;
            let (objective, slot) = (packet.objective_name, packet.display_slot_name);
            shown.hide_all(
                |place| matches!(place, Place::ObjectiveDisplay { slot: of, .. } if *of == slot),
            );
            let names = names_in(data);
            let removal = write(&CRemoveObjective {
                objective_name: objective.clone(),
            })?;
            let title = Place::ObjectiveTitle(objective.clone());
            shown.show(title, names.clone(), vec![removal]);
            let display = Place::ObjectiveDisplay { objective, slot };
            shown.show(display, names, vec![data.clone()]);
        }
        CRemoveObjective::PACKET_ID => {
            let removed = CRemoveObjective::read(&mut payload).ok()?.objective_name;
            shown.hide_all(|place| place.is_of(&removed));
        }
        CSetScore::PACKET_ID => {
            let packet = CSetScore::read(&mut payload).ok()?;
            for entry in packet.entries {
                let objective = entry.objective_name.clone();
                let id = entry.scoreboard_id;
                if packet.action.0 == REMOVE {
                    shown.hide_all(|place| {
                        matches!(place, Place::Score { id: of, .. } if *of == id)
                            && (objective.is_empty() || place.is_of(&objective))
                    });
                    continue;
                }
                let [removal, score] = [REMOVE, 0].map(|action| {
                    write(&CSetScore {
                        action: VarInt(action),
                        entries: vec![entry.clone()],
                    })
                });
                let score = score?;
                let mut names = names_in(&score);
                // The scores go away with an objective that gets another title.
                let title = shown.names(&Place::ObjectiveTitle(objective.clone()));
                names.extend(title.into_iter().flatten().cloned());
                let place = Place::Score { objective, id };
                shown.show(place, names, vec![removal?, score]);
            }
        }
        CSetActorData::PACKET_ID => {
            let packet = CSetActorData::read(&mut payload).ok()?;
            show_name(shown, packet.target_runtime_id, packet.actor_data)?;
        }
        CAddActor::PACKET_ID => {
            let packet = CAddActor::read(&mut payload).ok()?;
            show_name(shown, packet.target_runtime_id, packet.actor_data)?;
        }
        CAddPlayer::PACKET_ID => {
            let packet = CAddPlayer::read(&mut payload).ok()?;
            show_name(shown, packet.target_runtime_id, packet.entity_data)?;
        }
        CRemoveActor::PACKET_ID => {
            // Both ids of an entity are the same.
            let removed = CRemoveActor::read(&mut payload).ok()?.target_actor_id.0;
            shown.hide(&Place::Name(removed as u64));
        }
        CPrimitiveShapes::PACKET_ID => {
            for shape in CPrimitiveShapes::read(&mut payload).ok()?.shapes {
                let place = Place::Shape(shape.network_id.0);
                show(shown, place, write(&one_shape(shape))?);
            }
        }
        CBlockActorData::PACKET_ID => {
            let at = BlockPos::read(&mut payload).ok()?;
            show(shown, Place::block_actor(at), data.clone());
        }
        CUpdateBlock::PACKET_ID => {
            let packet = CUpdateBlock::read(&mut payload).ok()?;
            if packet.layer.0 == 0 && !SIGNS.contains(&packet.block_runtime_id.0) {
                shown.hide(&Place::block_actor(packet.block_position));
            }
        }
        CNetworkChunkPublisherUpdate::PACKET_ID => {
            let center = BlockPos::read(&mut payload).ok()?.0;
            let radius = VarUInt::read(&mut payload).ok()?.0;
            shown.hide_all(|place| {
                matches!(place, Place::BlockActor([x, _, z])
                    if x.abs_diff(center.x).max(z.abs_diff(center.z)) > radius)
            });
        }
        SContainerClose::PACKET_ID => {
            let closed = SContainerClose::read(&mut payload).ok()?.container_id;
            if closed != OWN_INVENTORY {
                shown.hide_all(|place| is_in(place, closed.into()));
            }
        }
        CInventoryContent::PACKET_ID => {
            let packet = CInventoryContent::read(&mut payload).ok()?;
            let container = packet.container_id.0;
            shown.hide_all(|place| is_in(place, container));
            for (slot, mut item) in packet.slots.into_iter().enumerate() {
                let names = names_of(|change| item.change_texts(change));
                shown.show(Place::Slot { container, slot }, names, Vec::new());
            }
        }
        CInventorySlot::PACKET_ID => {
            let mut packet = CInventorySlot::read(&mut payload).ok()?;
            let place = Place::Slot {
                container: packet.container_id.0,
                slot: packet.slot.0 as usize,
            };
            let names = names_of(|change| packet.item.change_texts(change));
            shown.show(place, names, Vec::new());
        }
        _ => {}
    }
    Some(())
}

/// The network ids of all signs, which keep their text when they get another state.
static SIGNS: LazyLock<HashSet<u32>> = LazyLock::new(|| {
    let states = (0..).map_while(BlockStateId::new);
    states
        .filter(|state| Block::from_state_id(*state).has_tag(&tag::Block::MINECRAFT_ALL_SIGNS))
        .map(BlockState::to_be_network_id)
        .collect()
});

const fn is_in(place: &Place, closed: u32) -> bool {
    matches!(place, Place::Slot { container, .. } if *container == closed)
}

fn show(shown: &mut ShownPlaceholders<Place>, place: Place, packet: Bytes) {
    shown.show(place, names_in(&packet), vec![packet]);
}

fn show_name(
    shown: &mut ShownPlaceholders<Place>,
    entity: VarULong,
    mut data: SyncedActorDataList,
) -> Option<()> {
    let name = data.0.remove(&entity_data_key::NAME)?;
    let mut data = SyncedActorDataList::new();
    data.set(entity_data_key::NAME, name);
    let packet = CSetActorData {
        target_runtime_id: entity,
        actor_data: data,
        synced_properties: PropertySyncData::default(),
        tick: VarULong(0),
    };
    show(shown, Place::Name(entity.0), write(&packet)?);
    Some(())
}

fn one_shape(shape: PrimitiveShape) -> CPrimitiveShapes {
    CPrimitiveShapes {
        shapes: vec![shape],
    }
}

#[cfg(test)]
mod tests {
    use puffkin_config::ItemTextConfig;
    use puffkin_data::{
        data_component_impl::{CustomNameImpl, LoreImpl},
        item::Item,
        item_stack::ItemStack,
    };
    use puffkin_protocol::{
        bedrock::{
            client::{
                ActorLink, BuildPlatform, CommandPermissionLevel, GameType, PlayerPermissionLevel,
                PrimitiveShapeType, SerializedAbilitiesData,
                SerializedAbilitiesDataSerializedLayer, SyncedAttribute, TextShape, TitleType,
                set_score::ScoreEntry,
            },
            network_item::{ContainerName, FullContainerName, NetworkItemStackDescriptor},
        },
        codec::var_long::VarLong,
    };
    use puffkin_util::{
        math::{vector2::Vector2, vector3::Vector3},
        text::{TextComponent, color::NamedColor},
    };
    use uuid::Uuid;

    use super::*;
    use crate::block::entities::sign::{SignText, build_sign_actor};
    use crate::server::set_item_text_style;

    const TEMPLATE: &str = "§a%test_name%!";
    const FILLED: &str = "§a§6Alex§r§a!";
    const AT: BlockPos = BlockPos::new(-3, 70, 21);

    fn packet<P: BClientPacket>(packet: &P) -> Bytes {
        write(packet).unwrap()
    }

    /// NBT and metadata have no order.
    fn sorted(packet: &Bytes) -> Vec<u8> {
        let mut bytes = packet.to_vec();
        bytes.sort_unstable();
        bytes
    }

    fn new_bar(title: &str) -> Bytes {
        packet(&CBossEvent::show(VarLong(5), title, 0.5, 1, 2))
    }

    fn objective(slot: &str, title: &str) -> Bytes {
        packet(&CSetDisplayObjective {
            display_slot_name: slot.into(),
            objective_name: "kills".into(),
            objective_display_name: title.into(),
            criteria_name: "dummy".into(),
            sort_order: VarInt(1),
        })
    }

    fn removed_objective() -> Bytes {
        packet(&CRemoveObjective {
            objective_name: "kills".into(),
        })
    }

    fn scores(action: i32, lines: &[(i64, &str)]) -> Bytes {
        let entries = lines.iter().map(|(id, line)| ScoreEntry {
            scoreboard_id: *id,
            objective_name: "kills".into(),
            score: VarInt(7),
            entry_type: VarInt(3),
            entity_unique_id: 0,
            custom_name: (*line).into(),
        });
        packet(&CSetScore {
            action: VarInt(action),
            entries: entries.collect(),
        })
    }

    fn named(name: &str) -> SyncedActorDataList {
        let mut data = SyncedActorDataList::new();
        data.set(entity_data_key::NAME, MetadataValue::String(name.into()));
        data
    }

    fn entity_data(actor_data: SyncedActorDataList) -> Bytes {
        packet(&CSetActorData {
            target_runtime_id: VarULong(300),
            actor_data,
            synced_properties: PropertySyncData::default(),
            tick: VarULong(0),
        })
    }

    fn mob(name: &str) -> Bytes {
        let mut actor_data = named(name);
        let hit_box = MetadataValue::CompoundTag(NbtCompound::new());
        actor_data.set(entity_data_key::HIT_BOX, hit_box);
        packet(&CAddActor {
            target_actor_id: VarLong(300),
            target_runtime_id: VarULong(300),
            actor_type: "minecraft:pig".into(),
            position: Vector3::new(1.0, 2.0, 3.0),
            velocity: Vector3::new(0.0, 0.5, 0.0),
            rotation: Vector2::new(10.0, 20.0),
            y_head_rotation: 30.0,
            y_body_rotation: 40.0,
            attributes_list: vec![SyncedAttribute {
                attribute_name: "minecraft:health".into(),
                min_value: 0.0,
                current_value: 5.0,
                max_value: 10.0,
            }],
            actor_data,
            synced_properties: PropertySyncData {
                int_entries_list: [(1, -2)].into(),
                float_entries_list: [(3, 0.25)].into(),
            },
            actor_links: Vec::new(),
            passenger_of_block: None,
        })
    }

    fn player(name: &str) -> Bytes {
        packet(&CAddPlayer {
            uuid: Uuid::from_u128(7),
            player_name: name.into(),
            target_runtime_id: VarULong(300),
            platform_chat_id: String::new(),
            position: Vector3::new(1.0, 2.0, 3.0),
            velocity: Vector3::new(0.0, 0.5, 0.0),
            rotation: Vector2::new(10.0, 20.0),
            y_head_rotation: 30.0,
            carried_item: item("Sword"),
            player_game_type: GameType::Spectator,
            entity_data: named(name),
            synced_properties: PropertySyncData::default(),
            abilities_data: SerializedAbilitiesData {
                target_player_raw_id: 300,
                player_permissions: PlayerPermissionLevel::Custom,
                command_permissions: CommandPermissionLevel::Owner,
                layers: vec![SerializedAbilitiesDataSerializedLayer::default()],
            },
            actor_links: vec![ActorLink::default()],
            passenger_of_block: None,
            device_id: "device".into(),
            build_platform: BuildPlatform::Linux,
        })
    }

    fn shape(text: &str) -> Bytes {
        packet(&one_shape(PrimitiveShape {
            network_id: VarULong(9),
            shape_type: Some(PrimitiveShapeType::Text),
            color: Some(-1),
            attached_to: Some(VarLong(300)),
            payload: PrimitiveShapePayload::Text(TextShape {
                text: text.into(),
                use_rotation: true,
                background_color: None,
                line_gap_height: 0.5,
                depth_test: true,
                show_backface: false,
                show_text_backface: true,
            }),
            ..PrimitiveShape::default()
        }))
    }

    fn sign(line: &str) -> Bytes {
        let lines = SignText::from_messages([line, "", line, "b"].map(Box::from));
        let actor = build_sign_actor(AT, false, &SignText::default(), &lines, true);
        packet(&CBlockActorData::new(AT, actor))
    }

    fn item(text: &str) -> NetworkItemStackDescriptor {
        let mut stack = ItemStack::new(3, &Item::DIAMOND_SWORD);
        let text = TextComponent::text(text.to_owned());
        stack.set_data_component(CustomNameImpl { name: text.clone() });
        stack.set_data_component(LoreImpl { lines: vec![text] });
        let mut item = NetworkItemStackDescriptor::from_stack(&stack, Locale::EnUs);
        item.net_id = None;
        item
    }

    fn container(id: u32, slots: Vec<NetworkItemStackDescriptor>) -> Bytes {
        packet(&CInventoryContent {
            container_id: VarUInt(id),
            slots,
            full_container_name: FullContainerName {
                container_name: ContainerName::try_from(0).unwrap(),
                dynamic_id: Some(4),
            },
            storage_item: NetworkItemStackDescriptor::default(),
        })
    }

    fn slot(container: u32, item: NetworkItemStackDescriptor) -> Bytes {
        packet(&CInventorySlot {
            container_id: VarUInt(container),
            slot: VarUInt(3),
            full_container_name: None,
            storage_item: None,
            item,
        })
    }

    fn filled(data: &Bytes) -> Option<Bytes> {
        let mut value = |name: &str| {
            let value = TextComponent::text("Alex").color_named(NamedColor::Gold);
            (name == "test_name").then_some(value)
        };
        change_texts(data, &mut |text| {
            fill_bedrock(text, &mut value, Locale::EnUs)
        })
    }

    #[test]
    fn every_text_that_is_shown_gets_its_values() {
        // The server of another test in this process may set it in between.
        set_item_text_style(&ItemTextConfig::default());
        let packets = |text: &str| {
            let mut disconnect = CDisconnect::new(1, text.into());
            disconnect.filtered_message = text.into();
            let empty = NetworkItemStackDescriptor::default();
            [
                packet(&CSetTitle::new(TitleType::Title, text.into(), 1, 2, 3)),
                packet(&disconnect),
                packet(&SText::new("%no_name%".into(), text.into())),
                packet(&SText::translation("%death".into(), vec![text.into()])),
                new_bar(text),
                objective("sidebar", text),
                scores(0, &[(1, text), (2, "a")]),
                entity_data(named(text)),
                mob(text),
                player(text),
                shape(text),
                sign(text),
                container(0, vec![empty, item(text)]),
                slot(0, item(text)),
            ]
        };
        for (index, (before, after)) in packets(TEMPLATE).iter().zip(packets(FILLED)).enumerate() {
            let filled = filled(before).map(|packet| sorted(&packet));
            assert_eq!(filled, Some(sorted(&after)), "packet {index}");
            assert_eq!(names_in(before), HashSet::from(["test_name".to_owned()]));
        }
        let written = packet(&SText::new(TEMPLATE.into(), "Alex".into()));
        assert_eq!(names_in(&written), HashSet::new());
    }

    /// What `packets` leave on the screen, each as the packets that show it again.
    fn shown_after(packets: &[Bytes]) -> Vec<Vec<Bytes>> {
        let mut shown = ShownPlaceholders::new();
        for packet in packets {
            track(&mut shown, packet).unwrap_or_default();
        }
        let names = HashSet::from(["test_name".to_owned()]);
        let shown = shown.with_one_of(&names);
        shown.map(<[Bytes]>::to_vec).collect()
    }

    #[test]
    fn what_stays_on_the_screen_is_sent_as_an_update() {
        let title = packet(&CBossEvent::update_title(VarLong(5), TEMPLATE));
        for (shows, update) in [
            (new_bar(TEMPLATE), title),
            (mob(TEMPLATE), entity_data(named(TEMPLATE))),
            (player(TEMPLATE), entity_data(named(TEMPLATE))),
            (shape(TEMPLATE), shape(TEMPLATE)),
            (sign(TEMPLATE), sign(TEMPLATE)),
        ] {
            let [shown] = &shown_after(&[shows])[..] else {
                panic!("not one text");
            };
            let shown: Vec<_> = shown.iter().map(sorted).collect();
            assert_eq!(shown, [sorted(&update)]);
        }
        // Only the server can send an item again.
        assert_eq!(
            shown_after(&[slot(0, item(TEMPLATE))]),
            [Vec::<Bytes>::new()]
        );
    }

    #[test]
    fn a_title_is_changed_by_showing_the_objective_again() {
        let line = |id, text| {
            let removal = CSetScore {
                action: VarInt(REMOVE),
                entries: vec![ScoreEntry {
                    scoreboard_id: id,
                    objective_name: "kills".into(),
                    score: VarInt(0),
                    entry_type: VarInt(0),
                    entity_unique_id: 0,
                    custom_name: String::new(),
                }],
            };
            vec![packet(&removal), scores(0, &[(id, text)])]
        };
        let shown = [
            objective("sidebar", TEMPLATE),
            objective("list", TEMPLATE),
            scores(0, &[(1, "a"), (2, TEMPLATE)]),
        ];
        let again = shown_after(&shown);
        let expected = [
            vec![removed_objective()],
            vec![objective("list", TEMPLATE)],
            vec![objective("sidebar", TEMPLATE)],
            line(1, "a"),
            line(2, TEMPLATE),
        ];
        assert_eq!(again, expected);
        // Sending all of it again changes nothing.
        let twice = [shown.to_vec(), again.concat()].concat();
        assert_eq!(shown_after(&twice), expected);

        let without_title = [objective("sidebar", "a"), shown[2].clone()];
        assert_eq!(shown_after(&without_title), [line(2, TEMPLATE)]);
    }

    #[test]
    fn what_is_gone_is_not_sent_again() {
        let block = |state| packet(&CUpdateBlock::new(AT, BlockState::to_be_network_id(state)));
        let view = |x| {
            let center = BlockPos::new(x, 64, 0);
            packet(&CNetworkChunkPublisherUpdate::new(center, 160))
        };
        let nether = packet(&CChangeDimension {
            dimension_id: VarInt(1),
            position: Vector3::new(0.0, 0.0, 0.0),
            respawn: false,
            loading_screen_id: None,
        });
        let close = |container_id| {
            packet(&SContainerClose {
                container_id,
                container_type: 0,
                server_initiated_close: true,
            })
        };
        let no_shape = packet(&one_shape(PrimitiveShape::removal(9)));
        let line = scores(0, &[(1, TEMPLATE)]);
        for (shows, removes) in [
            (new_bar(TEMPLATE), packet(&CBossEvent::hide(VarLong(5)))),
            (new_bar(TEMPLATE), new_bar("a")),
            (objective("list", TEMPLATE), objective("list", "a")),
            (objective("list", TEMPLATE), removed_objective()),
            (line.clone(), removed_objective()),
            (line.clone(), scores(REMOVE, &[(1, "")])),
            (line, scores(0, &[(1, "a")])),
            (mob(TEMPLATE), entity_data(named("a"))),
            (mob(TEMPLATE), packet(&CRemoveActor::new(VarLong(300)))),
            (mob(TEMPLATE), nether.clone()),
            (shape(TEMPLATE), no_shape),
            (sign(TEMPLATE), sign("a")),
            (sign(TEMPLATE), block(Block::AIR.default_state.id)),
            (sign(TEMPLATE), view(200)),
            (sign(TEMPLATE), nether),
            (slot(4, item(TEMPLATE)), slot(4, item("a"))),
            (slot(4, item(TEMPLATE)), container(4, Vec::new())),
            (slot(4, item(TEMPLATE)), close(4)),
        ] {
            assert!(!shown_after(std::slice::from_ref(&shows)).is_empty());
            assert_eq!(shown_after(&[shows, removes]).len(), 0);
        }

        let still_there = [
            sign(TEMPLATE),
            block(Block::OAK_SIGN.default_state.id),
            view(100),
            slot(0, item(TEMPLATE)),
            close(0),
            mob(TEMPLATE),
            entity_data(SyncedActorDataList::new()),
        ];
        assert_eq!(shown_after(&still_there).len(), 3);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn new_values_reach_the_screen() -> Result<(), Box<dyn std::error::Error>> {
        use puffkin_data::dimension::Dimension;
        use puffkin_util::GameMode;

        use crate::{
            entity::player::Player,
            net::{ClientPlatform, GameProfile, PlayerConfig, placeholders::test_value},
            test_support,
        };

        let folder = tempfile::tempdir()?;
        let server = test_support::server(&folder).await?;
        let value = test_value::register(&server)?;
        let client = test_support::bedrock_client(&server).await?;
        client.set_player(Arc::new(Player::new(
            Arc::new(ClientPlatform::Bedrock(client.clone())),
            GameProfile {
                id: Uuid::from_u128(7),
                name: "Alex".into(),
                properties: arc_swap::ArcSwap::default(),
                profile_actions: None,
            },
            PlayerConfig::default(),
            &server.get_world_from_dimension(&Dimension::OVERWORLD),
            GameMode::Survival,
        )));

        let mut placeholders = Placeholders::default();
        let queued = |data| OutgoingPacket::normal(data, client.sub_client_id, client.id);
        let bar = queued(new_bar("%test_name%"));
        let filled = placeholders.fill(&client, &bar, bar.data.clone()).await;
        assert_eq!(filled, new_bar("first"));

        for text in ["second", "third"] {
            value.store(text.into());
            let changed = placeholders.changed();
            let changed = tokio::time::timeout(test_support::HANG_TIMEOUT, changed).await?;
            let [title] = &changed[..] else {
                panic!("not one title");
            };
            let filled = placeholders.fill(&client, title, title.data.clone()).await;
            let expected = CBossEvent::update_title(VarLong(5), text);
            assert_eq!(filled, packet(&expected));
        }

        let hidden = queued(packet(&CBossEvent::hide(VarLong(5))));
        placeholders
            .fill(&client, &hidden, hidden.data.clone())
            .await;
        value.store("fourth".into());
        let changed = placeholders.changed();
        let wait = std::time::Duration::from_secs(2);
        assert!(tokio::time::timeout(wait, changed).await.is_err());
        Ok(())
    }
}
