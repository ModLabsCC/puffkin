use std::sync::{Arc, Mutex};

use puffkin_core::{
    entity::{EntityBase, falling::FallingEntity},
    plugin::{
        BoxFuture, EventRwHandler,
        api::events::{
            EventPriority,
            block::anvil_damage::{AnvilDamageCause, AnvilDamageEvent},
        },
    },
    server::Server,
    world::World,
};
use puffkin_data::{
    Block, BlockStateId,
    block_properties::{Facing, Property},
    damage::DamageType,
    dimension::Dimension,
    packet::CURRENT_MC_VERSION,
    world::WorldEvent,
};
use puffkin_inventory::screen_handler::InventoryPlayer;
use puffkin_nbt::compound::NbtCompound;
use puffkin_protocol::{
    java::{
        client::play::{CKeepAlive, CWorldEvent},
        packet_decoder::TCPNetworkDecoder,
    },
    packet::MultiVersionJavaPacket,
    ser::NetworkReadExt,
};
use puffkin_util::math::position::BlockPos;
use puffkin_world::{block::BlockStateCodec, chunk::ChunkData, world::BlockFlags};

use crate::test_support;

const POS: BlockPos = BlockPos::new(0, 64, 0);
/// Each use has a chance of 12% to damage the anvil.
const USES: usize = 200;

#[derive(Clone, Copy, Default)]
enum Answer {
    #[default]
    Allow,
    Cancel,
    Become(BlockStateId),
}

#[derive(Debug, PartialEq, Eq)]
struct Damage {
    player: Option<String>,
    cause: AnvilDamageCause,
    old: BlockStateId,
    new: BlockStateId,
}

#[derive(Default)]
struct Smith {
    answer: Mutex<Answer>,
    seen: Mutex<Vec<Damage>>,
}

impl EventRwHandler<AnvilDamageEvent> for Smith {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        event: &'a mut AnvilDamageEvent,
    ) -> BoxFuture<'a, ()> {
        self.seen.lock().unwrap().push(Damage {
            player: event.player.as_ref().map(|p| p.gameprofile.name.clone()),
            cause: event.cause,
            old: event.old_state_id,
            new: event.new_state_id,
        });
        let answer = *self.answer.lock().unwrap();
        match answer {
            Answer::Allow => {}
            Answer::Cancel => event.cancelled = true,
            Answer::Become(state_id) => event.new_state_id = state_id,
        }
        Box::pin(async {})
    }
}

impl Smith {
    fn register(server: &Server) -> Arc<Self> {
        let smith = Arc::new(Self::default());
        let plugins = &server.plugin_manager;
        plugins.register_blocking::<AnvilDamageEvent, _>(
            smith.clone(),
            EventPriority::Normal,
            None,
        );
        smith
    }

    fn answer(&self, answer: Answer) {
        *self.answer.lock().unwrap() = answer;
    }

    fn take_seen(&self) -> Vec<Damage> {
        std::mem::take(&mut *self.seen.lock().unwrap())
    }
}

/// A new, a chipped and a damaged anvil.
fn stages() -> [BlockStateId; 3] {
    let facing = [Property::Facing(Facing::East)];
    [&Block::ANVIL, &Block::CHIPPED_ANVIL, &Block::DAMAGED_ANVIL]
        .map(|anvil| anvil.from_properties(&facing).to_state_id(anvil))
}

