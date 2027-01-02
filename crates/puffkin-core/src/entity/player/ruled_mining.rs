//! How players mine blocks that have a [`BreakingRule`].
//!
//! A Java client breaks a block by the hardness that it knows. While a player mines one with a
//! rule, their client gets a break speed of 0. The server counts the time, shows the cracks and
//! breaks the block.

use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering},
};

use puffkin_data::{
    Block, BlockState, attributes::Attributes, item_stack::ItemStack, world::WorldEvent,
};
use puffkin_protocol::java::client::play::{
    CSetBlockDestroyStage, CUpdateAttributes, CWorldEvent, Property,
};
use puffkin_util::{GameMode, math::position::BlockPos};
use puffkin_world::clip::{ClipBlock, ClipContext, ClipFluid};

use super::Player;
use crate::{
    block,
    entity::{EntityBase, attributes::java_property},
    net::{ClientPlatform, java::block_mod},
    world::{
        BlockBreakingProgress, World, block_displays::has_display, breaking_rules::BreakingRule,
    },
};

/// A client that mines swings in every tick, also when it says nothing else. So the player has let
/// go when it didn't for this long.
const LET_GO_TICKS: i32 = 10;
/// Whoever clicks doesn't swing again this soon, only whoever holds the button.
const HELD_TICKS: i32 = 2;
/// Vanilla `MultiPlayerGameMode.destroyDelay`.
const DESTROY_DELAY: i32 = 5;
/// Clients forget cracks after 400 ticks.
const TICKS_BETWEEN_CRACKS: i32 = 200;

#[derive(Default)]
pub struct RuledMining {
    /// The block that the player mines has a rule. A Java client has a break speed of 0 then.
    is_active: AtomicBool,
    /// How much of the block is broken, as the bits of an `f32`.
    progress: AtomicU32,
    /// The client took the block for broken once, and doesn't say when the player lets go then.
    is_silent: AtomicBool,
    last_swing: AtomicI32,
    /// The last tick of the pause after a block.
    pause_end: AtomicI32,
}

impl Player {
    fn now(&self) -> i32 {
        self.tick_counter.load(Ordering::Relaxed)
    }

