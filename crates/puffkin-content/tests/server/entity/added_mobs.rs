use std::collections::BTreeMap;
use std::sync::{Arc, atomic::Ordering::Relaxed};

use puffkin_core::entity::EntityBase;
use puffkin_core::entity::mob::Mob;
use puffkin_core::entity::mob::conversion::{ConversionParams, convert_to};
use puffkin_core::entity::player::Player;
use puffkin_core::entity::r#type::{from_type, load_entity_from_nbt};
use puffkin_core::net::bedrock::built_in_pack::built_in_pack;
use puffkin_core::server::Server;
use puffkin_data::attributes::Attributes;
use puffkin_data::custom_item;
use puffkin_data::custom_mob::{self, BedrockLook, Definition, JavaLook, Movement, Part};
use puffkin_data::data_component::DataComponent;
use puffkin_data::data_component_impl::{DataComponentImpl, EntityDataImpl, EquipmentSlot};
use puffkin_data::dimension::Dimension;
use puffkin_data::entity::EntityType;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_nbt::compound::NbtCompound;
use puffkin_protocol::RawPacket;
use puffkin_protocol::bedrock::client::add_actor::CAddActor;
use puffkin_protocol::codec::var_uint::VarUInt;
use puffkin_protocol::java::client::play::{
    CKeepAlive, CRemoveEntities, CSetEntityMetadata, CSetEquipment, CSetPassengers, CSpawnEntity,
};
use puffkin_protocol::java::packet_decoder::TCPNetworkDecoder;
use puffkin_protocol::packet::{MultiVersionJavaPacket, Packet};
use puffkin_protocol::ser::{NetworkReadExt, ReadingError};
use puffkin_protocol::serial::PacketRead;
use puffkin_util::math::vector3::Vector3;
use puffkin_util::text::TextComponent;
use puffkin_util::version::JavaMinecraftVersion;
use tokio::io::{BufReader, DuplexStream};
use uuid::Uuid;