fn overworld(server: &Server) -> Arc<World> {
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let chunk = ChunkData::empty_sync(0, 0);
    (world.level.loaded_chunks).insert(POS.chunk_position(), chunk);
    world
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_decide_whether_using_an_anvil_damages_it() -> Result<(), Box<dyn std::error::Error>>
{
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = overworld(&server);
    let (player, peer) = test_support::java_sound_recipient(&server, &world, "Alex")?;
    let mut decoder = TCPNetworkDecoder::new(tokio::io::BufReader::new(peer));
    player.get_entity().set_pos(POS.to_f64());
    player.open_container_pos.store(Some(POS));

    let [new, chipped, damaged] = stages();
    let place = |state_id| world.set_block_state(&POS, state_id, BlockFlags::empty());
    let standing = || world.get_block_state_id(&POS);
    // Uses it until it is another block.
    let use_until_changed = || {
        let before = standing();
        (0..USES).any(|_| {
            player.use_anvil();
            standing() != before
        })
    };
    let mut sounds = async |marker| -> Result<Vec<i32>, Box<dyn std::error::Error>> {
        let client = player.client.java().ok_or("missing Java client")?;
        assert!(client.try_send_packet(&CKeepAlive::new(marker)));
        let version = CURRENT_MC_VERSION;
        let packets =
            test_support::read_java_packets_through_marker(&mut decoder, version, marker).await?;
        packets
            .iter()
            .filter(|packet| packet.id == CWorldEvent::to_id(version))
            .map(|packet| Ok(packet.payload.as_ref().get_i32_be()?))
            .collect()
    };
    let (used, broken) = (
        WorldEvent::SoundAnvilUsed as i32,
        WorldEvent::SoundAnvilBroken as i32,
    );

    // Without a plugin.
    place(new);
    for stage in [chipped, damaged, BlockStateId::AIR] {
        assert!(use_until_changed());
        assert_eq!(standing(), stage);
    }
    let heard = sounds(1).await?;
    assert_eq!(heard.iter().filter(|sound| **sound == broken).count(), 1);
    assert_eq!(heard.last(), Some(&broken));

    let smith = Smith::register(&server);
    let by_alex = |old, new| Damage {
        player: Some("Alex".to_owned()),
        cause: AnvilDamageCause::Used,
        old,
        new,
    };

    smith.answer(Answer::Cancel);
    place(damaged);
    assert!(!use_until_changed());
    let refused = smith.take_seen();
    assert!(!refused.is_empty());
    for damage in refused {
        assert_eq!(damage, by_alex(damaged, BlockStateId::AIR));
    }
    assert_eq!(sounds(2).await?, vec![used; USES]);

    smith.answer(Answer::Become(new));
    assert!(use_until_changed());
    assert_eq!(standing(), new);
    assert_eq!(smith.take_seen(), [by_alex(damaged, BlockStateId::AIR)]);
    smith.answer(Answer::Become(BlockStateId::AIR));
    assert!(use_until_changed());
    assert_eq!(standing(), BlockStateId::AIR);
    assert_eq!(smith.take_seen(), [by_alex(new, chipped)]);
    assert_eq!(sounds(3).await?.last(), Some(&broken));

    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_decide_whether_a_fall_damages_an_anvil() -> Result<(), Box<dyn std::error::Error>>
{
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = overworld(&server);
    let [new, chipped, damaged] = stages();
    let smith = Smith::register(&server);

    // From this high, a fall always damages it.
    let fall = |state_id| {
        let above = POS.up_height(30);
        world.set_block_state(&above, state_id, BlockFlags::empty());
        let anvil = FallingEntity::replace_spawn(&world, above, state_id).unwrap();
        anvil.set_hurts_entities(2.0, 40);
        anvil.cause_fall_damage_from(&*anvil, 30.0, 1.0, DamageType::FALL);
        let mut saved = NbtCompound::new();
        anvil.write_custom_nbt(&mut saved);
        let state_id = BlockStateCodec::state_from_nbt(saved.get("BlockState").unwrap()).unwrap();
        (state_id, saved.get_bool("CancelDrop").unwrap())
    };
    let fell = |old, new| Damage {
        player: None,
        cause: AnvilDamageCause::Fell,
        old,
        new,
    };
    for (given, state_id, lands_as, is_gone) in [
        (Answer::Allow, new, chipped, false),
        (Answer::Allow, damaged, damaged, true),
        (Answer::Cancel, damaged, damaged, false),
        (Answer::Become(BlockStateId::AIR), new, new, true),
        (Answer::Become(new), damaged, new, false),
    ] {
        smith.answer(given);
        assert_eq!(fall(state_id), (lands_as, is_gone));
        let next = if state_id == new {
            chipped
        } else {
            BlockStateId::AIR
        };
        assert_eq!(smith.take_seen(), [fell(state_id, next)]);
    }
    server.shutdown().await;
    Ok(())
}