    fn last_mining_pos(&self) -> BlockPos {
        *self
            .mining_pos
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Whether the player has the right tool for the block, or it needs none.
    #[must_use]
    pub fn has_right_tool(
        &self,
        world: &World,
        position: &BlockPos,
        state: &BlockState,
        block: &'static Block,
    ) -> bool {
        world.breaking_rules.get(self, position, block).map_or_else(
            || self.can_harvest(state, block),
            |rule| rule.is_right_tool(&self.inventory.held_item(), state, block),
        )
    }

    /// The part of the block that the player breaks in a tick.
    pub(crate) fn breaking_speed(
        &self,
        world: &World,
        position: &BlockPos,
        state: &BlockState,
        block: &'static Block,
    ) -> f32 {
        world.breaking_rules.get(self, position, block).map_or_else(
            || block::calc_block_breaking(self, state, block),
            |rule| rule.progress(self, state, block),
        )
    }

    /// Whether the block drops something for the player.
    pub(super) fn gets_drops(
        &self,
        held: &ItemStack,
        state: &BlockState,
        block: &'static Block,
        rule: Option<&BreakingRule>,
    ) -> bool {
        rule.map_or_else(
            || self.can_harvest(state, block),
            |rule| rule.has_drops(held, state, block),
        )
    }

    /// Shows that the player starts to mine, and remembers what.
    pub(crate) fn start_mining(&self, world: &World, position: BlockPos, speed: f32) {
        self.mining.store(true, Ordering::Relaxed);
        *self
            .mining_pos
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = position;
        let stage = (speed * 10.0) as i32;
        self.current_block_breaking_speed
            .store(speed.to_bits(), Ordering::Relaxed);
        world.reveal_blocks_around(&position);
        world.set_block_breaking(
            self.get_entity(),
            position,
            BlockBreakingProgress::Start { stage, speed },
        );
        self.current_block_destroy_stage
            .store(stage, Ordering::Relaxed);
    }

    /// Whether the player already mines this block, and it has a rule.
    pub(crate) fn is_ruled_mining(&self, position: BlockPos) -> bool {
        self.ruled_mining.is_active.load(Ordering::Relaxed)
            && self.mining.load(Ordering::Relaxed)
            && self.last_mining_pos() == position
    }

    /// The player starts to mine a block with a rule, or goes on. `is_gone` if the client takes it
    /// for broken already.
    pub(crate) fn mine_ruled(
        &self,
        world: &Arc<World>,
        position: BlockPos,
        speed: f32,
        is_gone: bool,
    ) {
        if !self.is_ruled_mining(position) {
            self.start_mining_time.store(self.now(), Ordering::Relaxed);
            self.set_ruled_mining(true);
            self.start_mining(world, position, speed);
        }
        self.ruled_mining
            .is_silent
            .store(is_gone, Ordering::Relaxed);
        if is_gone {
            self.sync_block_state(world, position);
        }
    }

    /// Stops mining if the block has a rule.
    pub(crate) fn stop_ruled_mining_in(&self, world: &World) {
        if self.ruled_mining.is_active.load(Ordering::Relaxed) {
            self.stop_mining_in(world);
        }
    }

    /// Lets a Java client break blocks by itself again, or not.
    pub(super) fn set_ruled_mining(&self, is_active: bool) {
        let was_active = (self.ruled_mining.is_active).swap(is_active, Ordering::Relaxed);
        if was_active == is_active {
            return;
        }
        self.ruled_mining.progress.store(0, Ordering::Relaxed);
        if let ClientPlatform::Java(_) = self.client.as_ref() {
            if !is_active {
                let cracks = CSetBlockDestroyStage::new(self.cracks_id(), BlockPos::ZERO, -1);
                self.try_send_client_packet(&cracks);
            }
            self.send_break_speed(is_active);
        }
    }

    fn send_break_speed(&self, is_held: bool) {
        let attribute = &Attributes::BLOCK_BREAK_SPEED;
        let property = if is_held {
            Property::new(i32::from(attribute.id).into(), 0.0, Vec::new())
        } else {
            let attributes = (self.living_entity.attributes.read())
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let modifiers = attributes.get(&attribute.id);
            let modifiers = modifiers.map_or(&[][..], |instance| &instance.modifiers);
            let base = self.living_entity.get_attribute_base(attribute);
            java_property(attribute, base, modifiers)
        };
        let id = self.entity_id().into();
        self.try_send_client_packet(&CUpdateAttributes::new(id, vec![property]));
    }

    /// Everyone has just got the real break speed, also the client of this player.
    pub(crate) fn hold_break_speed_again(&self) {
        if self.ruled_mining.is_active.load(Ordering::Relaxed) {
            self.send_break_speed(true);
        }
    }

    /// The client removes the cracks of its own player in every tick, so these belong to nobody.
    fn cracks_id(&self) -> puffkin_protocol::VarInt {
        (!self.entity_id()).into()
    }

    pub(crate) fn show_ruled_cracks(&self, position: BlockPos, stage: i32) {
        if self.ruled_mining.is_active.load(Ordering::Relaxed) {
            let cracks = CSetBlockDestroyStage::new(self.cracks_id(), position, stage as i8);
            self.try_send_client_packet(&cracks);
        }
    }

    /// Breaks a bit more of the block. Returns how much of it is broken.
    pub(super) fn add_ruled_progress(&self, speed: f32) -> f32 {
        let progress = f32::from_bits(self.ruled_mining.progress.load(Ordering::Relaxed));
        if self.now() <= self.ruled_mining.pause_end.load(Ordering::Relaxed) {
            return progress;
        }
        let progress = progress + speed;
        (self.ruled_mining.progress).store(progress.to_bits(), Ordering::Relaxed);
        progress
    }

    /// Whether the cracks have to be sent again, although they are the same.
    pub(super) fn repeats_cracks(&self) -> bool {
        let time = self.now() - self.start_mining_time.load(Ordering::Relaxed);
        self.ruled_mining.is_active.load(Ordering::Relaxed) && time % TICKS_BETWEEN_CRACKS == 0
    }

    /// Whether the player can't go on with a block that has a rule, or doesn't want to.
    pub(super) fn has_left_ruled(&self, position: &BlockPos, block: &Block) -> bool {
        let silence = self.now() - self.ruled_mining.last_swing.load(Ordering::Relaxed);
        self.ruled_mining.is_silent.load(Ordering::Relaxed) && silence > LET_GO_TICKS
            || !self.can_mine_ruled(position, block)
    }

    fn can_mine_ruled(&self, position: &BlockPos, block: &Block) -> bool {
        self.gamemode.load() != GameMode::Creative
            && !self.block_action_restricted(block)
            && self.can_interact_with_block_at(position, 1.0)
    }

    /// Breaks a block that the client doesn't break by itself.
    pub(crate) fn break_ruled(self: &Arc<Self>, world: &Arc<World>, position: BlockPos) {
        let state = world.get_block_state_id(&position);
        if self.break_block(world, &position) {
            // The others know it from `break_block`.
            let event = WorldEvent::ParticlesAndSoundDestroyBlock;
            if !has_display(state) {
                let state = state.as_u16().into();
                let packet = CWorldEvent::new(event as i32, position, state, false);
                self.try_send_client_packet(&packet);
            } else if let Some(client) = self.client.java()
                && client.has_block_mod()
                && let Some(event) = block_mod::event(event, position, state)
            {
                client.send_to_block_mod(event);
            }
        }
        self.sync_block_state(world, position);
    }

    /// Breaks the block that the player has mined for long enough.
    pub(super) fn finish_ruled(self: &Arc<Self>, world: &Arc<World>, position: BlockPos) {
        self.stop_mining_in(world);
        (self.ruled_mining.pause_end).store(self.now() + DESTROY_DELAY + 1, Ordering::Relaxed);
        self.break_ruled(world, position);
    }

    /// A Java client swings. If it mines a block, it doesn't say so again after the player has looked
    /// away, or when the block came back.
    pub(crate) fn on_swing(&self) {
        let now = self.now();
        let last = self.ruled_mining.last_swing.swap(now, Ordering::Relaxed);
        let world = self.world();
        if now - last > HELD_TICKS
            || self.mining.load(Ordering::Relaxed)
            || !world.breaking_rules.are_used()
        {
            return;
        }
        let position = self.last_mining_pos();
        let Some(state) = world.get_block_state_if_loaded(&position) else {
            return;
        };
        let block = Block::from_state_id(state.id);
        if !state.is_air()
            && world.breaking_rules.get(self, &position, block).is_some()
            && self.can_mine_ruled(&position, block)
            && self.looks_at(&world, position)
        {
            let speed = self.breaking_speed(&world, &position, state, block);
            self.mine_ruled(&world, position, speed, true);
        }
    }

    fn looks_at(&self, world: &World, position: BlockPos) -> bool {
        let (yaw, pitch) = self.rotation();
        let eyes = self.eye_position();
        let sight = puffkin_util::math::vector3::Vector3::rotation_vector(pitch, yaw);
        let hit = world.clip(&ClipContext::new(
            eyes,
            eyes.add(&(sight * self.block_interaction_range())),
            ClipBlock::Outline,
            ClipFluid::None,
        ));
        !hit.is_miss && hit.block_pos == position
    }
}

#[cfg(test)]
mod tests {
    use puffkin_data::{dimension::Dimension, item::Item, packet::CURRENT_MC_VERSION};
    use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
    use puffkin_protocol::{
        MultiVersionJavaPacket, RawPacket, ServerPacket,
        java::{
            client::play::CKeepAlive,
            packet_decoder::TCPNetworkDecoder,
            server::play::{SPlayerAction, SSwingArm, Status},
        },
        ser::NetworkReadExt,
    };
    use puffkin_util::{Hand, math::vector3::Vector3};
    use puffkin_world::{chunk::ChunkData, world::BlockFlags};
    use tokio::io::{BufReader, DuplexStream};