use crate::test_support::{
    bedrock_client, java_sound_recipient, read_java_packets_through_marker, server, world,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn saved(entity: &dyn EntityBase) -> NbtCompound {
    let mut nbt = NbtCompound::new();
    entity.write_nbt(&mut nbt);
    nbt
}

/// Whatever creates a mob has to keep the type that it got.
#[tokio::test]
async fn added_mobs_of_all_kinds_keep_their_name() -> TestResult {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let bases = EntityType::ALL.iter().filter(|entity| entity.can_be_base());
    let mut with_young = 0;
    for base in bases {
        let name = format!("keeps:{}", base.resource_name);
        let added = custom_mob::add(&name, Definition::of(base))?;
        let mob = from_type(added, Vector3::default(), &world, Uuid::new_v4());
        assert!(mob.get_entity().entity_type.is_exactly(added), "{name}");
        let nbt = saved(mob.as_ref());
        assert_eq!(nbt.get_string("id"), Some(name.as_str()));
        let loaded = load_entity_from_nbt(&nbt, Vector3::default(), &world).unwrap();
        assert!(loaded.get_entity().entity_type.is_exactly(added), "{name}");

        let animal = mob.get_mob().and_then(Mob::as_animal);
        if let Some(animal) = animal.filter(|animal| animal.spawns_offspring()) {
            let young = animal.get_breed_offspring(mob.as_ref());
            assert!(young.get_entity().entity_type.is_exactly(added), "{name}");
            with_young += 1;
        }
    }
    assert!(with_young > 15, "{with_young}");
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn an_added_mob_is_as_its_pack_says() -> TestResult {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let definition = Definition {
        attributes: vec![(Attributes::MAX_HEALTH, 60.0), (Attributes::SCALE, 2.0)],
        ..Definition::of(&EntityType::ZOMBIE)
    };
    let golem = custom_mob::add("as_said:cave/stone_golem", definition)?;
    let spawn = |entity_type| from_type(entity_type, Vector3::default(), &world, Uuid::new_v4());
    let [golem, zombie] = [golem, &EntityType::ZOMBIE].map(spawn);
    assert_eq!(golem.get_living_entity().unwrap().health.load(), 60.0);
    let height = |mob: &Arc<dyn EntityBase>| mob.get_entity().height();
    assert_eq!(height(&golem), 2.0 * height(&zombie));
    assert_eq!(golem.get_name().get_text(), "Stone Golem");

    // It stays what it is, where its base turns into another one.
    let params = ConversionParams::single(true, true);
    let drown = |mob: &Arc<dyn EntityBase>| {
        convert_to(mob.get_mob().unwrap(), &EntityType::DROWNED, params, |_| ())
    };
    assert!(drown(&golem).is_none());
    assert!(!golem.get_entity().is_removed());
    assert!(drown(&zombie).is_some());
    world.level.shutdown().await;
    Ok(())
}

/// A Java client that has a mob.
struct Client {
    player: Arc<Player>,
    decoder: TCPNetworkDecoder<BufReader<DuplexStream>>,
}

impl Client {
    fn new(server: &Arc<Server>, version: JavaMinecraftVersion) -> TestResult<Self> {
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let name = format!("Since{}", version.protocol_version());
        let (player, peer) = java_sound_recipient(server, &world, &name)?;
        player.client.java().unwrap().version.store(version);
        Ok(Self {
            player,
            decoder: TCPNetworkDecoder::new(BufReader::new(peer)),
        })
    }

    /// What it got since the last time.
    async fn packets(&mut self) -> TestResult<Vec<RawPacket>> {
        self.player.try_send_client_packet(&CKeepAlive::new(1));
        let version = self.player.client.java().unwrap().version.load();
        read_java_packets_through_marker(&mut self.decoder, version, 1).await
    }
}

fn of<P: MultiVersionJavaPacket>(
    packets: &[RawPacket],
    version: JavaMinecraftVersion,
) -> Vec<&[u8]> {
    (packets.iter())
        .filter(|packet| packet.id == P::to_id(version))
        .map(|packet| packet.payload.as_ref())
        .collect()
}

/// The entity data in the packets, by entity.
fn entity_data(packets: &[RawPacket]) -> TestResult<Vec<(i32, Vec<u8>)>> {
    let packets = of::<CSetEntityMetadata>(packets, CURRENT_MC_VERSION).into_iter();
    packets
        .map(|mut data| Ok((data.get_var_int()?.0, data.to_vec())))
        .collect()
}

fn has_text(data: &[u8], text: &str) -> bool {
    data.windows(text.len()).any(|part| part == text.as_bytes())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn java_players_see_the_models_of_a_mob() -> TestResult {
    const OLD: JavaMinecraftVersion = JavaMinecraftVersion::V_1_21;
    let new = CURRENT_MC_VERSION;
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let part = |model: &str, pivot, movement| Part {
        model: model.into(),
        pivot,
        movement,
    };
    let parts = vec![
        part("looks:golem_body", [8.0, 0.0, 8.0], None),
        part("looks:golem_head", [8.0, 24.0, 8.0], Some(Movement::Head)),
    ];
    let definition = Definition {
        java_look: Some(JavaLook { scale: 1.0, parts }),
        ..Definition::of(&EntityType::ZOMBIE)
    };
    let golem = custom_mob::add("looks:golem", definition)?;
    let golem = from_type(golem, Vector3::default(), &world, Uuid::new_v4());
    let mob = golem.get_entity();
    let living = golem.get_living_entity().unwrap();
    let sword = ItemStack::new(1, &Item::IRON_SWORD);
    (living.entity_equipment.lock().unwrap()).put(&EquipmentSlot::MAIN_HAND, sword);
    world.entity_tracker.add_entity(&golem, &world);
    let tracked = world.entity_tracker.get_tracked_entity(mob.entity_id);
    let tracked = tracked.ok_or("not tracked")?;

    let mut client = Client::new(&server, new)?;
    client.packets().await?;
    tracked.add_pairing(&client.player);
    let packets = client.packets().await?;
    let [body, head] = [mob.entity_id + 1, mob.entity_id + 2];
    let spawned = of::<CSpawnEntity>(&packets, new).into_iter();
    let spawned: Result<Vec<_>, _> = spawned
        .map(|mut data| {
            let spawn = CSpawnEntity::read_packet_data(&mut data, &new)?;
            Ok::<_, ReadingError>((spawn.entity_id.0, spawn.r#type.0))
        })
        .collect();
    let [zombie, display] =
        [&EntityType::ZOMBIE, &EntityType::ITEM_DISPLAY].map(|entity| i32::from(entity.id));
    let expected = [(mob.entity_id, zombie), (body, display), (head, display)];
    assert_eq!(spawned?, expected);
    let mut riders = of::<CSetPassengers>(&packets, new);
    let mut riders = riders.pop().ok_or("nobody rides it")?;
    for expected in [mob.entity_id, 2, body, head] {
        assert_eq!(riders.get_var_int()?.0, expected);
    }
    // The client doesn't draw the mob. What it holds would stay visible.
    let is_hidden = |data: &[u8]| data.ends_with(&[0, 0, 0b10_0000, 255]);
    let data = entity_data(&packets)?;
    let of_mob = data.iter().filter(|(id, _)| *id == mob.entity_id);
    assert!(is_hidden(&of_mob.last().ok_or("it is visible")?.1));
    assert!(of::<CSetEquipment>(&packets, new).is_empty());
    for (id, model) in [(body, "looks:golem_body"), (head, "looks:golem_head")] {
        assert!(
            data.iter()
                .any(|(of, data)| *of == id && has_text(data, model))
        );
    }

    // Older games don't know these models.
    let mut old_client = Client::new(&server, OLD)?;
    old_client.packets().await?;
    tracked.add_pairing(&old_client.player);
    let packets = old_client.packets().await?;
    assert_eq!(of::<CSpawnEntity>(&packets, OLD).len(), 1);
    assert_eq!(of::<CSetEquipment>(&packets, OLD).len(), 1);

    let changes = async |client: &mut Client| {
        // As many ticks as there are between two poses
        (0..3).for_each(|_| tracked.send_changes(&world));
        entity_data(&client.packets().await?)
    };
    changes(&mut client).await?;
    assert_eq!(changes(&mut client).await?, []);
    mob.head_yaw.store(40.0);
    let moved = changes(&mut client).await?;
    assert_eq!(moved.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [head]);
    // Its name is over the displays, because the client shows none over an invisible mob.
    golem.set_custom_name(TextComponent::text("Rocky"));
    let named = changes(&mut client).await?;
    let is_named = |(id, data): &(i32, Vec<u8>)| *id == body && has_text(data, "Rocky");
    assert!(named.iter().any(is_named));
    let of_mob = named.iter().find(|(id, _)| *id == mob.entity_id);
    assert!(is_hidden(&of_mob.ok_or("no change")?.1));
    living.hurt_cooldown.store(20, Relaxed);
    let hurt = changes(&mut client).await?;
    for (id, model) in [(body, "looks:golem_body"), (head, "looks:golem_head")] {
        assert!(
            hurt.iter()
                .any(|(of, data)| *of == id && has_text(data, model))
        );
    }

    world.entity_tracker.remove_entity(golem.as_ref(), &world);
    let packets = client.packets().await?;
    let mut removed = of::<CRemoveEntities>(&packets, new);
    let mut removed = removed.pop().ok_or("it stays")?;
    for expected in [3, mob.entity_id, body, head] {
        assert_eq!(removed.get_var_int()?.0, expected);
    }
    server.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn picking_a_mob_gives_the_item_that_spawns_it() -> TestResult {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let golem = custom_mob::add("picks:golem", Definition::of(&EntityType::HUSK))?;
    let mob = from_type(golem, Vector3::default(), &world, Uuid::new_v4());
    let spawns = |item: &ItemStack| {
        let data = item.get_data_component::<EntityDataImpl>();
        let spawned = data.and_then(EntityDataImpl::get_entity_type);
        spawned.map(EntityType::full_name)
    };
    let of_base = mob.get_pick_result().ok_or("no egg")?;
    assert_eq!(of_base.item, &Item::HUSK_SPAWN_EGG);
    assert_eq!(spawns(&of_base).as_deref(), Some("picks:golem"));

    let data = EntityDataImpl {
        entity_type: Some(golem),
        nbt: None,
    };
    let patch = vec![(DataComponent::EntityData, Some(data.to_dyn()))];
    let egg = custom_item::add("picks:egg", &Item::PAPER, patch, None)?;
    let own = mob.get_pick_result().ok_or("no egg")?;
    assert_eq!(own.item.registry_key, egg.registry_key);
    let husk = from_type(
        &EntityType::HUSK,
        Vector3::default(),
        &world,
        Uuid::new_v4(),
    );
    let of_husk = husk.get_pick_result().ok_or("no egg")?;
    assert_eq!(spawns(&of_husk).as_deref(), Some("minecraft:husk"));
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bedrock_players_see_a_mob_or_its_base() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let was_there_before = bedrock_client(&server).await?;
    was_there_before.built_in_pack.store(built_in_pack());
    let with_look = Definition {
        bedrock_look: Some(BedrockLook {
            files: BTreeMap::new(),
        }),
        ..Definition::of(&EntityType::CREAKING)
    };
    let golem = custom_mob::add("bedrock:golem", with_look)?;
    let plain = custom_mob::add("bedrock:plain", Definition::of(&EntityType::CREAKING))?;
    let knows_it = bedrock_client(&server).await?;
    knows_it.built_in_pack.store(built_in_pack());

    for (client, mob, name, has_properties) in [
        (&knows_it, golem, "bedrock:golem", false),
        (&knows_it, plain, "creaking", true),
        (&was_there_before, golem, "creaking", true),
    ] {
        let mob = from_type(mob, Vector3::default(), &world, Uuid::new_v4());
        let mut packets = Vec::new();
        mob.send_bedrock_spawn_packets(client, &mut |packet| packets.push(packet));
        let mut payload = packets[0].as_ref();
        assert_eq!(VarUInt::read(&mut payload)?.0 as i32, CAddActor::PACKET_ID);
        let spawn = CAddActor::read(&mut payload)?;
        assert_eq!(spawn.actor_type, name);
        let properties = spawn.synced_properties.int_entries_list;
        assert_eq!(!properties.is_empty(), has_properties, "{name}");
    }
    server.shutdown().await;
    Ok(())
}