    use super::*;
    use crate::{
        server::Server,
        test_support,
        world::breaking_rules::{Hardness, RightTool, WithoutTool},
    };

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// In front of the eyes of the miner.
    const ORE: BlockPos = BlockPos::new(8, 65, 10);

    /// A player with a Java client who stands before a block.
    struct Miner {
        server: Arc<Server>,
        world: Arc<World>,
        player: Arc<Player>,
        decoder: TCPNetworkDecoder<BufReader<DuplexStream>>,
        _folder: tempfile::TempDir,
    }

    impl Miner {
        async fn new(block: &Block) -> Result<Self, Box<dyn std::error::Error>> {
            let folder = tempfile::tempdir()?;
            let server = test_support::server(&folder).await?;
            let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
            let chunk = ChunkData::empty_sync(0, 0);
            (world.level.loaded_chunks).insert(ORE.chunk_position(), chunk);
            let (player, peer) = test_support::java_sound_recipient(&server, &world, "Miner")?;
            player.set_client_loaded(true);
            let entity = player.get_entity();
            entity.set_pos(Vector3::new(8.5, 64.0, 8.5));
            entity.set_rotation(0.0, 0.0);
            entity.on_ground.store(true, Ordering::Relaxed);
            let miner = Self {
                server,
                world,
                player,
                decoder: TCPNetworkDecoder::new(BufReader::new(peer)),
                _folder: folder,
            };
            miner.place(block);
            Ok(miner)
        }

        fn place(&self, block: &Block) {
            let state = block.default_state.id;
            (self.world).set_block_state(&ORE, state, BlockFlags::NOTIFY_ALL);
        }

        fn is_there(&self) -> bool {
            !self.world.get_block_state(&ORE).is_air()
        }

        fn act(&self, status: Status) {
            let action = SPlayerAction {
                status: (status as i32).into(),
                position: ORE,
                face: 2,
                sequence: 1.into(),
            };
            let client = self.player.client.java().unwrap();
            client.handle_player_action(&self.player, &action, &self.server);
        }

        /// A tick in which the button is still held, or not.
        fn tick(&self, is_held: bool) {
            self.player.tick();
            if is_held {
                let client = self.player.client.java().unwrap();
                let swing = SSwingArm { hand: 0.into() };
                client.handle_swing_arm(&self.server, &self.player, &swing);
            }
        }

        /// How many ticks it takes until the block is gone, or `None` if it stays.
        fn ticks_until_broken(&self, is_held: bool) -> Option<u32> {
            (1..=400).find(|_| {
                self.tick(is_held);
                !self.is_there()
            })
        }

        async fn packets(&mut self) -> Result<Vec<RawPacket>, Box<dyn std::error::Error>> {
            self.player.try_send_client_packet(&CKeepAlive::new(1));
            test_support::read_java_packets_through_marker(&mut self.decoder, CURRENT_MC_VERSION, 1)
                .await
        }
    }

    fn rule(hardness: Hardness, tool: Option<RightTool>) -> BreakingRule {
        BreakingRule {
            owner: "test".to_owned(),
            hardness,
            tool,
        }
    }

    /// What the client knows about its break speed after these packets.
    fn break_speeds(packets: &[RawPacket]) -> Vec<f64> {
        let id = i32::from(Attributes::BLOCK_BREAK_SPEED.id);
        (packets.iter())
            .filter(|packet| packet.id == CUpdateAttributes::to_id(CURRENT_MC_VERSION))
            .flat_map(|packet| {
                let mut payload = packet.payload.as_ref();
                let update = CUpdateAttributes::read(&mut payload, &CURRENT_MC_VERSION);
                update.unwrap().properties
            })
            .filter(|property| property.id.0 == id)
            .map(|property| property.value)
            .collect()
    }

    /// The stages of the cracks that the client shows, which are not those of its own player.
    fn cracks(packets: &[RawPacket], player: &Player) -> Vec<i8> {
        (packets.iter())
            .filter(|packet| packet.id == CSetBlockDestroyStage::to_id(CURRENT_MC_VERSION))
            .map(|packet| {
                let mut payload = packet.payload.as_ref();
                assert_ne!(payload.get_var_int().unwrap().0, player.entity_id());
                payload.get_i64_be().unwrap();
                payload.get_i8().unwrap()
            })
            .collect()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn rules_decide_how_long_a_tool_takes() -> TestResult {
        use Hardness::{OfBlock, Unbreakable, Value};
        use WithoutTool::{Never, NoDrops, Slower};

        let miner = Miner::new(&Block::BARRIER).await?;
        let (world, player) = (&miner.world, &miner.player);
        let stack = |item| ItemStack::new(1, item);
        let mut drill = stack(&Item::STICK);
        let mut data = NbtCompound::new();
        data.put_list("names", vec![NbtTag::String("test:drill".into())]);
        data.put_float("speed", 12.0);
        data.put_int("level", 5);
        drill.set_custom_data("puffkin", "tool", NbtTag::Compound(data));
        let [stone_pick, iron_pick, diamond_pick, axe] = [
            &Item::STONE_PICKAXE,
            &Item::IRON_PICKAXE,
            &Item::DIAMOND_PICKAXE,
            &Item::IRON_AXE,
        ]
        .map(stack);
        let hand = ItemStack::EMPTY.clone();
        let (barrier, stone) = (&Block::BARRIER, &Block::STONE);
        let tool = |name: &str, level, without| {
            let names = [name.to_owned()].into();
            let tool = RightTool {
                names,
                level,
                without,
            };
            Some(tool)
        };
        let picks = "#minecraft:pickaxes";

        // The seconds as in the formula of the wiki: 1.5 times the hardness with the right tool,
        // 5 times the hardness with another one, divided by the speed of the tool.
        for (block, hardness, tool, held, seconds, drops) in [
            (barrier, OfBlock, None, &iron_pick, None, true),
            (barrier, Value(2.0), None, &hand, Some(3.0), true),
            (
                barrier,
                Value(12.0),
                tool(picks, 2, Never),
                &iron_pick,
                Some(3.0),
                true,
            ),
            (
                barrier,
                Value(12.0),
                tool(picks, 2, Never),
                &stone_pick,
                None,
                false,
            ),
            (
                barrier,
                Value(1.2),
                tool(picks, 3, NoDrops),
                &iron_pick,
                Some(6.0),
                false,
            ),
            (
                barrier,
                Value(1.2),
                tool(picks, 0, Slower),
                &axe,
                Some(6.0),
                true,
            ),
            (
                barrier,
                Value(8.0),
                tool("test:drill", 5, Never),
                &drill,
                Some(1.0),
                true,
            ),
            (
                stone,
                OfBlock,
                tool("stick", 0, NoDrops),
                &diamond_pick,
                Some(0.9375),
                false,
            ),
            (stone, Value(3.0), None, &diamond_pick, Some(0.5625), true),
            (stone, Value(3.0), None, &hand, Some(15.0), false),
            (&Block::DIRT, Unbreakable, None, &hand, None, true),
            (&Block::BEDROCK, Value(0.0), None, &hand, Some(0.05), true),
        ] {
            let rule = rule(hardness, tool);
            let name = format!("{} with {:?}, {rule:?}", block.name, held.get_item());
            miner.place(block);
            player
                .inventory()
                .set_stack_in_hand(Hand::Right, held.clone());
            let state = block.default_state;
            assert_eq!(rule.has_drops(held, state, block), drops, "{name}");
            world.set_breaking_rule_at(ORE, rule)?;
            let speed = player.breaking_speed(world, &ORE, state, block);
            let expected = seconds.map_or(0.0, |seconds| 1.0 / (20.0 * seconds));
            assert!((speed - expected).abs() < 1.0e-6, "{name}: {speed}");
        }
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_server_times_and_shows_what_has_a_rule() -> TestResult {
        let mut miner = Miner::new(&Block::BARRIER).await?;
        let (world, player) = (miner.world.clone(), miner.player.clone());
        // Three seconds by hand
        world.set_breaking_rule_at(ORE, rule(Hardness::Value(2.0), None))?;
        miner.packets().await?;

        miner.act(Status::StartedDigging);
        // Like the client, it adds up sixtieths that are a bit too small
        assert_eq!(miner.ticks_until_broken(false), Some(61));
        let packets = miner.packets().await?;
        assert_eq!(break_speeds(&packets), [0.0, 1.0]);
        let stages = cracks(&packets, &player);
        assert!((0..10).all(|stage| stages.contains(&stage)), "{stages:?}");
        assert_eq!(stages.last(), Some(&-1));
        let broken = (packets.iter())
            .filter(|packet| packet.id == CWorldEvent::to_id(CURRENT_MC_VERSION))
            .filter(|packet| packet.payload.starts_with(&2001i32.to_be_bytes()));
        assert_eq!(broken.count(), 1);
        // The next block has none
        assert!(world.breaking_rules.at(&ORE).is_none());

        // Letting go stops it, and another start begins anew
        miner.place(&Block::BARRIER);
        world.set_breaking_rule_at(ORE, rule(Hardness::Value(2.0), None))?;
        for _ in 0..10 {
            miner.tick(false);
        }
        miner.act(Status::StartedDigging);
        for _ in 0..50 {
            miner.tick(true);
        }
        miner.act(Status::CancelledDigging);
        assert_eq!(break_speeds(&miner.packets().await?), [0.0, 1.0]);
        // The client says nothing when the player looks at the same block again
        assert_eq!(miner.ticks_until_broken(false), None);
        // Two swings show that the button is held
        assert_eq!(miner.ticks_until_broken(true), Some(2 + 61));
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_client_that_is_too_fast_has_to_wait() -> TestResult {
        let mut miner = Miner::new(&Block::DIRT).await?;
        let (world, player) = (miner.world.clone(), miner.player.clone());
        // 3.75 seconds by hand instead of 0.75
        (world.breaking_rules).set_for(&Block::DIRT, rule(Hardness::Value(2.5), None))?;
        miner.packets().await?;

        miner.act(Status::StartedDigging);
        for _ in 0..15 {
            miner.tick(true);
        }
        miner.act(Status::FinishedDigging);
        assert!(miner.is_there());
        assert_eq!(miner.ticks_until_broken(true), Some(61));

        // Grass is gone at once for the client, and comes back
        (world.breaking_rules).set_for(&Block::SHORT_GRASS, rule(Hardness::Value(0.5), None))?;
        miner.place(&Block::SHORT_GRASS);
        miner.act(Status::StartedDigging);
        assert_eq!(miner.ticks_until_broken(false), None);
        miner.act(Status::StartedDigging);
        assert!(miner.ticks_until_broken(true).is_some());
        miner.packets().await?;

        // Such a client doesn't say that the player lets go
        miner.place(&Block::DIRT);
        miner.act(Status::StartedDigging);
        miner.act(Status::FinishedDigging);
        assert_eq!(miner.ticks_until_broken(false), None);
        assert_eq!(break_speeds(&miner.packets().await?), [0.0, 1.0]);

        // Nobody breaks it from far away, or as a spectator
        miner.act(Status::StartedDigging);
        player.get_entity().set_pos(Vector3::new(8.5, 64.0, 0.5));
        assert_eq!(miner.ticks_until_broken(true), None);
        player.get_entity().set_pos(Vector3::new(8.5, 64.0, 8.5));
        miner.act(Status::StartedDigging);
        player.gamemode.store(GameMode::Spectator);
        assert_eq!(miner.ticks_until_broken(true), None);

        // Without the rule, the client breaks it by itself again
        player.gamemode.store(GameMode::Survival);
        miner.act(Status::StartedDigging);
        miner.tick(true);
        world.breaking_rules.remove_all_of("test");
        assert_eq!(miner.ticks_until_broken(true), None);
        assert_eq!(break_speeds(&miner.packets().await?).last(), Some(&1.0));
        miner.act(Status::FinishedDigging);
        assert!(!miner.is_there());
        Ok(())
    }
}
