use super::{AccessorExt, block_on_callback, in_active_context, run_blocking};
use crate::LockIgnorePoison;
use crate::RequireServer;
use crate::entity_data::EntityChange;

use puffkin_data::block_properties::NoteblockInstrument as InternalNoteblockInstrument;
use puffkin_data::block_state::PistonBehavior;
use puffkin_data::{BlockDirection as InternalBlockDirection, BlockId, BlockStateId, custom_block};
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_world::chunk::io::Dirtiable;
use puffkin_world::chunk::{ChunkData, ChunkHeightmapType};
use puffkin_world::world::BlockFlags;
use std::sync::{Arc, LazyLock, Mutex as StdMutex};
use wasmtime::component::{Accessor, HasSelf, Resource};

use crate::puffkin::plugin::common::Position as WitPosition;
use crate::puffkin::plugin::game_rules::{
    GameRule as WitGameRule, GameRuleValue as WitGameRuleValue,
};
use crate::puffkin::plugin::world::{
    Block as WitBlock, BlockDirection as WitBlockDirection, BlockEntityType,
    BlockFlags as WitBlockFlags, BlockPos as WitBlockPos, BlockState as WitBlockState,
    BlockStateInfo as WitBlockStateInfo, BoundingBox as WitBoundingBox, Chunk as WitChunk,
    Flammable as WitFlammable, NoteblockInstrument as WitNoteblockInstrument,
    PistonBehavior as WitPistonBehavior, RayTraceBlockResult as WitRayTraceBlockResult,
    RayTraceEntityResult as WitRayTraceEntityResult, WorldBorder as WitWorldBorder,
    WorldSpawnLocation as WitWorldSpawnLocation,
};
use crate::puffkin::{self, plugin::world::World};
use crate::state::ChunkBuffer;
use crate::state::{PluginChunk, PluginHostState};
use puffkin_core::block::entities::banner::BannerBlockEntity as InternalBannerBlockEntity;
use puffkin_core::block::entities::barrel::BarrelBlockEntity as InternalBarrelBlockEntity;
use puffkin_core::block::entities::beacon::BeaconBlockEntity as InternalBeaconBlockEntity;
use puffkin_core::block::entities::beehive::BeehiveBlockEntity as InternalBeehiveBlockEntity;
use puffkin_core::block::entities::bell::BellBlockEntity as InternalBellBlockEntity;
use puffkin_core::block::entities::blasting_furnace::BlastingFurnaceBlockEntity as InternalBlastingFurnaceBlockEntity;
use puffkin_core::block::entities::brewing_stand::BrewingStandBlockEntity as InternalBrewingStandBlockEntity;
use puffkin_core::block::entities::brushable_block::BrushableBlockBlockEntity as InternalBrushableBlockBlockEntity;
use puffkin_core::block::entities::calibrated_sculk_sensor::CalibratedSculkSensorBlockEntity as InternalCalibratedSculkSensorBlockEntity;
use puffkin_core::block::entities::campfire::CampfireBlockEntity as InternalCampfireBlockEntity;
use puffkin_core::block::entities::chest::ChestBlockEntity as InternalChestBlockEntity;
use puffkin_core::block::entities::chiseled_bookshelf::ChiseledBookshelfBlockEntity as InternalChiseledBookshelfBlockEntity;
use puffkin_core::block::entities::command_block::CommandBlockEntity as InternalCommandBlockEntity;
use puffkin_core::block::entities::comparator::ComparatorBlockEntity as InternalComparatorBlockEntity;
use puffkin_core::block::entities::conduit::ConduitBlockEntity as InternalConduitBlockEntity;
use puffkin_core::block::entities::copper_golem_statue::CopperGolemStatueBlockEntity as InternalCopperGolemStatueBlockEntity;
use puffkin_core::block::entities::crafter::CrafterBlockEntity as InternalCrafterBlockEntity;
use puffkin_core::block::entities::creaking_heart::CreakingHeartBlockEntity as InternalCreakingHeartBlockEntity;
use puffkin_core::block::entities::daylight_detector::DaylightDetectorBlockEntity as InternalDaylightDetectorBlockEntity;
use puffkin_core::block::entities::decorated_pot::DecoratedPotBlockEntity as InternalDecoratedPotBlockEntity;
use puffkin_core::block::entities::dispenser::DispenserBlockEntity as InternalDispenserBlockEntity;
use puffkin_core::block::entities::dropper::DropperBlockEntity as InternalDropperBlockEntity;
use puffkin_core::block::entities::enchanting_table::EnchantingTableBlockEntity as InternalEnchantingTableBlockEntity;
use puffkin_core::block::entities::end_gateway::EndGatewayBlockEntity as InternalEndGatewayBlockEntity;
use puffkin_core::block::entities::end_portal::EndPortalBlockEntity as InternalEndPortalBlockEntity;
use puffkin_core::block::entities::ender_chest::EnderChestBlockEntity as InternalEnderChestBlockEntity;
use puffkin_core::block::entities::furnace::FurnaceBlockEntity as InternalFurnaceBlockEntity;
use puffkin_core::block::entities::hanging_sign::HangingSignBlockEntity as InternalHangingSignBlockEntity;
use puffkin_core::block::entities::hopper::HopperBlockEntity as InternalHopperBlockEntity;
use puffkin_core::block::entities::jigsaw_block::JigsawBlockEntity as InternalJigsawBlockEntity;
use puffkin_core::block::entities::jukebox::JukeboxBlockEntity as InternalJukeboxBlockEntity;
use puffkin_core::block::entities::lectern::LecternBlockEntity as InternalLecternBlockEntity;
use puffkin_core::block::entities::map::MapBlockEntity as InternalMapBlockEntity;
use puffkin_core::block::entities::mob_spawner::MobSpawnerBlockEntity as InternalMobSpawnerBlockEntity;
use puffkin_core::block::entities::piston::PistonBlockEntity as InternalPistonBlockEntity;
use puffkin_core::block::entities::potent_sulfur::PotentSulfurBlockEntity as InternalPotentSulfurBlockEntity;
use puffkin_core::block::entities::sculk_catalyst::SculkCatalystBlockEntity as InternalSculkCatalystBlockEntity;
use puffkin_core::block::entities::sculk_sensor::SculkSensorBlockEntity as InternalSculkSensorBlockEntity;
use puffkin_core::block::entities::sculk_shrieker::SculkShriekerBlockEntity as InternalSculkShriekerBlockEntity;
use puffkin_core::block::entities::shelf::ShelfBlockEntity as InternalShelfBlockEntity;
use puffkin_core::block::entities::shulker_box::ShulkerBoxBlockEntity as InternalShulkerBoxBlockEntity;
use puffkin_core::block::entities::sign::SignBlockEntity as InternalSignBlockEntity;
use puffkin_core::block::entities::skull::SkullBlockEntity as InternalSkullBlockEntity;
use puffkin_core::block::entities::smoker::SmokerBlockEntity as InternalSmokerBlockEntity;
use puffkin_core::block::entities::structure_block::StructureBlockBlockEntity as InternalStructureBlockBlockEntity;
use puffkin_core::block::entities::test_block::TestBlockBlockEntity as InternalTestBlockBlockEntity;
use puffkin_core::block::entities::test_instance_block::TestInstanceBlockBlockEntity as InternalTestInstanceBlockBlockEntity;
use puffkin_core::block::entities::trapped_chest::TrappedChestBlockEntity as InternalTrappedChestBlockEntity;
use puffkin_core::block::entities::trial_spawner::TrialSpawnerBlockEntity as InternalTrialSpawnerBlockEntity;
use puffkin_core::block::entities::vault::VaultBlockEntity as InternalVaultBlockEntity;
use puffkin_core::entity::mob::equipment::EQUIPMENT_REGISTRY;
use puffkin_core::entity::mob::spawn::{EntitySpawnReason, finalize_spawn};
use puffkin_core::entity::r#type::{load_entity, self_and_passengers};
use puffkin_core::world::explosion::ExplosionInteraction;
use puffkin_data::game_rules::{GameRule, GameRuleValue};

pub(crate) fn from_wit_game_rule(rule: WitGameRule) -> GameRule {
    // The WIT enum is sorted by name, but the server's follows the network IDs.
    static BY_NAME: LazyLock<Vec<&GameRule>> = LazyLock::new(|| {
        let mut rules: Vec<_> = GameRule::all().iter().collect();
        rules.sort_by_key(ToString::to_string);
        rules
    });
    BY_NAME[rule as usize].clone()
}

pub(crate) fn to_wit_game_rule_value(value: &GameRuleValue<i64, bool>) -> WitGameRuleValue {
    match *value {
        GameRuleValue::Int(v) => {
            WitGameRuleValue::Int(v.clamp(i32::MIN as i64, i32::MAX as i64) as i32)
        }
        GameRuleValue::Bool(v) => WitGameRuleValue::Bool(v),
    }
}

pub(crate) const fn from_wit_game_rule_value(value: WitGameRuleValue) -> GameRuleValue<i64, bool> {
    match value {
        WitGameRuleValue::Int(v) => GameRuleValue::Int(v as i64),
        WitGameRuleValue::Bool(v) => GameRuleValue::Bool(v),
    }
}

fn from_wit_block_flags(flags: WitBlockFlags) -> BlockFlags {
    let mut internal = BlockFlags::empty();
    if flags.contains(WitBlockFlags::NOTIFY_NEIGHBORS) {
        internal |= BlockFlags::NOTIFY_NEIGHBORS;
    }
    if flags.contains(WitBlockFlags::NOTIFY_LISTENERS) {
        internal |= BlockFlags::NOTIFY_LISTENERS;
    }
    if flags.contains(WitBlockFlags::FORCE_STATE) {
        internal |= BlockFlags::FORCE_STATE;
    }
    if flags.contains(WitBlockFlags::SKIP_DROPS) {
        internal |= BlockFlags::SKIP_DROPS;
    }
    if flags.contains(WitBlockFlags::MOVED) {
        internal |= BlockFlags::MOVED;
    }
    if flags.contains(WitBlockFlags::SKIP_REDSTONE_WIRE_STATE_REPLACEMENT) {
        internal |= BlockFlags::SKIP_REDSTONE_WIRE_STATE_REPLACEMENT;
    }
    if flags.contains(WitBlockFlags::SKIP_BLOCK_ENTITY_REPLACED_CALLBACK) {
        internal |= BlockFlags::SKIP_BLOCK_ENTITY_REPLACED_CALLBACK;
    }
    if flags.contains(WitBlockFlags::SKIP_BLOCK_ADDED_CALLBACK) {
        internal |= BlockFlags::SKIP_BLOCK_ADDED_CALLBACK;
    }
    internal
}

fn world_from_state(
    state: &PluginHostState,
    world: &Resource<World>,
) -> wasmtime::Result<Arc<puffkin_core::world::World>> {
    Ok(state.get(world)?.clone())
}

async fn set_block_state_with_store(
    accessor: &Accessor<PluginHostState, HasSelf<PluginHostState>>,
    world: Resource<World>,
    pos: WitBlockPos,
    state: u16,
    update_flags: WitBlockFlags,
) -> wasmtime::Result<()> {
    let Some(state_id) = BlockStateId::from_raw(state) else {
        return Err(wasmtime::Error::msg("Invalid BlockStateId"));
    };
    let internal_pos = BlockPos::new(pos.x, pos.y, pos.z);
    let internal_flags = from_wit_block_flags(update_flags);
    let world = accessor.with(|mut host| world_from_state(host.get(), &world))?;

    run_blocking(accessor, move || {
        world.set_block_state(&internal_pos, state_id, internal_flags);
    })
    .await
}

pub(crate) const fn to_wasm_block_direction(dir: InternalBlockDirection) -> WitBlockDirection {
    match dir {
        InternalBlockDirection::Down => WitBlockDirection::Down,
        InternalBlockDirection::Up => WitBlockDirection::Up,
        InternalBlockDirection::North => WitBlockDirection::North,
        InternalBlockDirection::South => WitBlockDirection::South,
        InternalBlockDirection::West => WitBlockDirection::West,
        InternalBlockDirection::East => WitBlockDirection::East,
    }
}

pub(crate) const fn to_wit_noteblock_instrument(
    instr: InternalNoteblockInstrument,
) -> WitNoteblockInstrument {
    match instr {
        InternalNoteblockInstrument::Harp => WitNoteblockInstrument::Harp,
        InternalNoteblockInstrument::Basedrum => WitNoteblockInstrument::Basedrum,
        InternalNoteblockInstrument::Snare => WitNoteblockInstrument::Snare,
        InternalNoteblockInstrument::Hat => WitNoteblockInstrument::Hat,
        InternalNoteblockInstrument::Bass => WitNoteblockInstrument::Bass,
        InternalNoteblockInstrument::Flute => WitNoteblockInstrument::Flute,
        InternalNoteblockInstrument::Bell => WitNoteblockInstrument::Bell,
        InternalNoteblockInstrument::Guitar => WitNoteblockInstrument::Guitar,
        InternalNoteblockInstrument::Chime => WitNoteblockInstrument::Chime,
        InternalNoteblockInstrument::Xylophone => WitNoteblockInstrument::Xylophone,
        InternalNoteblockInstrument::IronXylophone => WitNoteblockInstrument::IronXylophone,
        InternalNoteblockInstrument::CowBell => WitNoteblockInstrument::CowBell,
        InternalNoteblockInstrument::Didgeridoo => WitNoteblockInstrument::Didgeridoo,
        InternalNoteblockInstrument::Bit => WitNoteblockInstrument::Bit,
        InternalNoteblockInstrument::Banjo => WitNoteblockInstrument::Banjo,
        InternalNoteblockInstrument::Pling => WitNoteblockInstrument::Pling,
        InternalNoteblockInstrument::Trumpet => WitNoteblockInstrument::Trumpet,
        InternalNoteblockInstrument::TrumpetExposed => WitNoteblockInstrument::TrumpetExposed,
        InternalNoteblockInstrument::TrumpetOxidized => WitNoteblockInstrument::TrumpetOxidized,
        InternalNoteblockInstrument::TrumpetWeathered => WitNoteblockInstrument::TrumpetWeathered,
        InternalNoteblockInstrument::Zombie => WitNoteblockInstrument::Zombie,
        InternalNoteblockInstrument::Skeleton => WitNoteblockInstrument::Skeleton,
        InternalNoteblockInstrument::Creeper => WitNoteblockInstrument::Creeper,
        InternalNoteblockInstrument::Dragon => WitNoteblockInstrument::Dragon,
        InternalNoteblockInstrument::WitherSkeleton => WitNoteblockInstrument::WitherSkeleton,
        InternalNoteblockInstrument::Piglin => WitNoteblockInstrument::Piglin,
        InternalNoteblockInstrument::CustomHead => WitNoteblockInstrument::CustomHead,
    }
}

pub(crate) const fn to_wit_bounding_box(
    bb: puffkin_util::math::boundingbox::BoundingBox,
) -> WitBoundingBox {
    WitBoundingBox {
        min: (bb.min.x, bb.min.y, bb.min.z),
        max: (bb.max.x, bb.max.y, bb.max.z),
    }
}

pub(crate) fn to_wit_block(block: &puffkin_data::Block) -> WitBlock {
    WitBlock {
        id: block.id.as_u16(),
        name: block.name.to_string(),
        hardness: block.hardness,
        blast_resistance: block.blast_resistance,
        map_color: block.map_color,
        slipperiness: block.slipperiness,
        velocity_multiplier: block.velocity_multiplier,
        jump_velocity_multiplier: block.jump_velocity_multiplier,
        item_id: block.item_id,
        default_state_id: block.default_state.id.as_u16(),
        state_ids: block.states.iter().map(|s| s.id.as_u16()).collect(),
        is_solid: block.is_solid(),
        is_air: block.is_air(),
        is_flammable: block.flammable.is_some(),
        flammable: block.flammable.as_ref().map(|f| WitFlammable {
            spread_chance: f.spread_chance,
            burn_chance: f.burn_chance,
        }),
    }
}

pub(crate) fn to_wit_block_state(
    state: &puffkin_data::BlockState,
    pos: Option<&BlockPos>,
) -> WitBlockState {
    let dummy_pos = BlockPos::new(0, 0, 0);
    let internal_pos = pos.unwrap_or(&dummy_pos);
    let block = puffkin_data::Block::from_state_id(state.id);
    let properties = block
        .properties(state.id)
        .map(|p| {
            p.to_props()
                .into_iter()
                .map(|prop| (prop.key_str().to_string(), prop.value_str().to_string()))
                .collect()
        })
        .unwrap_or_default();

    WitBlockState {
        id: state.id.as_u16(),
        block_id: block.id.as_u16(),
        block_name: block.name.to_string(),
        luminance: state.luminance,
        opacity: state.opacity,
        hardness: block.hardness,
        is_air: state.is_air(),
        is_liquid: state.is_liquid(),
        is_solid: state.is_solid(),
        is_full_cube: state.is_full_cube(),
        has_random_ticks: state.has_random_ticks(),
        piston_behavior: match block.piston_behavior {
            PistonBehavior::Normal => WitPistonBehavior::Normal,
            PistonBehavior::Destroy => WitPistonBehavior::Destroy,
            PistonBehavior::Block => WitPistonBehavior::Block,
            PistonBehavior::Ignore => WitPistonBehavior::Ignore,
            PistonBehavior::PushOnly => WitPistonBehavior::PushOnly,
        },
        burnable: state.burnable(),
        tool_required: state.tool_required(),
        sided_transparency: state.sided_transparency(),
        replaceable: state.replaceable(),
        is_solid_block: state.is_solid_block(),
        block_entity_type: block.block_entity_type,
        instrument: to_wit_noteblock_instrument(block.instrument),
        collision_shapes: state
            .get_block_collision_shapes_at(internal_pos)
            .map(to_wit_bounding_box)
            .collect(),
        outline_shapes: state
            .get_block_outline_shapes_at(internal_pos)
            .map(to_wit_bounding_box)
            .collect(),
        down_side_solid: state.is_side_solid(InternalBlockDirection::Down),
        up_side_solid: state.is_side_solid(InternalBlockDirection::Up),
        north_side_solid: state.is_side_solid(InternalBlockDirection::North),
        south_side_solid: state.is_side_solid(InternalBlockDirection::South),
        west_side_solid: state.is_side_solid(InternalBlockDirection::West),
        east_side_solid: state.is_side_solid(InternalBlockDirection::East),
        down_center_solid: state.is_center_solid(InternalBlockDirection::Down),
        up_center_solid: state.is_center_solid(InternalBlockDirection::Up),
        map_color: block.map_color,
        properties,
    }
}

// --- Trapping Helpers ---
pub trait WorldHostStateExt {
    fn get_wit_biome(
        biome: &puffkin_data::biome::Biome,
    ) -> wasmtime::Result<puffkin::plugin::biomes::Biome>;
    fn get_wit_block_entity(
        &mut self,
        block_entity: Arc<dyn puffkin_core::block::entities::BlockEntity>,
    ) -> wasmtime::Result<Option<BlockEntityType>>;
}

impl WorldHostStateExt for PluginHostState {
    fn get_wit_biome(
        biome: &puffkin_data::biome::Biome,
    ) -> wasmtime::Result<puffkin::plugin::biomes::Biome> {
        to_wit_biome(biome)
    }

    #[expect(
        unused_assignments,
        reason = "the tail of the macro output will put the Arc back into the `be` variable"
    )]
    fn get_wit_block_entity(
        &mut self,
        block_entity: Arc<dyn puffkin_core::block::entities::BlockEntity>,
    ) -> wasmtime::Result<Option<BlockEntityType>> {
        let mut be = block_entity as _;
        macro_rules! match_be {
            ($( $internal_type:ty => $variant:ident ),* $(,)?) => {
                $(
                    // these kind of chains can be expressed in two different ways, I chose this over
                    // if (&be as &Any).is::<T>() { unsafe { Arc::downcast::<T>(be).unwrap_unchecked() } }
                    // eventually it would be great if plugin authors had to manually request a specific be type
                    match Arc::downcast::<$internal_type>(be) {
                        Ok(entity) => return Ok(Some(BlockEntityType::$variant(self.add(entity)?))),
                        Err(entity) => be = entity,
                    }
                )*
            };
        }

        match_be! {
            InternalCommandBlockEntity => CommandBlockEntity,
            InternalSignBlockEntity => SignBlockEntity,
            InternalHangingSignBlockEntity => HangingSignBlockEntity,
            InternalJukeboxBlockEntity => JukeboxBlockEntity,
            InternalChestBlockEntity => ChestBlockEntity,
            InternalTrappedChestBlockEntity => TrappedChestBlockEntity,
            InternalMobSpawnerBlockEntity => MobSpawnerBlockEntity,
            InternalMapBlockEntity => MapBlockEntity,
            InternalBannerBlockEntity => BannerBlockEntity,
            InternalBarrelBlockEntity => BarrelBlockEntity,
            InternalBeaconBlockEntity => BeaconBlockEntity,
            InternalBeehiveBlockEntity => BeehiveBlockEntity,
            InternalBellBlockEntity => BellBlockEntity,
            InternalBlastingFurnaceBlockEntity => BlastingFurnaceBlockEntity,
            InternalBrewingStandBlockEntity => BrewingStandBlockEntity,
            InternalBrushableBlockBlockEntity => BrushableBlockBlockEntity,
            InternalCalibratedSculkSensorBlockEntity => CalibratedSculkSensorBlockEntity,
            InternalCampfireBlockEntity => CampfireBlockEntity,
            InternalChiseledBookshelfBlockEntity => ChiseledBookshelfBlockEntity,
            InternalComparatorBlockEntity => ComparatorBlockEntity,
            InternalConduitBlockEntity => ConduitBlockEntity,
            InternalCopperGolemStatueBlockEntity => CopperGolemStatueBlockEntity,
            InternalCrafterBlockEntity => CrafterBlockEntity,
            InternalCreakingHeartBlockEntity => CreakingHeartBlockEntity,
            InternalDaylightDetectorBlockEntity => DaylightDetectorBlockEntity,
            InternalDecoratedPotBlockEntity => DecoratedPotBlockEntity,
            InternalDispenserBlockEntity => DispenserBlockEntity,
            InternalDropperBlockEntity => DropperBlockEntity,
            InternalEnchantingTableBlockEntity => EnchantingTableBlockEntity,
            InternalEndGatewayBlockEntity => EndGatewayBlockEntity,
            InternalEndPortalBlockEntity => EndPortalBlockEntity,
            InternalEnderChestBlockEntity => EnderChestBlockEntity,
            InternalFurnaceBlockEntity => FurnaceBlockEntity,
            InternalHopperBlockEntity => HopperBlockEntity,
            InternalJigsawBlockEntity => JigsawBlockEntity,
            InternalLecternBlockEntity => LecternBlockEntity,
            InternalPistonBlockEntity => PistonBlockEntity,
            InternalPotentSulfurBlockEntity => PotentSulfurBlockEntity,
            InternalSculkCatalystBlockEntity => SculkCatalystBlockEntity,
            InternalSculkSensorBlockEntity => SculkSensorBlockEntity,
            InternalSculkShriekerBlockEntity => SculkShriekerBlockEntity,
            InternalShelfBlockEntity => ShelfBlockEntity,
            InternalShulkerBoxBlockEntity => ShulkerBoxBlockEntity,
            InternalSkullBlockEntity => SkullBlockEntity,
            InternalSmokerBlockEntity => SmokerBlockEntity,
            InternalStructureBlockBlockEntity => StructureBlockBlockEntity,
            InternalTestBlockBlockEntity => TestBlockBlockEntity,
            InternalTestInstanceBlockBlockEntity => TestInstanceBlockBlockEntity,
            InternalTrialSpawnerBlockEntity => TrialSpawnerBlockEntity,
            InternalVaultBlockEntity => VaultBlockEntity,
        }

        Ok(None)
    }
}

impl puffkin::plugin::world::Host for PluginHostState {
    fn resolve_block_state(
        &mut self,
        name: String,
        properties: Vec<(String, String)>,
    ) -> wasmtime::Result<Option<u16>> {
        let Some(block) = puffkin_data::Block::from_name(&name) else {
            return Ok(None);
        };

        if properties.is_empty() {
            return Ok(Some(block.default_state.id.as_u16()));
        }

        let props: Vec<puffkin_data::Property> = properties
            .iter()
            .filter_map(|(k, v)| puffkin_data::Property::from_str_pair(k, v))
            .collect();
        // from_properties/from_value panics on unknown property values,
        // so catch panics to avoid crashing on schematics from other MC versions.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let block_props = block.from_properties(&props);
            block_props.to_state_id(block).as_u16()
        }));
        Ok(result.ok())
    }

    fn block_state_to_info(
        &mut self,
        state_id: u16,
    ) -> wasmtime::Result<Option<WitBlockStateInfo>> {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let bsid = BlockStateId::from_raw_or_air(state_id);
            let block = puffkin_data::Block::from_state_id(bsid);
            let name = block.full_name().into_owned();
            let properties = block
                .properties(bsid)
                .map(|p| {
                    p.to_props()
                        .into_iter()
                        .map(|prop| (prop.key_str().to_string(), prop.value_str().to_string()))
                        .collect()
                })
                .unwrap_or_default();
            WitBlockStateInfo { name, properties }
        }));
        Ok(result.ok())
    }

    fn get_block_by_id(&mut self, id: u16) -> wasmtime::Result<Option<WitBlock>> {
        let block_id = BlockId::from_raw(id);
        Ok(block_id.map(|id| to_wit_block(puffkin_data::Block::from_id(id))))
    }

    fn get_block_by_name(&mut self, name: String) -> wasmtime::Result<Option<WitBlock>> {
        Ok(puffkin_data::Block::from_name(&name).map(to_wit_block))
    }

    fn get_all_blocks(&mut self) -> wasmtime::Result<Vec<WitBlock>> {
        Ok(puffkin_data::Block::all().map(to_wit_block).collect())
    }

    fn get_all_block_names(&mut self) -> wasmtime::Result<Vec<String>> {
        Ok(puffkin_data::Block::all()
            .map(|block| block.name.to_string())
            .collect())
    }

    fn get_block_count(&mut self) -> wasmtime::Result<u32> {
        Ok(u32::from(custom_block::end_of_ids().0))
    }

    fn get_block_state_count(&mut self) -> wasmtime::Result<u32> {
        Ok(u32::from(custom_block::end_of_ids().1))
    }

    fn get_states_for_block(&mut self, block: WitBlock) -> wasmtime::Result<Vec<WitBlockState>> {
        let block_id = BlockId::from_raw(block.id).unwrap_or(BlockId::AIR);
        let block_ref = puffkin_data::Block::from_id(block_id);
        Ok(block_ref
            .states
            .iter()
            .map(|s| to_wit_block_state(s, None))
            .collect())
    }

    fn get_states_for_block_id(&mut self, block_id: u16) -> wasmtime::Result<Vec<WitBlockState>> {
        let Some(id) = BlockId::from_raw(block_id) else {
            return Ok(Vec::new());
        };
        let block_ref = puffkin_data::Block::from_id(id);
        Ok(block_ref
            .states
            .iter()
            .map(|s| to_wit_block_state(s, None))
            .collect())
    }

    fn get_state_ids_for_block_id(&mut self, block_id: u16) -> wasmtime::Result<Vec<u16>> {
        let Some(id) = BlockId::from_raw(block_id) else {
            return Ok(Vec::new());
        };
        let block_ref = puffkin_data::Block::from_id(id);
        Ok(block_ref.states.iter().map(|s| s.id.as_u16()).collect())
    }

    fn get_block_properties(&mut self, state_id: u16) -> wasmtime::Result<Vec<(String, String)>> {
        let bsid = BlockStateId::from_raw_or_air(state_id);
        let block = puffkin_data::Block::from_state_id(bsid);
        let props = block
            .properties(bsid)
            .map(|p| {
                p.to_props()
                    .into_iter()
                    .map(|prop| (prop.key_str().to_string(), prop.value_str().to_string()))
                    .collect()
            })
            .unwrap_or_default();
        Ok(props)
    }

    fn get_block_from_state_id(&mut self, state_id: u16) -> wasmtime::Result<Option<WitBlock>> {
        let bsid = BlockStateId::from_raw(state_id);
        Ok(bsid.map(|id| to_wit_block(puffkin_data::Block::from_state_id(id))))
    }

    fn get_block_from_state(&mut self, state: WitBlockState) -> wasmtime::Result<WitBlock> {
        let bsid = BlockStateId::from_raw_or_air(state.id);
        Ok(to_wit_block(puffkin_data::Block::from_state_id(bsid)))
    }

    fn get_default_state_from_block(&mut self, block: WitBlock) -> wasmtime::Result<WitBlockState> {
        let block_id = BlockId::from_raw(block.id).unwrap_or(BlockId::AIR);
        let block_ref = puffkin_data::Block::from_id(block_id);
        Ok(to_wit_block_state(block_ref.default_state, None))
    }

    fn get_default_state_from_block_id(
        &mut self,
        block_id: u16,
    ) -> wasmtime::Result<Option<WitBlockState>> {
        let block_id = BlockId::from_raw(block_id);
        Ok(block_id.map(|id| {
            let block = puffkin_data::Block::from_id(id);
            to_wit_block_state(block.default_state, None)
        }))
    }

    fn get_block_state_by_id(&mut self, state_id: u16) -> wasmtime::Result<Option<WitBlockState>> {
        let bsid = BlockStateId::from_raw(state_id);
        Ok(bsid.map(|id| {
            let state = puffkin_data::BlockState::from_id(id);
            to_wit_block_state(state, None)
        }))
    }

    fn is_block_in_tag(&mut self, block_name: String, tag: String) -> wasmtime::Result<bool> {
        use puffkin_data::tag::Taggable;
        let Some(block) = puffkin_data::Block::from_name(&block_name) else {
            return Ok(false);
        };
        Ok(block.is_tagged_with(&tag).unwrap_or(false))
    }

    fn is_block_id_in_tag(&mut self, block_id: u16, tag: String) -> wasmtime::Result<bool> {
        use puffkin_data::tag::Taggable;
        let Some(id) = BlockId::from_raw(block_id) else {
            return Ok(false);
        };
        let block = puffkin_data::Block::from_id(id);
        Ok(block.is_tagged_with(&tag).unwrap_or(false))
    }

    fn get_blocks_in_tag(&mut self, tag: String) -> wasmtime::Result<Vec<String>> {
        use puffkin_data::tag::Taggable;
        Ok(puffkin_data::Block::get_tag_values(&tag)
            .map(|vals| vals.iter().map(str::to_string).collect())
            .unwrap_or_default())
    }

    fn get_block_ids_in_tag(&mut self, tag: String) -> wasmtime::Result<Vec<u16>> {
        let tag = tag.strip_prefix('#').unwrap_or(&tag);
        let ids = puffkin_data::tag::get_tag_ids(puffkin_data::tag::RegistryKey::Block, tag)
            .or_else(|| {
                if !tag.contains(':') {
                    let full = format!("minecraft:{tag}");
                    puffkin_data::tag::get_tag_ids(puffkin_data::tag::RegistryKey::Block, &full)
                } else if let Some(stripped) = tag.strip_prefix("minecraft:") {
                    puffkin_data::tag::get_tag_ids(puffkin_data::tag::RegistryKey::Block, stripped)
                } else {
                    None
                }
            });
        Ok(ids.map(|ids| ids.to_vec()).unwrap_or_default())
    }

    fn get_block_tags(&mut self, block_name: String) -> wasmtime::Result<Vec<String>> {
        let Some(block) = puffkin_data::Block::from_name(&block_name) else {
            return Ok(Vec::new());
        };
        let block_id = block.id.as_u16();
        Ok(puffkin_data::loaded_tags::snapshot()
            .all(puffkin_data::tag::RegistryKey::Block)
            .into_iter()
            .filter(|(_, ids)| ids.contains(&block_id))
            .map(|(name, _)| name.to_string())
            .collect())
    }

    fn is_entity_type_in_tag(
        &mut self,
        entity_type_name: String,
        tag: String,
    ) -> wasmtime::Result<bool> {
        use puffkin_data::tag::Taggable;
        let name = entity_type_name
            .strip_prefix("minecraft:")
            .unwrap_or(&entity_type_name);
        let Some(entity_type) = puffkin_data::entity::EntityType::from_name(name) else {
            return Ok(false);
        };
        Ok(entity_type.is_tagged_with(&tag).unwrap_or(false))
    }

    fn get_entity_types_in_tag(&mut self, tag: String) -> wasmtime::Result<Vec<String>> {
        use puffkin_data::tag::Taggable;
        Ok(puffkin_data::entity::EntityType::get_tag_values(&tag)
            .map(|vals| vals.iter().map(str::to_string).collect())
            .unwrap_or_default())
    }

    fn get_entity_type_tags(&mut self, entity_type_name: String) -> wasmtime::Result<Vec<String>> {
        let name = entity_type_name
            .strip_prefix("minecraft:")
            .unwrap_or(&entity_type_name);
        let Some(entity_type) = puffkin_data::entity::EntityType::from_name(name) else {
            return Ok(Vec::new());
        };
        // Those of its base count too.
        let own = [entity_type.id, entity_type.tag_id()];
        Ok(puffkin_data::loaded_tags::snapshot()
            .all(puffkin_data::tag::RegistryKey::EntityType)
            .into_iter()
            .filter(|(_, ids)| own.iter().any(|id| ids.contains(id)))
            .map(|(tag_name, _)| tag_name.to_string())
            .collect())
    }
}
impl puffkin::plugin::particles::Host for PluginHostState {}
impl puffkin::plugin::sounds::Host for PluginHostState {}

impl puffkin::plugin::world::HostWorld for PluginHostState {
    fn get_id(&mut self, world: Resource<World>) -> wasmtime::Result<String> {
        Ok(self.get(&world)?.get_world_name().to_string())
    }

    fn get_uuid(
        &mut self,
        world: Resource<World>,
    ) -> wasmtime::Result<crate::puffkin::plugin::uuid::Uuid> {
        let uuid = self.get(&world)?.uuid;
        Ok(<crate::puffkin::plugin::uuid::Uuid as crate::uuid::UuidExt>::to_wit(&uuid))
    }

    fn get_seed(&mut self, world: Resource<World>) -> wasmtime::Result<i64> {
        Ok(self.get(&world)?.level.seed.0 as i64)
    }

    fn get_border(&mut self, world: Resource<World>) -> wasmtime::Result<Resource<WitWorldBorder>> {
        self.get_world_border(world)
    }

    fn get_world_border(
        &mut self,
        world: Resource<World>,
    ) -> wasmtime::Result<Resource<WitWorldBorder>> {
        let world_res = self.get(&world)?;
        self.add(world_res.clone())
    }

    fn get_generator_ticks(&mut self, world: Resource<World>) -> wasmtime::Result<u32> {
        Ok(self.get(&world)?.generator_ticks())
    }

    fn set_generator_ticks(
        &mut self,
        world: Resource<World>,
        ticks: Option<u32>,
    ) -> wasmtime::Result<()> {
        self.get(&world)?.set_generator_ticks(ticks);
        Ok(())
    }

    fn get_spawn_location(
        &mut self,
        world: Resource<World>,
    ) -> wasmtime::Result<WitWorldSpawnLocation> {
        let (pos, yaw, pitch) = self.get(&world)?.get_spawn_location();
        Ok(WitWorldSpawnLocation {
            pos: WitBlockPos {
                x: pos.0.x,
                y: pos.0.y,
                z: pos.0.z,
            },
            yaw,
            pitch,
        })
    }

    fn set_spawn_location(
        &mut self,
        world: Resource<World>,
        location: WitWorldSpawnLocation,
    ) -> wasmtime::Result<()> {
        let world_ref = self.get(&world)?;
        let current_info = world_ref.level_info.load();
        let mut new_info = (**current_info).clone();
        new_info.spawn_dimension = world_ref.dimension.minecraft_name.to_string();
        new_info.spawn_x = location.pos.x;
        new_info.spawn_y = location.pos.y;
        new_info.spawn_z = location.pos.z;
        new_info.spawn_yaw = location.yaw;
        new_info.spawn_pitch = location.pitch;
        new_info.initialized = true;
        world_ref.level_info.store(Arc::new(new_info));
        Ok(())
    }

    fn is_chunk_loaded(
        &mut self,
        world: Resource<World>,
        x: i32,
        z: i32,
    ) -> wasmtime::Result<bool> {
        let world_ref = self.get(&world)?;
        let pos = puffkin_util::math::vector2::Vector2::new(x, z);
        Ok(world_ref.level.is_chunk_loaded(&pos))
    }

    fn is_chunk_force_loaded(
        &mut self,
        world: Resource<World>,
        x: i32,
        z: i32,
    ) -> wasmtime::Result<bool> {
        let world_ref = self.get(&world)?;
        let pos = puffkin_util::math::vector2::Vector2::new(x, z);
        Ok(world_ref.forced_chunks.lock_ignore_poison().contains(&pos))
    }

    fn set_chunk_force_loaded(
        &mut self,
        world: Resource<World>,
        x: i32,
        z: i32,
        forced: bool,
    ) -> wasmtime::Result<()> {
        let world_ref = self.get(&world)?.clone();
        let pos = puffkin_util::math::vector2::Vector2::new(x, z);
        let changed = {
            let mut forced_chunks = world_ref.forced_chunks.lock_ignore_poison();
            if forced {
                forced_chunks.insert(pos)
            } else {
                forced_chunks.remove(&pos)
            }
        };
        if changed {
            let mut loading = world_ref.level.chunk_loading.lock_ignore_poison();
            if forced {
                loading.add_force_ticket(pos);
            } else {
                loading.remove_force_ticket(pos);
            }
            loading.send_change();
            drop(loading);
            world_ref.update_active_chunks();
        }
        Ok(())
    }

    fn get_force_loaded_chunks(
        &mut self,
        world: Resource<World>,
    ) -> wasmtime::Result<Vec<(i32, i32)>> {
        let world_ref = self.get(&world)?;
        let forced = world_ref.forced_chunks.lock_ignore_poison();
        Ok(forced.iter().map(|pos| (pos.x, pos.y)).collect())
    }

    fn get_loaded_chunks(
        &mut self,
        world: Resource<World>,
    ) -> wasmtime::Result<Vec<Resource<WitChunk>>> {
        let world_provider = self.get(&world)?.clone();
        let chunks: Vec<_> = world_provider
            .level
            .loaded_chunks
            .iter()
            .map(|entry| PluginChunk::new(Arc::clone(&world_provider), entry.value()))
            .collect();
        let mut results = Vec::with_capacity(chunks.len());
        for chunk in chunks {
            results.push(self.add(chunk)?);
        }
        Ok(results)
    }

    fn get_loaded_chunk_count(&mut self, world: Resource<World>) -> wasmtime::Result<u32> {
        let world_ref = self.get(&world)?;
        Ok(world_ref.level.loaded_chunk_count() as u32)
    }

    fn get_chunk(
        &mut self,
        world: Resource<World>,
        x: i32,
        z: i32,
    ) -> wasmtime::Result<Option<Resource<WitChunk>>> {
        let world_res = self.get(&world)?;
        let world_provider = world_res.clone();
        let pos = puffkin_util::math::vector2::Vector2::new(x, z);

        let chunk = world_provider
            .level
            .loaded_chunks
            .get(&pos)
            .map(|c| c.value().clone());
        if let Some(chunk) = chunk {
            let res = self.add(PluginChunk::new(world_provider, &chunk))?;
            Ok(Some(res))
        } else {
            Ok(None)
        }
    }

    fn get_block_state_id(
        &mut self,
        world: Resource<World>,
        pos: WitBlockPos,
    ) -> wasmtime::Result<u16> {
        let world_ref = self.get(&world)?;
        let internal_pos = BlockPos::new(pos.x, pos.y, pos.z);
        Ok(world_ref.get_block_state_id(&internal_pos).as_u16())
    }

    fn get_block_state(
        &mut self,
        world: Resource<World>,
        pos: WitBlockPos,
    ) -> wasmtime::Result<WitBlockState> {
        let world_ref = self.get(&world)?;
        let internal_pos = BlockPos::new(pos.x, pos.y, pos.z);
        let state = world_ref.get_block_state(&internal_pos);
        Ok(to_wit_block_state(state, Some(&internal_pos)))
    }

    fn get_block(
        &mut self,
        world: Resource<World>,
        pos: WitBlockPos,
    ) -> wasmtime::Result<WitBlock> {
        let world_ref = self.get(&world)?;
        let internal_pos = BlockPos::new(pos.x, pos.y, pos.z);
        let state = world_ref.get_block_state(&internal_pos);
        let block = puffkin_data::Block::from_state_id(state.id);
        Ok(to_wit_block(block))
    }

    fn get_block_id(&mut self, world: Resource<World>, pos: WitBlockPos) -> wasmtime::Result<u16> {
        let world_ref = self.get(&world)?;
        let internal_pos = BlockPos::new(pos.x, pos.y, pos.z);
        let state = world_ref.get_block_state(&internal_pos);
        Ok(puffkin_data::BlockId::from_state_id(state.id).as_u16())
    }

    fn get_time_of_day(&mut self, world: Resource<World>) -> wasmtime::Result<u64> {
        Ok(self.get(&world)?.get_time_of_day() as u64)
    }

    fn set_time_of_day(&mut self, world: Resource<World>, time: u64) -> wasmtime::Result<()> {
        self.get(&world)?.set_time_of_day(time as i64);
        Ok(())
    }

    fn get_world_age(&mut self, world: Resource<World>) -> wasmtime::Result<i64> {
        Ok(self.get(&world)?.get_world_age())
    }

    fn get_dimension(&mut self, world: Resource<World>) -> wasmtime::Result<String> {
        Ok(self.get(&world)?.dimension.minecraft_name.to_string())
    }

    fn get_top_block_y(&mut self, world: Resource<World>, x: i32, z: i32) -> wasmtime::Result<i32> {
        Ok(self
            .get(&world)?
            .get_top_block(puffkin_util::math::vector2::Vector2::new(x, z)))
    }

    fn get_motion_blocking_height(
        &mut self,
        world: Resource<World>,
        x: i32,
        z: i32,
    ) -> wasmtime::Result<i32> {
        Ok(self
            .get(&world)?
            .get_heightmap_height(ChunkHeightmapType::MotionBlocking, x, z))
    }

    fn is_raining(&mut self, world: Resource<World>) -> wasmtime::Result<bool> {
        Ok(self.get(&world)?.weather_flags().0)
    }

    fn is_thundering(&mut self, world: Resource<World>) -> wasmtime::Result<bool> {
        Ok(self.get(&world)?.weather_flags().1)
    }

    fn get_weather_duration(&mut self, world: Resource<World>) -> wasmtime::Result<i32> {
        let world_ref = self.get(&world)?;
        let weather = world_ref.weather.lock_ignore_poison();
        Ok(weather.rain_time)
    }

    fn set_weather_duration(
        &mut self,
        world: Resource<World>,
        duration: i32,
    ) -> wasmtime::Result<()> {
        let world_ref = self.get(&world)?;
        let mut weather = world_ref.weather.lock_ignore_poison();
        weather.rain_time = duration;
        Ok(())
    }

    fn get_thunder_duration(&mut self, world: Resource<World>) -> wasmtime::Result<i32> {
        let world_ref = self.get(&world)?;
        let weather = world_ref.weather.lock_ignore_poison();
        Ok(weather.thunder_time)
    }

    fn set_thunder_duration(
        &mut self,
        world: Resource<World>,
        duration: i32,
    ) -> wasmtime::Result<()> {
        let world_ref = self.get(&world)?;
        let mut weather = world_ref.weather.lock_ignore_poison();
        weather.thunder_time = duration;
        Ok(())
    }

    fn get_clear_weather_duration(&mut self, world: Resource<World>) -> wasmtime::Result<i32> {
        let world_ref = self.get(&world)?;
        let weather = world_ref.weather.lock_ignore_poison();
        Ok(weather.clear_weather_time)
    }

    fn set_clear_weather_duration(
        &mut self,
        world: Resource<World>,
        duration: i32,
    ) -> wasmtime::Result<()> {
        let world_ref = self.get(&world)?;
        let mut weather = world_ref.weather.lock_ignore_poison();
        weather.clear_weather_time = duration;
        Ok(())
    }

    fn broadcast_system_message(
        &mut self,
        world: Resource<World>,
        message: Resource<puffkin::plugin::text::TextComponent>,
        overlay: bool,
    ) -> wasmtime::Result<()> {
        let msg = self.take(message)?;
        self.get(&world)?.broadcast_system_message(&msg, overlay);
        Ok(())
    }

    fn get_scoreboard(
        &mut self,
        world: Resource<World>,
    ) -> wasmtime::Result<Resource<puffkin::plugin::scoreboard::Scoreboard>> {
        let world_provider = self.get(&world)?.clone();
        self.add(crate::state::ScoreboardProvider::World(world_provider))
    }

    fn play_sound(
        &mut self,
        world: Resource<World>,
        sound: puffkin::plugin::sounds::Sound,
        category: puffkin::plugin::sounds::SoundCategory,
        pos: puffkin::plugin::common::Position,
        volume: f32,
        pitch: f32,
    ) -> wasmtime::Result<()> {
        let world_ref = self.get(&world)?;
        let sound_data = from_wit_sound(sound)?;
        let internal_category = from_wit_sound_category(category);
        world_ref.play_sound_raw(
            sound_data as u16,
            internal_category,
            &puffkin_util::math::vector3::Vector3::new(pos.0, pos.1, pos.2),
            volume,
            pitch,
        );
        Ok(())
    }

    fn play_custom_sound(
        &mut self,
        world: Resource<World>,
        sound_name: String,
        category: puffkin::plugin::sounds::SoundCategory,
        pos: puffkin::plugin::common::Position,
        volume: f32,
        pitch: f32,
    ) -> wasmtime::Result<()> {
        let world_ref = self.get(&world)?;
        let internal_category = from_wit_sound_category(category);
        world_ref.play_custom_sound(
            &sound_name,
            internal_category,
            &puffkin_util::math::vector3::Vector3::new(pos.0, pos.1, pos.2),
            volume,
            pitch,
        );
        Ok(())
    }

    fn spawn_particle(
        &mut self,
        world: Resource<World>,
        particle: puffkin::plugin::particles::Particle,
        pos: puffkin::plugin::common::Position,
        offset: puffkin::plugin::common::Position,
        max_speed: f32,
        count: i32,
    ) -> wasmtime::Result<()> {
        let world_ref = self.get(&world)?;
        let particle_data = from_wit_particle(particle)?;
        world_ref.spawn_particle(
            puffkin_util::math::vector3::Vector3::new(pos.0, pos.1, pos.2),
            // Java `CParticle` encodes `offset` as `f32` while WIT uses `position` (`f64`).
            puffkin_util::math::vector3::Vector3::new(
                offset.0 as f32,
                offset.1 as f32,
                offset.2 as f32,
            ),
            max_speed,
            count,
            particle_data,
        );
        Ok(())
    }

    fn play_sound_with_seed(
        &mut self,
        world: Resource<World>,
        sound: puffkin::plugin::sounds::Sound,
        category: puffkin::plugin::sounds::SoundCategory,
        pos: puffkin::plugin::common::Position,
        volume: f32,
        pitch: f32,
        seed: i64,
    ) -> wasmtime::Result<()> {
        let world_ref = self.get(&world)?;
        let sound_data = from_wit_sound(sound)?;
        let internal_category = from_wit_sound_category(category);
        let vec = puffkin_util::math::vector3::Vector3::new(pos.0, pos.1, pos.2);
        world_ref.play_sound_raw_with_seed(
            sound_data as u16,
            internal_category,
            &vec,
            volume,
            pitch,
            seed,
        );
        Ok(())
    }

    fn spawn_particle_raw(
        &mut self,
        world: Resource<World>,
        particle: puffkin::plugin::particles::Particle,
        force: bool,
        pos: puffkin::plugin::common::Position,
        offset: puffkin::plugin::common::Position,
        max_speed: f32,
        count: i32,
        data: Vec<u8>,
    ) -> wasmtime::Result<()> {
        let world_ref = self.get(&world)?;
        let particle_data = from_wit_particle(particle)?;
        let packet = puffkin_protocol::java::client::play::CParticle::new(
            force,
            false,
            puffkin_util::math::vector3::Vector3::new(pos.0, pos.1, pos.2),
            // Java `CParticle` encodes `offset` as `f32` while WIT uses `position` (`f64`).
            puffkin_util::math::vector3::Vector3::new(
                offset.0 as f32,
                offset.1 as f32,
                offset.2 as f32,
            ),
            max_speed,
            count,
            puffkin_protocol::codec::var_int::VarInt(particle_data as i32),
            &data,
        );
        world_ref.broadcast_packet_all(&packet);
        Ok(())
    }

    fn get_sea_level(&mut self, world: Resource<World>) -> wasmtime::Result<i32> {
        Ok(self.get(&world)?.sea_level)
    }

    fn get_min_y(&mut self, world: Resource<World>) -> wasmtime::Result<i32> {
        Ok(self.get(&world)?.min_y)
    }

    fn get_max_y(&mut self, world: Resource<World>) -> wasmtime::Result<i32> {
        let world_ref = self.get(&world)?;
        Ok(world_ref.min_y + world_ref.dimension.height)
    }

    fn get_height(&mut self, world: Resource<World>) -> wasmtime::Result<u32> {
        Ok(self.get(&world)?.dimension.height.max(0) as u32)
    }

    fn get_logical_height(&mut self, world: Resource<World>) -> wasmtime::Result<u32> {
        Ok(self.get(&world)?.dimension.logical_height.max(0) as u32)
    }

    fn get_sky_light(&mut self, world: Resource<World>, pos: WitBlockPos) -> wasmtime::Result<u8> {
        let world_ref = self.get(&world)?;
        let internal_pos = BlockPos::new(pos.x, pos.y, pos.z);
        Ok(world_ref.get_sky_light_level(&internal_pos))
    }

    fn set_sky_light(
        &mut self,
        world: Resource<World>,
        pos: WitBlockPos,
        level: u8,
    ) -> wasmtime::Result<()> {
        let world_ref = self.get(&world)?;
        let internal_pos = BlockPos::new(pos.x, pos.y, pos.z);
        world_ref.set_sky_light_level(&internal_pos, level);
        Ok(())
    }

    fn get_block_light(
        &mut self,
        world: Resource<World>,
        pos: WitBlockPos,
    ) -> wasmtime::Result<u8> {
        let world_ref = self.get(&world)?;
        let internal_pos = BlockPos::new(pos.x, pos.y, pos.z);
        Ok(world_ref.get_block_light_level(&internal_pos).unwrap_or(0))
    }

    fn set_block_light(
        &mut self,
        world: Resource<World>,
        pos: WitBlockPos,
        level: u8,
    ) -> wasmtime::Result<()> {
        let world_ref = self.get(&world)?;
        let internal_pos = BlockPos::new(pos.x, pos.y, pos.z);
        world_ref.set_block_light_level(&internal_pos, level);
        Ok(())
    }

    fn get_biome_raw_id(
        &mut self,
        world: Resource<World>,
        pos: WitBlockPos,
    ) -> wasmtime::Result<Option<u8>> {
        Ok(self
            .get(&world)?
            .level
            .get_rough_biome_id(&BlockPos::new(pos.x, pos.y, pos.z)))
    }

    fn get_biome(
        &mut self,
        world: Resource<World>,
        pos: WitBlockPos,
    ) -> wasmtime::Result<puffkin::plugin::biomes::Biome> {
        let world_ref = self.get(&world)?;
        let internal_pos = BlockPos::new(pos.x, pos.y, pos.z);
        let biome = world_ref.get_biome(&internal_pos);

        Self::get_wit_biome(biome)
    }

    fn set_biome(
        &mut self,
        world: Resource<World>,
        pos: WitBlockPos,
        biome: puffkin::plugin::biomes::Biome,
    ) -> wasmtime::Result<()> {
        let world_ref = self.get(&world)?;
        let internal_biome = from_wit_biome(biome)?;
        let chunk_pos =
            puffkin_util::math::vector2::Vector2::new(pos.x.div_euclid(16), pos.z.div_euclid(16));
        if let Some(chunk) = world_ref.level.loaded_chunks.get(&chunk_pos) {
            let y_rel = pos.y - chunk.section.min_y;
            if y_rel >= 0 {
                let rel_x = (pos.x.rem_euclid(16) as usize >> 2) & 3;
                let rel_y = y_rel as usize >> 2;
                let rel_z = (pos.z.rem_euclid(16) as usize >> 2) & 3;
                chunk
                    .section
                    .set_relative_biome(rel_x, rel_y, rel_z, internal_biome.id);
                chunk.mark_dirty(true);
            }
        }
        Ok(())
    }

    fn get_entities(
        &mut self,
        world: Resource<World>,
    ) -> wasmtime::Result<Vec<Resource<puffkin::plugin::entity::Entity>>> {
        let world_provider = self.get(&world)?.clone();
        let mut entities = Vec::new();

        // Add players as entities
        for player in world_provider.players.load().iter() {
            entities.push(self.add(player.clone() as Arc<dyn puffkin_core::entity::EntityBase>)?);
        }

        // Add other entities
        for entity in world_provider.entities.load().iter() {
            entities.push(self.add(entity.clone())?);
        }

        Ok(entities)
    }

    fn get_entity_by_id(
        &mut self,
        world: Resource<World>,
        id: i32,
    ) -> wasmtime::Result<Option<Resource<puffkin::plugin::entity::Entity>>> {
        let world_provider = self.get(&world)?.clone();
        if let Some(entity) = world_provider.get_entity_by_id(id) {
            Ok(Some(self.add(entity)?))
        } else {
            Ok(None)
        }
    }

    fn get_entity_by_uuid(
        &mut self,
        world: Resource<World>,
        id: crate::puffkin::plugin::uuid::Uuid,
    ) -> wasmtime::Result<Option<Resource<puffkin::plugin::entity::Entity>>> {
        let world_provider = self.get(&world)?.clone();
        let uuid = <crate::puffkin::plugin::uuid::Uuid as crate::uuid::UuidExt>::from_wit(&id);
        if let Some(player) = world_provider.get_player_by_uuid(uuid) {
            return Ok(Some(
                self.add(player as Arc<dyn puffkin_core::entity::EntityBase>)?,
            ));
        }
        if let Some(entity) = world_provider.get_entity_by_uuid(uuid) {
            return Ok(Some(self.add(entity)?));
        }
        Ok(None)
    }

    fn get_entities_in_box(
        &mut self,
        world: Resource<World>,
        min: WitPosition,
        max: WitPosition,
    ) -> wasmtime::Result<Vec<Resource<puffkin::plugin::entity::Entity>>> {
        let world_provider = self.get(&world)?.clone();
        let min_vec = super::events::from_wasm_position(min);
        let max_vec = super::events::from_wasm_position(max);
        let aabb = puffkin_util::math::boundingbox::BoundingBox::new(
            puffkin_util::math::vector3::Vector3::new(
                min_vec.x.min(max_vec.x),
                min_vec.y.min(max_vec.y),
                min_vec.z.min(max_vec.z),
            ),
            puffkin_util::math::vector3::Vector3::new(
                min_vec.x.max(max_vec.x),
                min_vec.y.max(max_vec.y),
                min_vec.z.max(max_vec.z),
            ),
        );
        let found = world_provider.get_all_at_box(&aabb);
        let mut results = Vec::with_capacity(found.len());
        for entity in found {
            results.push(self.add(entity)?);
        }
        Ok(results)
    }

    fn ray_trace_blocks(
        &mut self,
        world: Resource<World>,
        start: WitPosition,
        end: WitPosition,
    ) -> wasmtime::Result<Option<WitPosition>> {
        let world_provider = self.get(&world)?.clone();
        let start_pos = super::events::from_wasm_position(start);
        let end_pos = super::events::from_wasm_position(end);
        let res = world_provider.raycast(start_pos, end_pos, |pos, w| {
            !w.get_block_state(pos).is_air()
        });
        Ok(res.map(|(p, _)| {
            super::events::to_wasm_position(puffkin_util::math::vector3::Vector3::new(
                f64::from(p.0.x),
                f64::from(p.0.y),
                f64::from(p.0.z),
            ))
        }))
    }

    fn ray_trace_block(
        &mut self,
        world: Resource<World>,
        start: WitPosition,
        end: WitPosition,
        include_fluids: bool,
    ) -> wasmtime::Result<Option<WitRayTraceBlockResult>> {
        let world_provider = self.get(&world)?.clone();
        let start_pos = super::events::from_wasm_position(start);
        let end_pos = super::events::from_wasm_position(end);
        let res = world_provider.ray_trace_block(start_pos, end_pos, include_fluids);
        Ok(res.map(|(pos, face, hit_pos)| WitRayTraceBlockResult {
            pos: WitBlockPos {
                x: pos.0.x,
                y: pos.0.y,
                z: pos.0.z,
            },
            face: to_wasm_block_direction(face),
            hit_pos: super::events::to_wasm_position(hit_pos),
        }))
    }

    fn ray_trace_entity(
        &mut self,
        world: Resource<World>,
        start: WitPosition,
        end: WitPosition,
    ) -> wasmtime::Result<Option<WitRayTraceEntityResult>> {
        let world_provider = self.get(&world)?.clone();
        let start_pos = super::events::from_wasm_position(start);
        let end_pos = super::events::from_wasm_position(end);
        if let Some((entity, hit_pos, distance)) =
            world_provider.ray_trace_entity(start_pos, end_pos)
        {
            let entity_res = self
                .add(entity)
                .map_err(|_| wasmtime::Error::msg("failed to add entity resource"))?;
            Ok(Some(WitRayTraceEntityResult {
                entity: entity_res,
                hit_pos: super::events::to_wasm_position(hit_pos),
                distance,
            }))
        } else {
            Ok(None)
        }
    }

    fn ray_trace_entities(
        &mut self,
        world: Resource<World>,
        start: WitPosition,
        end: WitPosition,
    ) -> wasmtime::Result<Vec<WitRayTraceEntityResult>> {
        let world_provider = self.get(&world)?.clone();
        let start_pos = super::events::from_wasm_position(start);
        let end_pos = super::events::from_wasm_position(end);
        let hits = world_provider.ray_trace_entities(start_pos, end_pos);
        let mut results = Vec::with_capacity(hits.len());
        for (entity, hit_pos, distance) in hits {
            let entity_res = self
                .add(entity)
                .map_err(|_| wasmtime::Error::msg("failed to add entity resource"))?;
            results.push(WitRayTraceEntityResult {
                entity: entity_res,
                hit_pos: super::events::to_wasm_position(hit_pos),
                distance,
            });
        }
        Ok(results)
    }

    fn get_block_entity(
        &mut self,
        world: Resource<World>,
        pos: WitBlockPos,
    ) -> wasmtime::Result<Option<BlockEntityType>> {
        let world_provider = self.get(&world)?.clone();
        let internal_pos = BlockPos::new(pos.x, pos.y, pos.z);
        let block_entity = world_provider.get_block_entity(&internal_pos);

        block_entity.map_or_else(|| Ok(None), |be| self.get_wit_block_entity(be))
    }

    fn get_block_entity_nbt(
        &mut self,
        world: Resource<World>,
        pos: WitBlockPos,
    ) -> wasmtime::Result<Option<Vec<u8>>> {
        let world_ref = self.get(&world)?.clone();
        let internal_pos = BlockPos::new(pos.x, pos.y, pos.z);

        let mut nbt = if let Some(entity) = world_ref.get_block_entity(&internal_pos) {
            let mut nbt = puffkin_nbt::NbtCompound::new();
            entity.write_internal(&mut nbt);
            nbt
        } else if let Some(pending) = world_ref
            .level
            .read_chunk_sync(&internal_pos.chunk_position(), |chunk| {
                chunk
                    .pending_block_entities
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .get(&internal_pos)
                    .cloned()
            })
            .flatten()
        {
            pending
        } else {
            return Ok(None);
        };

        if !nbt.child_tags.contains_key("PuffkinCustomData")
            && let Some(custom_data) = world_ref.custom_block_entity_data.get(&internal_pos)
        {
            nbt.put(
                "PuffkinCustomData",
                puffkin_nbt::tag::NbtTag::Compound(custom_data.clone()),
            );
        }

        let bytes = puffkin_nbt::Nbt::from(nbt).write_unnamed();
        Ok(Some(bytes.to_vec()))
    }

    fn set_block_entity_nbt(
        &mut self,
        world: Resource<World>,
        pos: WitBlockPos,
        nbt_data: Vec<u8>,
    ) -> wasmtime::Result<Result<(), String>> {
        let world_ref = self.get(&world)?.clone();
        let internal_pos = BlockPos::new(pos.x, pos.y, pos.z);

        let mut cursor = std::io::Cursor::new(&nbt_data[..]);
        let mut reader = puffkin_nbt::deserializer::NbtReadHelperJava::new(
            puffkin_nbt::deserializer::NbtStreamReader(&mut cursor),
        );
        let mut nbt: puffkin_nbt::NbtCompound = puffkin_nbt::Nbt::read_unnamed(&mut reader)
            .map_err(|e| wasmtime::Error::msg(format!("Invalid NBT: {e}")))?
            .root_tag;

        if world_ref
            .level
            .read_chunk_sync(&internal_pos.chunk_position(), |_| ())
            .is_none()
        {
            return Ok(Err("Chunk is not loaded".to_string()));
        }

        // Override NBT position with the caller-provided position so tile
        // entities land at the correct coordinates during schematic pastes.
        nbt.put_int("x", pos.x);
        nbt.put_int("y", pos.y);
        nbt.put_int("z", pos.z);

        let Some(block_entity) = puffkin_core::block::entities::block_entity_from_nbt(&nbt) else {
            return Ok(Err("Unsupported or invalid block entity NBT".to_string()));
        };

        let current = world_ref.get_block_entity(&internal_pos);
        // The block decides the block entity type, as in vanilla.
        if let Some(current) = &current
            && block_entity.resource_location() != current.resource_location()
        {
            return Ok(Err(format!(
                "NBT id {} does not match the block entity {} at this position",
                block_entity.resource_location(),
                current.resource_location()
            )));
        }

        // Preserve custom persistent data (e.g. Bukkit PDC) on both live and pending paths.
        if let Some(custom_data) = nbt
            .get_compound("PuffkinCustomData")
            .or_else(|| nbt.get_compound("BukkitValues"))
        {
            world_ref
                .custom_block_entity_data
                .insert(internal_pos, custom_data.clone());
        } else {
            world_ref.custom_block_entity_data.remove(&internal_pos);
        }

        // A loaded block entity never reads the pending NBT again, so swap in
        // a new one like `/clone` does, which also sends it to clients.
        if current.is_some() {
            // Open screens hold the old block entity's inventory, and clicks
            // there would no longer reach the block.
            world_ref.close_container_screens_at(&internal_pos);
            world_ref.add_block_entity(block_entity);
            // Like vanilla `BlockEntity.setChanged`, so comparators see the change.
            world_ref.update_neighbour_for_output_signal(
                &internal_pos,
                world_ref.get_block(&internal_pos),
            );
            return Ok(Ok(()));
        }

        world_ref.add_block_entity(block_entity);
        // Always persist raw caller NBT too: `add_block_entity` skips pending NBT when
        // `chunk_data_nbt()` is `None` (e.g. chests) and otherwise drops save-only fields.
        world_ref.add_block_entity_nbt(internal_pos, &nbt);
        world_ref.close_container_screens_at(&internal_pos);
        Ok(Ok(()))
    }

    fn set_chunk_generator(
        &mut self,
        world: Resource<World>,
        generator_id: u32,
    ) -> wasmtime::Result<()> {
        let world_ref = self.get(&world)?.clone();
        let Some(plugin_weak) = self.plugin.as_ref() else {
            return Ok(());
        };
        let Some(plugin) = plugin_weak.upgrade() else {
            return Ok(());
        };
        let Some(server) = self.server.clone() else {
            return Ok(());
        };

        let wasm_gen = Arc::new(WasmChunkGenerator {
            generator_id,
            plugin,
            dimension: world_ref.dimension.clone(),
            seed: world_ref.level.seed.0,
            server,
        });

        world_ref.level.set_world_gen(Arc::new(
            puffkin_world::generation::generator::WorldGenerator::Custom(wasm_gen),
        ));
        Ok(())
    }

    fn get_name(&mut self, world: Resource<World>) -> wasmtime::Result<String> {
        Ok(self.get(&world)?.get_world_name().to_string())
    }

    fn set_custom_data(
        &mut self,
        world: Resource<World>,
        namespace: String,
        key: String,
        value: super::common::WitNbtTree,
    ) -> wasmtime::Result<()> {
        let world_res = self.get(&world)?;
        let tag = super::common::from_wit_nbt_tree(&value).map_err(wasmtime::Error::msg)?;
        world_res.set_custom_data(&namespace, &key, tag);
        Ok(())
    }

    fn get_custom_data(
        &mut self,
        world: Resource<World>,
        namespace: String,
        key: String,
    ) -> wasmtime::Result<Option<super::common::WitNbtTree>> {
        let world_res = self.get(&world)?;
        let tag = world_res.get_custom_data(&namespace, &key);
        Ok(tag.map(super::common::to_wit_nbt_tree))
    }

    fn remove_custom_data(
        &mut self,
        world: Resource<World>,
        namespace: String,
        key: String,
    ) -> wasmtime::Result<()> {
        let world_res = self.get(&world)?;
        world_res.remove_custom_data(&namespace, &key);
        Ok(())
    }

    fn has_custom_data(
        &mut self,
        world: Resource<World>,
        namespace: String,
        key: String,
    ) -> wasmtime::Result<bool> {
        let world_res = self.get(&world)?;
        Ok(world_res.has_custom_data(&namespace, &key))
    }

    fn get_game_rule(
        &mut self,
        world: Resource<World>,
        rule: WitGameRule,
    ) -> wasmtime::Result<WitGameRuleValue> {
        let world_res = self.get(&world)?;
        let internal_rule = from_wit_game_rule(rule);
        let value = world_res.get_game_rule(&internal_rule);
        Ok(to_wit_game_rule_value(&value))
    }

    fn set_game_rule(
        &mut self,
        world: Resource<World>,
        rule: WitGameRule,
        value: WitGameRuleValue,
    ) -> wasmtime::Result<()> {
        let world_res = self.get(&world)?;
        let internal_rule = from_wit_game_rule(rule);
        let internal_value = from_wit_game_rule_value(value);
        world_res.set_game_rule(&internal_rule, internal_value);
        Ok(())
    }

    fn set_world_age(&mut self, world: Resource<World>, age: i64) -> wasmtime::Result<()> {
        let world_res = self.get(&world)?;
        let level_time = {
            let mut lt = world_res.level_time.lock_ignore_poison();
            lt.world_age = age.max(0);
            lt.clone()
        };
        level_time.send_time(world_res);
        Ok(())
    }

    fn get_difficulty(
        &mut self,
        world: Resource<World>,
    ) -> wasmtime::Result<puffkin::plugin::world::WorldDifficulty> {
        let world_res = self.get(&world)?;
        Ok(match world_res.level_info.load().difficulty {
            puffkin_util::Difficulty::Peaceful => puffkin::plugin::world::WorldDifficulty::Peaceful,
            puffkin_util::Difficulty::Easy => puffkin::plugin::world::WorldDifficulty::Easy,
            puffkin_util::Difficulty::Normal => puffkin::plugin::world::WorldDifficulty::Normal,
            puffkin_util::Difficulty::Hard => puffkin::plugin::world::WorldDifficulty::Hard,
        })
    }

    fn set_difficulty(
        &mut self,
        world: Resource<World>,
        difficulty: puffkin::plugin::world::WorldDifficulty,
    ) -> wasmtime::Result<()> {
        let world_res = self.get(&world)?;
        let diff = match difficulty {
            puffkin::plugin::world::WorldDifficulty::Peaceful => puffkin_util::Difficulty::Peaceful,
            puffkin::plugin::world::WorldDifficulty::Easy => puffkin_util::Difficulty::Easy,
            puffkin::plugin::world::WorldDifficulty::Normal => puffkin_util::Difficulty::Normal,
            puffkin::plugin::world::WorldDifficulty::Hard => puffkin_util::Difficulty::Hard,
        };
        world_res.set_difficulty(diff);
        Ok(())
    }

    fn get_heightmap_height(
        &mut self,
        world: Resource<World>,
        heightmap: puffkin::plugin::world::HeightmapType,
        x: i32,
        z: i32,
    ) -> wasmtime::Result<i32> {
        let world_res = self.get(&world)?;
        let heightmap_type = match heightmap {
            puffkin::plugin::world::HeightmapType::WorldSurface => ChunkHeightmapType::WorldSurface,
            puffkin::plugin::world::HeightmapType::MotionBlocking => {
                ChunkHeightmapType::MotionBlocking
            }
            puffkin::plugin::world::HeightmapType::MotionBlockingNoLeaves => {
                ChunkHeightmapType::MotionBlockingNoLeaves
            }
        };
        Ok(world_res.get_heightmap_height(heightmap_type, x, z))
    }

    fn remove_block_entity(
        &mut self,
        world: Resource<World>,
        pos: WitBlockPos,
    ) -> wasmtime::Result<()> {
        let world_res = self.get(&world)?;
        let internal_pos = BlockPos::new(pos.x, pos.y, pos.z);
        world_res.remove_block_entity(&internal_pos);
        world_res.close_container_screens_at(&internal_pos);
        Ok(())
    }

    fn drop(&mut self, rep: Resource<World>) -> wasmtime::Result<()> {
        self.drop(rep)
    }
}

/// Finalizes the spawn of cubes, which get their size and matching stats from it, and of the
/// mobs that plugins have always received armed.
fn finalize_plugin_spawn(
    entity: &Arc<dyn puffkin_core::entity::EntityBase>,
    world: &Arc<puffkin_core::world::World>,
) {
    let entity_type = entity.get_entity().entity_type;
    if entity
        .get_mob()
        .is_some_and(|mob| mob.as_cube_mob().is_some())
        || EQUIPMENT_REGISTRY.contains_key(entity_type.resource_name)
        || [
            puffkin_data::entity::EntityType::PILLAGER.id,
            puffkin_data::entity::EntityType::VINDICATOR.id,
        ]
        .contains(&entity_type.id)
    {
        finalize_spawn(entity, world, EntitySpawnReason::Command, None);
    }
}

/// Spawns an entity with what the game gives a new one. Also returns whether no plugin cancelled it.
async fn spawn_new_entity(
    accessor: &Accessor<PluginHostState, HasSelf<PluginHostState>>,
    world: Arc<puffkin_core::world::World>,
    entity_type: &'static puffkin_data::entity::EntityType,
    pos: Vector3<f64>,
) -> wasmtime::Result<(Arc<dyn puffkin_core::entity::EntityBase>, bool)> {
    let id = uuid::Uuid::new_v4();
    let entity = puffkin_core::entity::r#type::from_type(entity_type, pos, &world, id);
    finalize_plugin_spawn(&entity, &world);
    let spawned_entity = Arc::clone(&entity);
    let spawned = run_blocking(accessor, move || world.spawn_entity(spawned_entity)).await?;
    Ok((entity, spawned))
}

/// Spawns an entity and those that ride it as `/summon` does, unless a plugin cancels it.
async fn spawn_entity_as_summoned(
    accessor: &Accessor<PluginHostState, HasSelf<PluginHostState>>,
    world: Arc<puffkin_core::world::World>,
    entity_type: &'static puffkin_data::entity::EntityType,
    pos: Vector3<f64>,
    data: puffkin::plugin::world::EntityData,
) -> wasmtime::Result<Option<Arc<dyn puffkin_core::entity::EntityBase>>> {
    let data = EntityChange::read(accessor, data).await?.into_nbt();
    run_blocking(accessor, move || {
        let entity = load_entity(entity_type, pos, &data, &world);
        let mut entities = self_and_passengers(&entity).into_iter();
        let spawned = entities
            .next()
            .is_some_and(|entity| world.spawn_entity(entity));
        if spawned {
            for passenger in entities {
                world.spawn_entity(passenger);
            }
        }
        spawned.then_some(entity)
    })
    .await
}

async fn spawn_entity_with_rotation(
    accessor: &Accessor<PluginHostState, HasSelf<PluginHostState>>,
    world: Arc<puffkin_core::world::World>,
    entity: Arc<dyn puffkin_core::entity::EntityBase>,
    yaw: f32,
    pitch: f32,
) -> wasmtime::Result<Option<Resource<puffkin::plugin::world::Entity>>> {
    entity.get_entity().set_rotation(yaw, pitch);
    let spawned = Arc::clone(&entity);
    let registered = run_blocking(accessor, move || world.spawn_entity(spawned)).await?;
    if !registered {
        return Ok(None);
    }
    accessor.add_res(entity).map(Some)
}

impl puffkin::plugin::world::HostWorldWithStore<PluginHostState> for HasSelf<PluginHostState> {
    async fn set_worldgen_worker(
        accessor: &Accessor<PluginHostState, Self>,
        world: Resource<World>,
        wasm_bytes: Vec<u8>,
        config: Vec<u8>,
        phases: puffkin::plugin::world::GeneratorPhases,
    ) -> wasmtime::Result<Result<(), String>> {
        use puffkin_world::generation::generator::{HybridChunkGenerator, WorldGenerator};

        let (world, cache_dir) = accessor.with(|mut host| {
            let state = host.get();
            world_from_state(state, &world).map(|world| (world, state.cache_dir.clone()))
        })?;
        run_blocking(accessor, move || {
            let phases = convert_generator_phases(phases);
            let (vanilla, worker) = build_worker_base(
                &wasm_bytes,
                world.dimension.clone(),
                world.level.seed.0,
                config,
                cache_dir.as_deref(),
                phases,
                world.level.world_gen().vanilla().cloned(),
            )?;
            world.level.world_gen.rcu(|current| {
                let next = match &**current {
                    WorldGenerator::Hybrid(hybrid) => {
                        hybrid.with_base(vanilla.clone(), Some(worker.clone()), phases)
                    }
                    _ => HybridChunkGenerator::new(vanilla.clone(), Some(worker.clone()), phases),
                };
                Arc::new(WorldGenerator::Hybrid(Box::new(next)))
            });
            Ok(())
        })
        .await
    }

    async fn add_worldgen_worker(
        accessor: &Accessor<PluginHostState, Self>,
        world: Resource<World>,
        priority: i32,
        wasm_bytes: Vec<u8>,
        config: Vec<u8>,
        phases: puffkin::plugin::world::OverlayPhases,
    ) -> wasmtime::Result<Result<u32, String>> {
        use puffkin_world::generation::generator::{HybridChunkGenerator, WorldGenerator};

        let (world, owner, context, cache_dir) = accessor.with(|mut host| {
            let state = host.get();
            let server = state.require_server()?.clone();
            let context = state
                .name
                .as_deref()
                .and_then(|name| server.plugin_manager.active_plugin_context(name));
            world_from_state(state, &world).map(|world| {
                (
                    world,
                    state.name.as_deref().map(Arc::<str>::from),
                    context,
                    state.cache_dir.clone(),
                )
            })
        })?;
        let Some(context) = context else {
            return Ok(Err("the plugin is unloading".to_string()));
        };
        run_blocking(accessor, move || {
            let worker: Arc<dyn puffkin_world::generation::generator::CustomChunkGenerator> =
                Arc::new(
                    crate::worldgen_worker::SyncWasmWorldgen::new(
                        &wasm_bytes,
                        world.dimension.clone(),
                        world.level.seed.0,
                        config,
                        cache_dir.as_deref(),
                    )
                    .map_err(|err| err.to_string())?,
                );
            let phases = convert_overlay_phases(phases);
            let mut id = Err("flat worlds can't take worldgen overlays".to_string());
            world.level.world_gen.rcu(|current| {
                // Checked per attempt on this plugin instance's context, so an overlay can't land
                // after the unload's last sweep even if the same plugin name reloads meanwhile.
                if context.is_sealed() {
                    id = Err("the plugin is unloading".to_string());
                    return Arc::clone(current);
                }
                let Some(hybrid) = HybridChunkGenerator::from_world_generator(current) else {
                    id = Err("flat worlds can't take worldgen overlays".to_string());
                    return Arc::clone(current);
                };
                let (next, overlay_id) =
                    hybrid.with_overlay(priority, owner.clone(), worker.clone(), phases);
                id = Ok(overlay_id);
                Arc::new(WorldGenerator::Hybrid(Box::new(next)))
            });
            // The unload sweep can run between the check above and the publish, so take the
            // overlay back out if the plugin got sealed meanwhile.
            if let Ok(overlay_id) = id
                && context.is_sealed()
            {
                world.level.world_gen.rcu(|current| match &**current {
                    WorldGenerator::Hybrid(hybrid) => hybrid
                        .without_overlays(|overlay| {
                            overlay.id == overlay_id && Arc::ptr_eq(&overlay.generator, &worker)
                        })
                        .map_or_else(
                            || Arc::clone(current),
                            |next| Arc::new(WorldGenerator::Hybrid(Box::new(next))),
                        ),
                    _ => Arc::clone(current),
                });
                return Err("the plugin is unloading".to_string());
            }
            id
        })
        .await
    }

    async fn remove_worldgen_worker(
        accessor: &Accessor<PluginHostState, Self>,
        world: Resource<World>,
        id: u32,
    ) -> wasmtime::Result<Result<(), String>> {
        use puffkin_world::generation::generator::WorldGenerator;

        let (world, owner) = accessor.with(|mut host| {
            let state = host.get();
            world_from_state(state, &world).map(|world| (world, state.name.clone()))
        })?;
        let Some(owner) = owner else {
            return Ok(Err(format!(
                "this plugin has no worldgen overlay {id} on this world"
            )));
        };
        let mut removed = false;
        world.level.world_gen.rcu(|current| {
            // A plugin can only remove its own overlays.
            let next = match &**current {
                WorldGenerator::Hybrid(hybrid) => hybrid.without_overlays(|overlay| {
                    overlay.id == id && overlay.owner.as_deref() == Some(owner.as_str())
                }),
                _ => None,
            };
            removed = next.is_some();
            next.map_or_else(
                || Arc::clone(current),
                |next| Arc::new(WorldGenerator::Hybrid(Box::new(next))),
            )
        });
        Ok(if removed {
            Ok(())
        } else {
            Err(format!(
                "this plugin has no worldgen overlay {id} on this world"
            ))
        })
    }

    async fn set_raining(
        accessor: &Accessor<PluginHostState, Self>,
        world: Resource<World>,
        raining: bool,
    ) -> wasmtime::Result<()> {
        let world = accessor.with(|mut host| world_from_state(host.get(), &world))?;
        run_blocking(accessor, move || world.set_raining(raining)).await
    }

    async fn set_thundering(
        accessor: &Accessor<PluginHostState, Self>,
        world: Resource<World>,
        thundering: bool,
    ) -> wasmtime::Result<()> {
        let world = accessor.with(|mut host| world_from_state(host.get(), &world))?;
        run_blocking(accessor, move || world.set_thundering(thundering)).await
    }

    async fn create_explosion(
        accessor: &Accessor<PluginHostState, Self>,
        world: Resource<World>,
        pos: puffkin::plugin::common::Position,
        power: f32,
        _create_fire: bool,
        interaction: puffkin::plugin::world::ExplosionInteraction,
    ) -> wasmtime::Result<()> {
        let world = accessor.with(|mut host| world_from_state(host.get(), &world))?;
        let interaction = match interaction {
            puffkin::plugin::world::ExplosionInteraction::None => ExplosionInteraction::None,
            puffkin::plugin::world::ExplosionInteraction::Block => ExplosionInteraction::Block,
            puffkin::plugin::world::ExplosionInteraction::Mob => ExplosionInteraction::Mob,
            puffkin::plugin::world::ExplosionInteraction::Tnt => ExplosionInteraction::Tnt,
            puffkin::plugin::world::ExplosionInteraction::Trigger => ExplosionInteraction::Trigger,
        };
        let pos = puffkin_util::math::vector3::Vector3::new(pos.0, pos.1, pos.2);
        run_blocking(accessor, move || world.explode(pos, power, interaction)).await
    }

    async fn spawn_entity(
        accessor: &Accessor<PluginHostState, Self>,
        world: Resource<World>,
        entity_type: puffkin::plugin::entity_types::EntityType,
        pos: puffkin::plugin::common::Position,
    ) -> wasmtime::Result<Resource<puffkin::plugin::world::Entity>> {
        let world = accessor.with(|mut host| world_from_state(host.get(), &world))?;

        let entity_type = super::entity::from_wit_entity_type(entity_type)?;
        let pos = super::events::from_wasm_position(pos);
        let (entity, _) = spawn_new_entity(accessor, world, entity_type, pos).await?;
        accessor.add_res(entity)
    }

    async fn spawn_entity_with_data(
        accessor: &Accessor<PluginHostState, Self>,
        world: Resource<World>,
        entity_type: puffkin::plugin::entity_types::EntityType,
        pos: WitPosition,
        data: puffkin::plugin::world::EntityData,
    ) -> wasmtime::Result<Option<Resource<puffkin::plugin::world::Entity>>> {
        let world = accessor.with(|mut host| world_from_state(host.get(), &world))?;
        let entity_type = super::entity::from_wit_entity_type(entity_type)?;
        let pos = super::events::from_wasm_position(pos);
        let entity = spawn_entity_as_summoned(accessor, world, entity_type, pos, data).await?;
        entity.map(|entity| accessor.add_res(entity)).transpose()
    }

    async fn spawn_entity_by_name(
        accessor: &Accessor<PluginHostState, Self>,
        world: Resource<World>,
        name: String,
        pos: WitPosition,
        data: Option<puffkin::plugin::world::EntityData>,
    ) -> wasmtime::Result<Option<Resource<puffkin::plugin::world::Entity>>> {
        let world = accessor.with(|mut host| world_from_state(host.get(), &world))?;
        let entity_type = puffkin_data::entity::EntityType::from_name(&name);
        let Some(entity_type) = entity_type.filter(|entity| entity.summonable) else {
            return Ok(None);
        };
        let pos = super::events::from_wasm_position(pos);
        let entity = if let Some(data) = data {
            spawn_entity_as_summoned(accessor, world, entity_type, pos, data).await?
        } else {
            let (entity, spawned) = spawn_new_entity(accessor, world, entity_type, pos).await?;
            spawned.then_some(entity)
        };
        entity.map(|entity| accessor.add_res(entity)).transpose()
    }

    async fn show_entity(
        accessor: &Accessor<PluginHostState, Self>,
        world: Resource<World>,
        entity_type: puffkin::plugin::entity_types::EntityType,
        pos: WitPosition,
        data: puffkin::plugin::world::EntityData,
    ) -> wasmtime::Result<Resource<puffkin::plugin::world::Entity>> {
        let world = accessor.with(|mut host| world_from_state(host.get(), &world))?;
        let entity_type = super::entity::from_wit_entity_type(entity_type)?;
        let pos = super::events::from_wasm_position(pos);
        let data = EntityChange::read(accessor, data).await?.into_nbt();
        let entities = run_blocking(accessor, move || {
            let entities = self_and_passengers(&load_entity(entity_type, pos, &data, &world));
            for entity in &entities {
                world.show_entity(entity);
            }
            entities
        })
        .await?;
        accessor.with(|mut host| {
            let state = host.get();
            for entity in &entities {
                state.views.add_shown_entity(entity);
            }
            let entity = entities.into_iter().next();
            state.add(entity.ok_or_else(|| wasmtime::Error::msg("No entity to show"))?)
        })
    }

    async fn strike_lightning(
        accessor: &Accessor<PluginHostState, Self>,
        world: Resource<World>,
        pos: WitPosition,
        effect_only: bool,
    ) -> wasmtime::Result<()> {
        let world = accessor.with(|mut host| world_from_state(host.get(), &world))?;
        let pos = super::events::from_wasm_position(pos);
        run_blocking(accessor, move || {
            world.strike_lightning(pos, effect_only);
        })
        .await
    }

    async fn save(
        accessor: &Accessor<PluginHostState, Self>,
        world: Resource<World>,
    ) -> wasmtime::Result<Result<(), String>> {
        let world = accessor.with(|mut host| world_from_state(host.get(), &world))?;
        in_active_context(accessor, world.save()).await
    }

    async fn set_block(
        accessor: &Accessor<PluginHostState, Self>,
        world: Resource<World>,
        pos: WitBlockPos,
        block: WitBlock,
        update_flags: WitBlockFlags,
    ) -> wasmtime::Result<()> {
        let block_id = BlockId::from_raw(block.id).unwrap_or(BlockId::AIR);
        let default_state_id = puffkin_data::Block::from_id(block_id)
            .default_state
            .id
            .as_u16();
        set_block_state_with_store(accessor, world, pos, default_state_id, update_flags).await
    }

    async fn set_block_by_id(
        accessor: &Accessor<PluginHostState, Self>,
        world: Resource<World>,
        pos: WitBlockPos,
        block_id: u16,
        update_flags: WitBlockFlags,
    ) -> wasmtime::Result<()> {
        let Some(id) = BlockId::from_raw(block_id) else {
            return Err(wasmtime::Error::msg("Invalid BlockId"));
        };
        let default_state_id = puffkin_data::Block::from_id(id).default_state.id.as_u16();
        set_block_state_with_store(accessor, world, pos, default_state_id, update_flags).await
    }

    async fn set_block_by_name(
        accessor: &Accessor<PluginHostState, Self>,
        world: Resource<World>,
        pos: WitBlockPos,
        name: String,
        update_flags: WitBlockFlags,
    ) -> wasmtime::Result<bool> {
        let Some(block) = puffkin_data::Block::from_name(&name) else {
            return Ok(false);
        };
        let default_state_id = block.default_state.id.as_u16();
        set_block_state_with_store(accessor, world, pos, default_state_id, update_flags).await?;
        Ok(true)
    }

    async fn set_block_state(
        accessor: &Accessor<PluginHostState, Self>,
        world: Resource<World>,
        pos: WitBlockPos,
        state: u16,
        update_flags: WitBlockFlags,
    ) -> wasmtime::Result<()> {
        set_block_state_with_store(accessor, world, pos, state, update_flags).await
    }

    async fn is_chunk_generated(
        accessor: &Accessor<PluginHostState, Self>,
        world: Resource<World>,
        x: i32,
        z: i32,
    ) -> wasmtime::Result<bool> {
        let world = accessor.with(|mut host| world_from_state(host.get(), &world))?;
        let pos = puffkin_util::math::vector2::Vector2::new(x, z);
        Ok(world.level.is_chunk_generated(pos).await)
    }

    async fn load_chunk(
        accessor: &Accessor<PluginHostState, Self>,
        world: Resource<World>,
        x: i32,
        z: i32,
        generate: bool,
    ) -> wasmtime::Result<Option<Resource<WitChunk>>> {
        let world = accessor.with(|mut host| world_from_state(host.get(), &world))?;
        let pos = puffkin_util::math::vector2::Vector2::new(x, z);
        if !generate && !world.level.is_chunk_generated(pos).await {
            return Ok(None);
        }
        let Some(chunk) = world.level.try_get_or_fetch_chunk(pos, Arc::clone).await else {
            return Ok(None);
        };
        let res = accessor.add_res(PluginChunk::new(world, &chunk))?;
        Ok(Some(res))
    }

    async fn get_chunk_at_async(
        accessor: &Accessor<PluginHostState, Self>,
        world: Resource<World>,
        x: i32,
        z: i32,
    ) -> wasmtime::Result<Resource<WitChunk>> {
        let world = accessor.with(|mut host| world_from_state(host.get(), &world))?;
        let pos = puffkin_util::math::vector2::Vector2::new(x, z);
        let chunk = world
            .level
            .try_get_or_fetch_chunk(pos, Arc::clone)
            .await
            .ok_or_else(|| wasmtime::Error::msg("chunk could not be loaded"))?;
        accessor.add_res(PluginChunk::new(world, &chunk))
    }

    async fn delete_chunk(
        accessor: &Accessor<PluginHostState, Self>,
        world: Resource<World>,
        x: i32,
        z: i32,
    ) -> wasmtime::Result<bool> {
        let world = accessor.with(|mut host| world_from_state(host.get(), &world))?;
        let pos = puffkin_util::math::vector2::Vector2::new(x, z);
        Ok(world.level.delete_chunk(pos).await)
    }

    async fn break_block(
        accessor: &Accessor<PluginHostState, Self>,
        world: Resource<World>,
        pos: WitBlockPos,
        drop_items: bool,
        update_flags: WitBlockFlags,
    ) -> wasmtime::Result<bool> {
        let world = accessor.with(|mut host| world_from_state(host.get(), &world))?;
        let internal_pos = BlockPos::new(pos.x, pos.y, pos.z);
        let mut flags = from_wit_block_flags(update_flags);
        if !drop_items {
            flags.insert(puffkin_world::world::BlockFlags::SKIP_DROPS);
        }
        run_blocking(accessor, move || {
            world.break_block(&internal_pos, None, flags).is_some()
        })
        .await
    }

    async fn break_block_as(
        accessor: &Accessor<PluginHostState, Self>,
        world: Resource<World>,
        pos: WitBlockPos,
        cause: Option<Resource<puffkin::plugin::world::Entity>>,
        update_flags: WitBlockFlags,
    ) -> wasmtime::Result<bool> {
        let (world, cause_entity) = accessor.with(|mut host| -> wasmtime::Result<_> {
            let state = host.get();
            let world = world_from_state(state, &world)?;
            let entity = cause.map(|c| state.get(&c).cloned()).transpose()?;
            Ok((world, entity))
        })?;
        let internal_pos = BlockPos::new(pos.x, pos.y, pos.z);
        let flags = from_wit_block_flags(update_flags);
        let player =
            cause_entity.and_then(|e| world.get_player_by_uuid(e.get_entity().entity_uuid));
        run_blocking(accessor, move || {
            world
                .break_block(&internal_pos, player.as_ref(), flags)
                .is_some()
        })
        .await
    }

    async fn break_block_naturally(
        accessor: &Accessor<PluginHostState, Self>,
        world: Resource<World>,
        pos: WitBlockPos,
        tool: Option<Resource<crate::puffkin::plugin::item_stack::ItemStack>>,
        trigger_effect: bool,
        update_flags: WitBlockFlags,
    ) -> wasmtime::Result<bool> {
        let tool_stack = if let Some(tool_res) = tool {
            Some(accessor.take_res(tool_res)?.lock().await.clone())
        } else {
            None
        };
        let world = accessor.with(|mut host| world_from_state(host.get(), &world))?;
        let internal_pos = BlockPos::new(pos.x, pos.y, pos.z);
        let flags = from_wit_block_flags(update_flags);
        run_blocking(accessor, move || {
            world.break_block_naturally(&internal_pos, tool_stack, trigger_effect, flags)
        })
        .await
    }

    async fn get_block_drops(
        accessor: &Accessor<PluginHostState, Self>,
        world: Resource<World>,
        pos: WitBlockPos,
        tool: Option<Resource<crate::puffkin::plugin::item_stack::ItemStack>>,
        entity: Option<Resource<puffkin::plugin::world::Entity>>,
    ) -> wasmtime::Result<Vec<Resource<crate::puffkin::plugin::item_stack::ItemStack>>> {
        let tool_stack = if let Some(tool_res) = tool {
            Some(accessor.take_res(tool_res)?.lock().await.clone())
        } else {
            None
        };
        let (world, entity_ref) = accessor.with(|mut host| -> wasmtime::Result<_> {
            let state = host.get();
            let world = world_from_state(state, &world)?;
            let ent = entity.map(|e| state.get(&e).cloned()).transpose()?;
            Ok((world, ent))
        })?;
        let internal_pos = BlockPos::new(pos.x, pos.y, pos.z);
        let drops = run_blocking(accessor, move || {
            world.get_block_drops(&internal_pos, tool_stack, entity_ref.as_deref())
        })
        .await?;
        let mut results = Vec::with_capacity(drops.len());
        for stack in drops {
            results.push(accessor.add_res(Arc::new(tokio::sync::Mutex::new(stack)))?);
        }
        Ok(results)
    }

    async fn is_preferred_tool(
        accessor: &Accessor<PluginHostState, Self>,
        world: Resource<World>,
        pos: WitBlockPos,
        tool: Option<Resource<crate::puffkin::plugin::item_stack::ItemStack>>,
    ) -> wasmtime::Result<bool> {
        let tool_stack = if let Some(tool_res) = tool {
            Some(accessor.take_res(tool_res)?.lock().await.clone())
        } else {
            None
        };
        let world = accessor.with(|mut host| world_from_state(host.get(), &world))?;
        let internal_pos = BlockPos::new(pos.x, pos.y, pos.z);
        let (block, state) = world.get_block_and_state(&internal_pos);
        Ok(!state.tool_required()
            || tool_stack.is_some_and(|stack| stack.is_correct_for_drops(block)))
    }

    async fn drop_item(
        accessor: &Accessor<PluginHostState, Self>,
        world: Resource<World>,
        pos: WitPosition,
        item: Resource<crate::puffkin::plugin::item_stack::ItemStack>,
    ) -> wasmtime::Result<Resource<puffkin::plugin::world::Entity>> {
        let stack = accessor.take_res(item)?.lock().await.clone();
        let world = accessor.with(|mut host| world_from_state(host.get(), &world))?;
        let pos_vec = super::events::from_wasm_position(pos);
        let entity = puffkin_core::entity::Entity::new(
            Arc::clone(&world),
            pos_vec,
            &puffkin_data::entity::EntityType::ITEM,
        );
        let item_entity: Arc<dyn puffkin_core::entity::EntityBase> =
            Arc::new(puffkin_core::entity::item::ItemEntity::new_with_velocity(
                entity,
                stack,
                puffkin_util::math::vector3::Vector3::default(),
                puffkin_core::entity::item::ItemEntity::DEFAULT_PICKUP_DELAY,
            ));
        let spawned = Arc::clone(&item_entity);
        run_blocking(accessor, move || {
            world.spawn_entity(spawned);
        })
        .await?;
        accessor.add_res(item_entity)
    }

    async fn drop_item_naturally(
        accessor: &Accessor<PluginHostState, Self>,
        world: Resource<World>,
        pos: WitPosition,
        item: Resource<crate::puffkin::plugin::item_stack::ItemStack>,
    ) -> wasmtime::Result<Resource<puffkin::plugin::world::Entity>> {
        let stack = accessor.take_res(item)?.lock().await.clone();
        let world = accessor.with(|mut host| world_from_state(host.get(), &world))?;
        let pos_vec = super::events::from_wasm_position(pos);
        let height = f64::from(puffkin_data::entity::EntityType::ITEM.dimension[1]) / 2.0;
        let random = world.random();
        let natural_pos = puffkin_util::math::vector3::Vector3::new(
            pos_vec.x + 0.5 + (random.next_f64() * 0.5 - 0.25),
            pos_vec.y + 0.5 + (random.next_f64() * 0.5 - 0.25) - height,
            pos_vec.z + 0.5 + (random.next_f64() * 0.5 - 0.25),
        );
        let entity = puffkin_core::entity::Entity::new(
            Arc::clone(&world),
            natural_pos,
            &puffkin_data::entity::EntityType::ITEM,
        );
        let item_entity: Arc<dyn puffkin_core::entity::EntityBase> =
            Arc::new(puffkin_core::entity::item::ItemEntity::new(entity, stack));
        let spawned = Arc::clone(&item_entity);
        run_blocking(accessor, move || {
            world.spawn_entity(spawned);
        })
        .await?;
        accessor.add_res(item_entity)
    }

    async fn drop_stack(
        accessor: &Accessor<PluginHostState, Self>,
        world: Resource<World>,
        pos: WitBlockPos,
        item: Resource<crate::puffkin::plugin::item_stack::ItemStack>,
    ) -> wasmtime::Result<()> {
        let stack = accessor.take_res(item)?.lock().await.clone();
        let world = accessor.with(|mut host| world_from_state(host.get(), &world))?;
        let internal_pos = BlockPos::new(pos.x, pos.y, pos.z);
        run_blocking(accessor, move || {
            world.drop_stack(&internal_pos, stack);
        })
        .await
    }

    async fn spawn_experience_orb(
        accessor: &Accessor<PluginHostState, Self>,
        world: Resource<World>,
        pos: WitPosition,
        amount: u32,
    ) -> wasmtime::Result<()> {
        if amount == 0 {
            return Ok(());
        }
        let world = accessor.with(|mut host| world_from_state(host.get(), &world))?;
        let pos_vec = super::events::from_wasm_position(pos);
        run_blocking(accessor, move || {
            puffkin_core::entity::experience_orb::ExperienceOrbEntity::spawn(
                &world, pos_vec, amount,
            );
        })
        .await
    }

    async fn spawn_entity_with_uuid(
        accessor: &Accessor<PluginHostState, Self>,
        world: Resource<World>,
        entity_type: puffkin::plugin::entity_types::EntityType,
        pos: puffkin::plugin::common::Position,
        id: puffkin::plugin::uuid::Uuid,
        yaw: f32,
        pitch: f32,
    ) -> wasmtime::Result<Option<Resource<puffkin::plugin::world::Entity>>> {
        let world = accessor.with(|mut host| world_from_state(host.get(), &world))?;
        let internal_type = super::entity::from_wit_entity_type(entity_type)?;
        let pos = puffkin_util::math::vector3::Vector3::new(pos.0, pos.1, pos.2);
        let uuid = <puffkin::plugin::uuid::Uuid as crate::uuid::UuidExt>::from_wit(&id);
        let entity = puffkin_core::entity::r#type::from_type(internal_type, pos, &world, uuid);
        finalize_plugin_spawn(&entity, &world);
        spawn_entity_with_rotation(accessor, world, entity, yaw, pitch).await
    }

    async fn spawn_item_with_uuid(
        accessor: &Accessor<PluginHostState, Self>,
        world: Resource<World>,
        pos: WitPosition,
        item: Resource<crate::puffkin::plugin::item_stack::ItemStack>,
        id: puffkin::plugin::uuid::Uuid,
        yaw: f32,
        pitch: f32,
    ) -> wasmtime::Result<Option<Resource<puffkin::plugin::world::Entity>>> {
        let stack = accessor.take_res(item)?.lock().await.clone();
        let world = accessor.with(|mut host| world_from_state(host.get(), &world))?;
        let pos_vec = super::events::from_wasm_position(pos);
        let base = puffkin_core::entity::Entity::from_uuid(
            <puffkin::plugin::uuid::Uuid as crate::uuid::UuidExt>::from_wit(&id),
            Arc::clone(&world),
            pos_vec,
            &puffkin_data::entity::EntityType::ITEM,
        );
        let entity: Arc<dyn puffkin_core::entity::EntityBase> =
            Arc::new(puffkin_core::entity::item::ItemEntity::new(base, stack));
        spawn_entity_with_rotation(accessor, world, entity, yaw, pitch).await
    }

    async fn spawn_experience_orb_with_uuid(
        accessor: &Accessor<PluginHostState, Self>,
        world: Resource<World>,
        pos: WitPosition,
        amount: u32,
        id: puffkin::plugin::uuid::Uuid,
        yaw: f32,
        pitch: f32,
    ) -> wasmtime::Result<Option<Resource<puffkin::plugin::world::Entity>>> {
        let world = accessor.with(|mut host| world_from_state(host.get(), &world))?;
        let pos_vec = super::events::from_wasm_position(pos);
        let base = puffkin_core::entity::Entity::from_uuid(
            <puffkin::plugin::uuid::Uuid as crate::uuid::UuidExt>::from_wit(&id),
            Arc::clone(&world),
            pos_vec,
            &puffkin_data::entity::EntityType::EXPERIENCE_ORB,
        );
        let entity: Arc<dyn puffkin_core::entity::EntityBase> = Arc::new(
            puffkin_core::entity::experience_orb::ExperienceOrbEntity::new(
                base,
                amount.min(i32::MAX as u32),
            ),
        );
        spawn_entity_with_rotation(accessor, world, entity, yaw, pitch).await
    }
}

/// A plugin cannot know when a chunk unloads. So a chunk that is gone counts as empty and keeps
/// nothing, like a place in the world that is not loaded, and never stops the plugin.
impl puffkin::plugin::world::HostChunk for PluginHostState {
    fn get_x(&mut self, chunk: Resource<WitChunk>) -> wasmtime::Result<i32> {
        Ok(self.get(&chunk)?.pos.x)
    }

    fn get_z(&mut self, chunk: Resource<WitChunk>) -> wasmtime::Result<i32> {
        Ok(self.get(&chunk)?.pos.y)
    }

    fn get_world(&mut self, chunk: Resource<WitChunk>) -> wasmtime::Result<Resource<World>> {
        let world = self.get(&chunk)?.world.clone();
        self.add(world)
    }

    fn is_loaded(&mut self, chunk: Resource<WitChunk>) -> wasmtime::Result<bool> {
        Ok(self.get(&chunk)?.loaded().is_some())
    }

    fn is_force_loaded(&mut self, chunk: Resource<WitChunk>) -> wasmtime::Result<bool> {
        let PluginChunk { world, pos, .. } = self.get(&chunk)?;
        Ok(world.forced_chunks.lock_ignore_poison().contains(pos))
    }

    fn set_force_loaded(
        &mut self,
        chunk: Resource<WitChunk>,
        forced: bool,
    ) -> wasmtime::Result<()> {
        let PluginChunk { world, pos, .. } = self.get(&chunk)?.clone();
        let changed = {
            let mut forced_chunks = world.forced_chunks.lock_ignore_poison();
            if forced {
                forced_chunks.insert(pos)
            } else {
                forced_chunks.remove(&pos)
            }
        };
        if changed {
            let mut loading = world.level.chunk_loading.lock_ignore_poison();
            if forced {
                loading.add_force_ticket(pos);
            } else {
                loading.remove_force_ticket(pos);
            }
            loading.send_change();
            drop(loading);
            world.update_active_chunks();
        }
        Ok(())
    }

    fn get_entities(
        &mut self,
        chunk: Resource<WitChunk>,
    ) -> wasmtime::Result<Vec<Resource<puffkin::plugin::entity::Entity>>> {
        let held = self.get(&chunk)?.clone();
        if held.loaded().is_none() {
            return Ok(Vec::new());
        }
        let (world, chunk_pos) = (held.world, held.pos);
        let mut entities = Vec::new();
        for player in world.players.load().iter() {
            if player.living_entity.entity.chunk_pos.load() == chunk_pos {
                entities
                    .push(self.add(player.clone() as Arc<dyn puffkin_core::entity::EntityBase>)?);
            }
        }
        for entity in world.entities.load().iter() {
            if entity.get_entity().chunk_pos.load() == chunk_pos {
                entities.push(self.add(entity.clone())?);
            }
        }
        Ok(entities)
    }

    fn get_inhabited_time(&mut self, chunk: Resource<WitChunk>) -> wasmtime::Result<i64> {
        let Some(chunk_data) = self.get(&chunk)?.loaded() else {
            return Ok(0);
        };
        Ok(chunk_data
            .inhabited_time
            .load(std::sync::atomic::Ordering::Relaxed) as i64)
    }

    fn set_inhabited_time(&mut self, chunk: Resource<WitChunk>, time: i64) -> wasmtime::Result<()> {
        let Some(chunk_data) = self.get(&chunk)?.loaded() else {
            return Ok(());
        };
        chunk_data
            .inhabited_time
            .store(time.max(0) as u64, std::sync::atomic::Ordering::Relaxed);
        chunk_data.mark_dirty(true);
        Ok(())
    }

    fn get_block_state_id(
        &mut self,
        chunk: Resource<WitChunk>,
        pos: WitBlockPos,
    ) -> wasmtime::Result<u16> {
        let Some(chunk_data) = self.get(&chunk)?.loaded() else {
            return Ok(BlockStateId::AIR.as_u16());
        };
        Ok(chunk_data
            .section
            .get_block_absolute_y(pos.x as usize, pos.y, pos.z as usize)
            .unwrap_or(BlockStateId::AIR)
            .as_u16())
    }

    fn get_block_state(
        &mut self,
        chunk: Resource<WitChunk>,
        pos: WitBlockPos,
    ) -> wasmtime::Result<WitBlockState> {
        let held = self.get(&chunk)?;
        let block = |chunk: Arc<ChunkData>| {
            (chunk.section).get_block_absolute_y(pos.x as usize, pos.y, pos.z as usize)
        };
        let id = held.loaded().and_then(block).unwrap_or(BlockStateId::AIR);
        let world_pos = BlockPos::new(held.pos.x * 16 + pos.x, pos.y, held.pos.y * 16 + pos.z);
        Ok(to_wit_block_state(id.to_state(), Some(&world_pos)))
    }

    fn get_block(
        &mut self,
        chunk: Resource<WitChunk>,
        pos: WitBlockPos,
    ) -> wasmtime::Result<WitBlock> {
        let Some(chunk_data) = self.get(&chunk)?.loaded() else {
            return Ok(to_wit_block(&puffkin_data::Block::AIR));
        };
        let id = chunk_data
            .section
            .get_block_absolute_y(pos.x as usize, pos.y, pos.z as usize)
            .unwrap_or(BlockStateId::AIR);
        let block = puffkin_data::Block::from_state_id(id);
        Ok(to_wit_block(block))
    }

    fn set_block(
        &mut self,
        chunk: Resource<WitChunk>,
        pos: WitBlockPos,
        block: WitBlock,
    ) -> wasmtime::Result<()> {
        let block_id = BlockId::from_raw(block.id).unwrap_or(BlockId::AIR);
        let default_state_id = puffkin_data::Block::from_id(block_id)
            .default_state
            .id
            .as_u16();
        self.set_block_state(chunk, pos, default_state_id)
    }

    fn set_block_by_id(
        &mut self,
        chunk: Resource<WitChunk>,
        pos: WitBlockPos,
        block_id: u16,
    ) -> wasmtime::Result<()> {
        let Some(id) = BlockId::from_raw(block_id) else {
            return Err(wasmtime::Error::msg("Invalid BlockId"));
        };
        let default_state_id = puffkin_data::Block::from_id(id).default_state.id.as_u16();
        self.set_block_state(chunk, pos, default_state_id)
    }

    fn set_block_state(
        &mut self,
        chunk: Resource<WitChunk>,
        pos: WitBlockPos,
        state: u16,
    ) -> wasmtime::Result<()> {
        let Some(state) = BlockStateId::from_raw(state) else {
            return Err(wasmtime::Error::msg("Invalid BlockStateId"));
        };
        let held = self.get(&chunk)?;
        let Some(chunk_data) = held.loaded() else {
            return Ok(());
        };

        let replaced =
            chunk_data.set_block_absolute_y(pos.x as usize, pos.y, pos.z as usize, state);

        if replaced != state {
            chunk_data.mark_dirty(true);
            let absolute_pos =
                BlockPos::new(chunk_data.x * 16 + pos.x, pos.y, chunk_data.z * 16 + pos.z);
            held.world.register_block_change(absolute_pos, state);
        }

        Ok(())
    }

    fn get_biome_raw_id(
        &mut self,
        chunk: Resource<WitChunk>,
        pos: WitBlockPos,
    ) -> wasmtime::Result<Option<u8>> {
        Ok(self.get(&chunk)?.loaded().and_then(|chunk| {
            chunk
                .section
                .get_stored_biome(pos.x as usize, pos.y, pos.z as usize)
        }))
    }

    fn get_biome(
        &mut self,
        chunk: Resource<WitChunk>,
        pos: WitBlockPos,
    ) -> wasmtime::Result<puffkin::plugin::biomes::Biome> {
        let Some(chunk_data) = self.get(&chunk)?.loaded() else {
            return Self::get_wit_biome(&puffkin_data::biome::Biome::PLAINS);
        };
        let id = chunk_data
            .section
            .get_stored_biome(pos.x as usize, pos.y, pos.z as usize)
            .unwrap_or(0);
        let biome =
            puffkin_data::biome::Biome::from_id(id).unwrap_or(&puffkin_data::biome::Biome::PLAINS);

        Self::get_wit_biome(biome)
    }

    fn set_biome(
        &mut self,
        chunk: Resource<WitChunk>,
        pos: WitBlockPos,
        biome: puffkin::plugin::biomes::Biome,
    ) -> wasmtime::Result<()> {
        let internal_biome = from_wit_biome(biome)?;
        let Some(chunk_data) = self.get(&chunk)?.loaded() else {
            return Ok(());
        };
        let y_rel = pos.y - chunk_data.section.min_y;
        if y_rel >= 0 && (0..16).contains(&pos.x) && (0..16).contains(&pos.z) {
            let rel_x = (pos.x as usize >> 2) & 3;
            let rel_y = y_rel as usize >> 2;
            let rel_z = (pos.z as usize >> 2) & 3;
            chunk_data
                .section
                .set_relative_biome(rel_x, rel_y, rel_z, internal_biome.id);
            chunk_data.mark_dirty(true);
        }
        Ok(())
    }

    fn get_block_entity(
        &mut self,
        chunk: Resource<WitChunk>,
        pos: WitBlockPos,
    ) -> wasmtime::Result<Option<BlockEntityType>> {
        let held = self.get(&chunk)?;
        if held.loaded().is_none() {
            return Ok(None);
        }
        let absolute_pos = BlockPos::new(held.pos.x * 16 + pos.x, pos.y, held.pos.y * 16 + pos.z);
        let block_entity = held.world.get_block_entity(&absolute_pos);

        block_entity.map_or_else(|| Ok(None), |be| self.get_wit_block_entity(be))
    }

    fn get_top_block_y(
        &mut self,
        chunk: Resource<WitChunk>,
        x: i32,
        z: i32,
    ) -> wasmtime::Result<i32> {
        let held = self.get(&chunk)?;
        let Some(chunk_data) = held.loaded() else {
            return Ok(held.world.min_y);
        };
        Ok(chunk_data.heightmap.lock_ignore_poison().get(
            ChunkHeightmapType::WorldSurface,
            x,
            z,
            chunk_data.section.min_y,
        ))
    }

    fn get_sky_light(
        &mut self,
        chunk: Resource<WitChunk>,
        pos: WitBlockPos,
    ) -> wasmtime::Result<u8> {
        let Some(chunk_data) = self.get(&chunk)?.loaded() else {
            return Ok(0);
        };
        let section_index = (pos.y - chunk_data.section.min_y) as usize / 16;
        Ok(chunk_data
            .light_engine
            .lock_ignore_poison()
            .sky_light
            .get(section_index)
            .map_or(0, |c| {
                c.get(pos.x as usize, pos.y as usize % 16, pos.z as usize)
            }))
    }

    fn get_block_light(
        &mut self,
        chunk: Resource<WitChunk>,
        pos: WitBlockPos,
    ) -> wasmtime::Result<u8> {
        let Some(chunk_data) = self.get(&chunk)?.loaded() else {
            return Ok(0);
        };
        let section_index = (pos.y - chunk_data.section.min_y) as usize / 16;
        Ok(chunk_data
            .light_engine
            .lock_ignore_poison()
            .block_light
            .get(section_index)
            .map_or(0, |c| {
                c.get(pos.x as usize, pos.y as usize % 16, pos.z as usize)
            }))
    }

    fn set_custom_data(
        &mut self,
        chunk: Resource<WitChunk>,
        namespace: String,
        key: String,
        value: super::common::WitNbtTree,
    ) -> wasmtime::Result<()> {
        let tag = super::common::from_wit_nbt_tree(&value).map_err(wasmtime::Error::msg)?;
        let Some(chunk_data) = self.get(&chunk)?.loaded() else {
            return Ok(());
        };
        chunk_data.set_custom_data(&namespace, &key, tag);
        Ok(())
    }

    fn get_custom_data(
        &mut self,
        chunk: Resource<WitChunk>,
        namespace: String,
        key: String,
    ) -> wasmtime::Result<Option<super::common::WitNbtTree>> {
        let Some(chunk_data) = self.get(&chunk)?.loaded() else {
            return Ok(None);
        };
        let tag = chunk_data.get_custom_data(&namespace, &key);
        Ok(tag.map(super::common::to_wit_nbt_tree))
    }

    fn remove_custom_data(
        &mut self,
        chunk: Resource<WitChunk>,
        namespace: String,
        key: String,
    ) -> wasmtime::Result<()> {
        let Some(chunk_data) = self.get(&chunk)?.loaded() else {
            return Ok(());
        };
        chunk_data.remove_custom_data(&namespace, &key);
        Ok(())
    }

    fn has_custom_data(
        &mut self,
        chunk: Resource<WitChunk>,
        namespace: String,
        key: String,
    ) -> wasmtime::Result<bool> {
        let Some(chunk_data) = self.get(&chunk)?.loaded() else {
            return Ok(false);
        };
        Ok(chunk_data.has_custom_data(&namespace, &key))
    }

    fn drop(&mut self, rep: Resource<WitChunk>) -> wasmtime::Result<()> {
        self.drop(rep)
    }
}

impl puffkin::plugin::world::HostWorldBorder for PluginHostState {
    fn get_center_x(&mut self, border: Resource<WitWorldBorder>) -> wasmtime::Result<f64> {
        let border_res = self.get(&border)?;
        Ok(border_res.worldborder.lock_ignore_poison().center_x)
    }

    fn get_center_z(&mut self, border: Resource<WitWorldBorder>) -> wasmtime::Result<f64> {
        let border_res = self.get(&border)?;
        Ok(border_res.worldborder.lock_ignore_poison().center_z)
    }

    fn get_center(&mut self, border: Resource<WitWorldBorder>) -> wasmtime::Result<WitPosition> {
        let border_res = self.get(&border)?;
        let guard = border_res.worldborder.lock_ignore_poison();
        Ok(super::events::to_wasm_position(
            puffkin_util::math::vector3::Vector3::new(guard.center_x, 0.0, guard.center_z),
        ))
    }

    fn set_center(
        &mut self,
        border: Resource<WitWorldBorder>,
        x: f64,
        z: f64,
    ) -> wasmtime::Result<()> {
        let border_res = self.get(&border)?;
        let world = border_res.clone();
        world
            .worldborder
            .lock_ignore_poison()
            .set_center(&world, x, z);
        Ok(())
    }

    fn get_diameter(&mut self, border: Resource<WitWorldBorder>) -> wasmtime::Result<f64> {
        let border_res = self.get(&border)?;
        Ok(border_res.worldborder.lock_ignore_poison().size)
    }

    fn get_size(&mut self, border: Resource<WitWorldBorder>) -> wasmtime::Result<f64> {
        self.get_diameter(border)
    }

    fn set_diameter(
        &mut self,
        border: Resource<WitWorldBorder>,
        diameter: f64,
        speed: Option<u64>,
    ) -> wasmtime::Result<()> {
        let border_res = self.get(&border)?;
        let world = border_res.clone();
        world.worldborder.lock_ignore_poison().set_diameter(
            &world,
            diameter,
            speed.map(|s| s as i64),
        );
        Ok(())
    }

    fn set_size(&mut self, border: Resource<WitWorldBorder>, size: f64) -> wasmtime::Result<()> {
        self.set_diameter(border, size, None)
    }

    fn set_size_transition(
        &mut self,
        border: Resource<WitWorldBorder>,
        new_size: f64,
        time_seconds: u64,
    ) -> wasmtime::Result<()> {
        let speed_ticks = time_seconds.saturating_mul(20);
        self.set_diameter(border, new_size, Some(speed_ticks))
    }

    fn get_target_diameter(&mut self, border: Resource<WitWorldBorder>) -> wasmtime::Result<f64> {
        let border_res = self.get(&border)?;
        Ok(border_res.worldborder.lock_ignore_poison().lerp_target())
    }

    fn get_target_speed(&mut self, border: Resource<WitWorldBorder>) -> wasmtime::Result<i64> {
        let border_res = self.get(&border)?;
        Ok(border_res.worldborder.lock_ignore_poison().lerp_time())
    }

    fn get_warning_distance(&mut self, border: Resource<WitWorldBorder>) -> wasmtime::Result<i32> {
        let border_res = self.get(&border)?;
        Ok(border_res.worldborder.lock_ignore_poison().warning_blocks)
    }

    fn set_warning_distance(
        &mut self,
        border: Resource<WitWorldBorder>,
        distance: i32,
    ) -> wasmtime::Result<()> {
        let border_res = self.get(&border)?;
        let world = border_res.clone();
        world
            .worldborder
            .lock_ignore_poison()
            .set_warning_distance(&world, distance);
        Ok(())
    }

    fn get_warning_delay(&mut self, border: Resource<WitWorldBorder>) -> wasmtime::Result<i32> {
        let border_res = self.get(&border)?;
        Ok(border_res.worldborder.lock_ignore_poison().warning_time)
    }

    fn set_warning_delay(
        &mut self,
        border: Resource<WitWorldBorder>,
        delay: i32,
    ) -> wasmtime::Result<()> {
        let border_res = self.get(&border)?;
        let world = border_res.clone();
        world
            .worldborder
            .lock_ignore_poison()
            .set_warning_delay(&world, delay);
        Ok(())
    }

    fn get_warning_time(&mut self, border: Resource<WitWorldBorder>) -> wasmtime::Result<i32> {
        self.get_warning_delay(border)
    }

    fn set_warning_time(
        &mut self,
        border: Resource<WitWorldBorder>,
        time: i32,
    ) -> wasmtime::Result<()> {
        self.set_warning_delay(border, time)
    }

    fn get_damage_buffer(&mut self, border: Resource<WitWorldBorder>) -> wasmtime::Result<f64> {
        let border_res = self.get(&border)?;
        Ok(border_res.worldborder.lock_ignore_poison().buffer)
    }

    fn set_damage_buffer(
        &mut self,
        border: Resource<WitWorldBorder>,
        buffer: f64,
    ) -> wasmtime::Result<()> {
        let border_res = self.get(&border)?;
        border_res
            .worldborder
            .lock_ignore_poison()
            .set_damage_buffer(buffer);
        Ok(())
    }

    fn get_damage_amount(&mut self, border: Resource<WitWorldBorder>) -> wasmtime::Result<f64> {
        let border_res = self.get(&border)?;
        Ok(border_res.worldborder.lock_ignore_poison().damage_per_block)
    }

    fn set_damage_amount(
        &mut self,
        border: Resource<WitWorldBorder>,
        damage: f64,
    ) -> wasmtime::Result<()> {
        let border_res = self.get(&border)?;
        border_res
            .worldborder
            .lock_ignore_poison()
            .set_damage_per_block(damage);
        Ok(())
    }

    fn contains(
        &mut self,
        border: Resource<WitWorldBorder>,
        x: f64,
        z: f64,
    ) -> wasmtime::Result<bool> {
        let border_res = self.get(&border)?;
        Ok(border_res.worldborder.lock_ignore_poison().contains(x, z))
    }

    fn contains_pos(
        &mut self,
        border: Resource<WitWorldBorder>,
        pos: WitPosition,
    ) -> wasmtime::Result<bool> {
        let border_res = self.get(&border)?;
        Ok(border_res
            .worldborder
            .lock_ignore_poison()
            .contains(pos.0, pos.2))
    }

    fn get_max_center_coordinate(
        &mut self,
        border: Resource<WitWorldBorder>,
    ) -> wasmtime::Result<i32> {
        let border_res = self.get(&border)?;
        Ok(border_res
            .worldborder
            .lock_ignore_poison()
            .portal_teleport_boundary)
    }

    fn set_max_center_coordinate(
        &mut self,
        border: Resource<WitWorldBorder>,
        max: i32,
    ) -> wasmtime::Result<()> {
        let border_res = self.get(&border)?;
        border_res
            .worldborder
            .lock_ignore_poison()
            .portal_teleport_boundary = max;
        Ok(())
    }

    fn holds_fluids(&mut self, border: Resource<WitWorldBorder>) -> wasmtime::Result<bool> {
        let border_res = self.get(&border)?;
        Ok(border_res.worldborder.lock_ignore_poison().holds_fluids())
    }

    fn set_holds_fluids(
        &mut self,
        border: Resource<WitWorldBorder>,
        holds: bool,
    ) -> wasmtime::Result<()> {
        let border_res = self.get(&border)?;
        border_res
            .worldborder
            .lock_ignore_poison()
            .set_holds_fluids(holds);
        Ok(())
    }

    fn reset(&mut self, border: Resource<WitWorldBorder>) -> wasmtime::Result<()> {
        let border_res = self.get(&border)?;
        let world = border_res.clone();
        world.worldborder.lock_ignore_poison().reset(&world);
        Ok(())
    }

    fn drop(&mut self, rep: Resource<WitWorldBorder>) -> wasmtime::Result<()> {
        self.drop(rep)
    }
}

impl puffkin::plugin::world::HostChunkBuffer for PluginHostState {
    fn get_x(
        &mut self,
        this: Resource<puffkin::plugin::world::ChunkBuffer>,
    ) -> wasmtime::Result<i32> {
        let res = self.get(&this)?;
        Ok(res.x)
    }

    fn get_z(
        &mut self,
        this: Resource<puffkin::plugin::world::ChunkBuffer>,
    ) -> wasmtime::Result<i32> {
        let res = self.get(&this)?;
        Ok(res.z)
    }

    fn get_min_y(
        &mut self,
        this: Resource<puffkin::plugin::world::ChunkBuffer>,
    ) -> wasmtime::Result<i32> {
        let res = self.get(&this)?;
        Ok(res.min_y)
    }

    fn get_height(
        &mut self,
        this: Resource<puffkin::plugin::world::ChunkBuffer>,
    ) -> wasmtime::Result<u32> {
        let res = self.get(&this)?;
        Ok(res.height)
    }

    fn set_block_state_id(
        &mut self,
        this: Resource<puffkin::plugin::world::ChunkBuffer>,
        x: u8,
        y: i32,
        z: u8,
        state_id: u16,
    ) -> wasmtime::Result<()> {
        let res = self.get(&this)?;
        if x < 16 && z < 16 {
            let world_x =
                puffkin_world::generation::positions::chunk_pos::start_block_x(res.x) + x as i32;
            let world_z =
                puffkin_world::generation::positions::chunk_pos::start_block_z(res.z) + z as i32;
            let mut proto = res.proto_chunk.lock_ignore_poison();
            let block_state = puffkin_data::BlockState::from_id(
                puffkin_data::BlockStateId::from_raw_or_air(state_id),
            );
            proto.set_block_state(world_x, y, world_z, block_state);
        }
        Ok(())
    }

    fn get_block_state_id(
        &mut self,
        this: Resource<puffkin::plugin::world::ChunkBuffer>,
        x: u8,
        y: i32,
        z: u8,
    ) -> wasmtime::Result<u16> {
        let res = self.get(&this)?;
        if x < 16 && z < 16 {
            let proto = res.proto_chunk.lock_ignore_poison();
            let local_y = y - proto.bottom_y() as i32;
            if local_y >= 0 && local_y < proto.height() as i32 {
                Ok(proto
                    .get_block_state_raw(x as i32, local_y, z as i32)
                    .as_u16())
            } else {
                Ok(0)
            }
        } else {
            Ok(0)
        }
    }

    fn fill_layer(
        &mut self,
        this: Resource<puffkin::plugin::world::ChunkBuffer>,
        y: i32,
        state_id: u16,
    ) -> wasmtime::Result<()> {
        let res = self.get(&this)?;
        let start_x = puffkin_world::generation::positions::chunk_pos::start_block_x(res.x);
        let start_z = puffkin_world::generation::positions::chunk_pos::start_block_z(res.z);
        let block_state = puffkin_data::BlockState::from_id(
            puffkin_data::BlockStateId::from_raw_or_air(state_id),
        );
        let mut proto = res.proto_chunk.lock_ignore_poison();
        for x in 0..16 {
            for z in 0..16 {
                proto.set_block_state(start_x + x, y, start_z + z, block_state);
            }
        }
        Ok(())
    }

    fn fill_range(
        &mut self,
        this: Resource<puffkin::plugin::world::ChunkBuffer>,
        x: u8,
        min_y: i32,
        max_y: i32,
        z: u8,
        state_id: u16,
    ) -> wasmtime::Result<()> {
        let res = self.get(&this)?;
        if x < 16 && z < 16 {
            let world_x =
                puffkin_world::generation::positions::chunk_pos::start_block_x(res.x) + x as i32;
            let world_z =
                puffkin_world::generation::positions::chunk_pos::start_block_z(res.z) + z as i32;
            let block_state = puffkin_data::BlockState::from_id(
                puffkin_data::BlockStateId::from_raw_or_air(state_id),
            );
            let mut proto = res.proto_chunk.lock_ignore_poison();
            for y in min_y..=max_y {
                proto.set_block_state(world_x, y, world_z, block_state);
            }
        }
        Ok(())
    }

    fn fill_cuboid(
        &mut self,
        this: Resource<puffkin::plugin::world::ChunkBuffer>,
        min_x: u8,
        min_y: i32,
        min_z: u8,
        max_x: u8,
        max_y: i32,
        max_z: u8,
        state_id: u16,
    ) -> wasmtime::Result<()> {
        let res = self.get(&this)?;
        let start_x = puffkin_world::generation::positions::chunk_pos::start_block_x(res.x);
        let start_z = puffkin_world::generation::positions::chunk_pos::start_block_z(res.z);
        let block_state = puffkin_data::BlockState::from_id(
            puffkin_data::BlockStateId::from_raw_or_air(state_id),
        );
        let mut proto = res.proto_chunk.lock_ignore_poison();
        let max_x = max_x.min(15);
        let max_z = max_z.min(15);
        for x in min_x..=max_x {
            for y in min_y..=max_y {
                for z in min_z..=max_z {
                    proto.set_block_state(start_x + x as i32, y, start_z + z as i32, block_state);
                }
            }
        }
        Ok(())
    }

    fn set_biome(
        &mut self,
        this: Resource<puffkin::plugin::world::ChunkBuffer>,
        x: u8,
        y: i32,
        z: u8,
        biome: puffkin::plugin::biomes::Biome,
    ) -> wasmtime::Result<()> {
        let res = self.get(&this)?;
        if x < 16 && z < 16 {
            let biome_id = biome as u8;
            let mut proto = res.proto_chunk.lock_ignore_poison();
            let biome_x = x as i32 / 4;
            let biome_z = z as i32 / 4;
            let biome_y = (y - proto.bottom_y() as i32) / 4;
            if biome_y >= 0 && (biome_y as usize) < (proto.height() as usize / 4) {
                let index = proto.local_biome_pos_to_biome_index(biome_x, biome_y, biome_z);
                if index < proto.flat_biome_map.len() {
                    proto.flat_biome_map[index] = biome_id;
                }
            }
        }
        Ok(())
    }

    fn fill_biome(
        &mut self,
        this: Resource<puffkin::plugin::world::ChunkBuffer>,
        biome: puffkin::plugin::biomes::Biome,
    ) -> wasmtime::Result<()> {
        let res = self.get(&this)?;
        let biome_id = biome as u8;
        let mut proto = res.proto_chunk.lock_ignore_poison();
        proto.flat_biome_map.fill(biome_id);
        Ok(())
    }

    fn drop(&mut self, rep: Resource<puffkin::plugin::world::ChunkBuffer>) -> wasmtime::Result<()> {
        self.drop(rep)
    }
}

struct ProtoChunkRestore<'a> {
    target: &'a mut puffkin_world::ProtoChunk,
    source: Arc<StdMutex<puffkin_world::ProtoChunk>>,
}

impl Drop for ProtoChunkRestore<'_> {
    fn drop(&mut self) {
        let mut source = self.source.lock_ignore_poison();
        std::mem::swap(self.target, &mut source);
    }
}

#[derive(Clone)]
pub struct WasmChunkGenerator {
    pub generator_id: u32,
    pub plugin: Arc<crate::plugin::WasmPlugin>,
    pub dimension: puffkin_data::dimension::Dimension,
    pub seed: u64,
    pub server: Arc<puffkin_core::server::Server>,
}

impl WasmChunkGenerator {
    fn invoke_phase(
        &self,
        phase: puffkin::plugin::world::GenerationPhase,
        proto_chunk: &mut puffkin_world::ProtoChunk,
    ) {
        let x = proto_chunk.x;
        let z = proto_chunk.z;
        let min_y = proto_chunk.bottom_y() as i32;
        let height = proto_chunk.height() as u32;
        let placeholder_generator =
            puffkin_world::generation::generator::WorldGenerator::Custom(Arc::new(self.clone()));
        let placeholder = puffkin_world::ProtoChunk::new(x, z, &placeholder_generator);
        let owned_proto_chunk = std::mem::replace(proto_chunk, placeholder);
        let shared_proto_chunk = Arc::new(StdMutex::new(owned_proto_chunk));
        let _restore = ProtoChunkRestore {
            target: proto_chunk,
            source: Arc::clone(&shared_proto_chunk),
        };
        let chunk_buffer = crate::state::ChunkBuffer {
            x,
            z,
            min_y,
            height,
            proto_chunk: Arc::clone(&shared_proto_chunk),
        };

        let plugin = Arc::clone(&self.plugin);
        let generator_id = self.generator_id;
        let run = async {
            let result = self
                .plugin
                .store
                .call_guest(move |mut guest| {
                    Box::pin(async move {
                        let (buffer_resource, buffer_rep) = guest.with(|mut store| {
                            let resource = store.data_mut().add(chunk_buffer)?;
                            let rep = resource.rep();
                            Ok::<_, wasmtime::Error>((resource, rep))
                        })?;
                        let result = plugin
                            .instance::<crate::Plugin>()
                            .call_handle_generate_phase(
                                &mut guest,
                                generator_id,
                                phase,
                                buffer_resource,
                            )
                            .await;
                        guest.with(|mut store| {
                            let _ = store.data_mut().resource_table.delete::<ChunkBuffer>(
                                wasmtime::component::Resource::new_own(buffer_rep),
                            );
                        });
                        result
                    })
                })
                .await;
            if let Err(error) = result {
                panic!("Wasm chunk generation phase failed for generator {generator_id}: {error}");
            }
        };

        block_on_callback(&self.server.runtime, run);
    }
}

impl puffkin_world::generation::generator::CustomChunkGenerator for WasmChunkGenerator {
    fn dimension(&self) -> &puffkin_data::dimension::Dimension {
        &self.dimension
    }

    fn seed(&self) -> u64 {
        self.seed
    }

    fn step_to_biomes(&self, chunk: &mut puffkin_world::ProtoChunk) {
        self.invoke_phase(puffkin::plugin::world::GenerationPhase::Biomes, chunk);
        chunk.stage = puffkin_world::chunk_system::StagedChunkEnum::Biomes;
    }

    fn step_to_noise(&self, chunk: &mut puffkin_world::ProtoChunk) {
        self.invoke_phase(puffkin::plugin::world::GenerationPhase::Noise, chunk);
        chunk.stage = puffkin_world::chunk_system::StagedChunkEnum::Noise;
    }

    fn step_to_surface(&self, chunk: &mut puffkin_world::ProtoChunk) {
        self.invoke_phase(puffkin::plugin::world::GenerationPhase::Surface, chunk);
        chunk.stage = puffkin_world::chunk_system::StagedChunkEnum::Surface;
    }

    fn step_to_carvers(&self, chunk: &mut puffkin_world::ProtoChunk) {
        chunk.stage = puffkin_world::chunk_system::StagedChunkEnum::Carvers;
    }

    fn step_to_features(
        &self,
        cache: &mut puffkin_world::chunk_system::generation_cache::Cache,
        _block_registry: &dyn puffkin_world::world::WorldPortalExt,
    ) {
        let mid = ((cache.size * cache.size) >> 1) as usize;
        let chunk = cache.chunks[mid].get_proto_chunk_mut();
        self.invoke_phase(puffkin::plugin::world::GenerationPhase::Features, chunk);
        chunk.stage = puffkin_world::chunk_system::StagedChunkEnum::Features;
    }
}

pub(crate) fn from_wit_particle(
    particle: puffkin::plugin::particles::Particle,
) -> wasmtime::Result<puffkin_data::particle::Particle> {
    puffkin_data::particle::Particle::from_id(particle as u16)
        .ok_or_else(|| wasmtime::Error::msg(format!("Unknown particle ID: {}", particle as u16)))
}

pub(crate) fn from_wit_sound(
    sound: puffkin::plugin::sounds::Sound,
) -> wasmtime::Result<puffkin_data::sound::Sound> {
    // The WIT enum is generated from the same sound list as `Sound`, in the same order.
    let index = sound as usize;
    puffkin_data::sound::Sound::slice()
        .get(index)
        .copied()
        .ok_or_else(|| wasmtime::Error::msg(format!("Invalid sound index: {index}")))
}

#[must_use]
pub const fn from_wit_sound_category(
    category: puffkin::plugin::sounds::SoundCategory,
) -> puffkin_data::sound::SoundCategory {
    match category {
        puffkin::plugin::sounds::SoundCategory::Master => {
            puffkin_data::sound::SoundCategory::Master
        }
        puffkin::plugin::sounds::SoundCategory::Music => puffkin_data::sound::SoundCategory::Music,
        puffkin::plugin::sounds::SoundCategory::Records => {
            puffkin_data::sound::SoundCategory::Records
        }
        puffkin::plugin::sounds::SoundCategory::Weather => {
            puffkin_data::sound::SoundCategory::Weather
        }
        puffkin::plugin::sounds::SoundCategory::Blocks => {
            puffkin_data::sound::SoundCategory::Blocks
        }
        puffkin::plugin::sounds::SoundCategory::Hostile => {
            puffkin_data::sound::SoundCategory::Hostile
        }
        puffkin::plugin::sounds::SoundCategory::Neutral => {
            puffkin_data::sound::SoundCategory::Neutral
        }
        puffkin::plugin::sounds::SoundCategory::Players => {
            puffkin_data::sound::SoundCategory::Players
        }
        puffkin::plugin::sounds::SoundCategory::Ambient => {
            puffkin_data::sound::SoundCategory::Ambient
        }
        puffkin::plugin::sounds::SoundCategory::Voice => puffkin_data::sound::SoundCategory::Voice,
        puffkin::plugin::sounds::SoundCategory::Ui => puffkin_data::sound::SoundCategory::Ui,
    }
}

fn convert_generator_phases(
    phases: puffkin::plugin::world::GeneratorPhases,
) -> puffkin_world::generation::generator::GeneratorPhases {
    use puffkin::plugin::world::PhaseMode as WitPhaseMode;
    use puffkin_world::generation::generator::{GeneratorPhases, PhaseMode};

    let convert_mode = |mode: WitPhaseMode| match mode {
        WitPhaseMode::Vanilla => PhaseMode::Vanilla,
        WitPhaseMode::Custom => PhaseMode::Custom,
        WitPhaseMode::Skip => PhaseMode::Skip,
    };
    GeneratorPhases {
        biomes: convert_mode(phases.biomes),
        noise: convert_mode(phases.noise),
        surface: convert_mode(phases.surface),
        carvers: convert_mode(phases.carvers),
        features: convert_mode(phases.features),
        vanilla_structures: phases.vanilla_structures,
    }
}

fn convert_overlay_phases(
    phases: puffkin::plugin::world::OverlayPhases,
) -> puffkin_world::generation::generator::OverlayPhases {
    use puffkin::plugin::world::OverlayPhases;
    puffkin_world::generation::generator::OverlayPhases {
        biomes: phases.contains(OverlayPhases::BIOMES),
        noise: phases.contains(OverlayPhases::NOISE),
        surface: phases.contains(OverlayPhases::SURFACE),
        carvers: phases.contains(OverlayPhases::CARVERS),
        features: phases.contains(OverlayPhases::FEATURES),
    }
}

/// The vanilla generator a base worker needs, if any, and the worker.
type WorkerBase = (
    Option<Arc<puffkin_world::generation::generator::VanillaGenerator>>,
    Arc<dyn puffkin_world::generation::generator::CustomChunkGenerator>,
);

/// Compiles a base worldgen worker and picks the vanilla generator its phases need, reusing
/// `existing_vanilla` so the world keeps its noise settings and structure cache.
fn build_worker_base(
    wasm_bytes: &[u8],
    dimension: puffkin_data::dimension::Dimension,
    seed: u64,
    config: Vec<u8>,
    cache_dir: Option<&std::path::Path>,
    phases: puffkin_world::generation::generator::GeneratorPhases,
    existing_vanilla: Option<Arc<puffkin_world::generation::generator::VanillaGenerator>>,
) -> Result<WorkerBase, String> {
    let worker = crate::worldgen_worker::SyncWasmWorldgen::new(
        wasm_bytes,
        dimension.clone(),
        seed,
        config,
        cache_dir,
    )
    .map_err(|err| err.to_string())?;
    // An existing world keeps its vanilla generator even when no phase uses it now, so a later
    // worker that does use it gets the world's own noise settings back.
    let vanilla = existing_vanilla.or_else(|| {
        phases.uses_vanilla().then(|| {
            Arc::new(
                puffkin_world::generation::generator::VanillaGenerator::new_with_settings(
                    puffkin_util::world_seed::Seed(seed),
                    dimension,
                    None,
                ),
            )
        })
    });
    Ok((vanilla, Arc::new(worker)))
}

/// Compiles a worldgen worker and wraps it in a hybrid generator for a new world.
pub(crate) fn build_hybrid_generator(
    wasm_bytes: &[u8],
    config: Vec<u8>,
    cache_dir: Option<&std::path::Path>,
    phases: puffkin::plugin::world::GeneratorPhases,
    existing: &puffkin_world::generation::generator::WorldGenerator,
) -> Result<Arc<puffkin_world::generation::generator::WorldGenerator>, String> {
    use puffkin_world::generation::generator::{HybridChunkGenerator, WorldGenerator};

    let phases = convert_generator_phases(phases);
    let (vanilla, worker) = build_worker_base(
        wasm_bytes,
        existing.dimension().clone(),
        existing.seed(),
        config,
        cache_dir,
        phases,
        existing.vanilla().cloned(),
    )?;
    Ok(Arc::new(WorldGenerator::Hybrid(Box::new(
        HybridChunkGenerator::new(vanilla, Some(worker), phases),
    ))))
}

pub(crate) fn to_wit_biome(
    biome: &puffkin_data::biome::Biome,
) -> wasmtime::Result<puffkin::plugin::biomes::Biome> {
    let name = biome
        .registry_id
        .strip_prefix("minecraft:")
        .unwrap_or(biome.registry_id);
    let index = puffkin_data::biome::Biome::BUILT_IN
        .binary_search_by_key(&name, |b| b.registry_id)
        .map_err(|_| wasmtime::Error::msg(format!("Unknown biome: {}", biome.registry_id)))?;

    // SAFETY: The WIT enum is generated with variants matching Biome::BUILT_IN in alphabetical order.
    Ok(unsafe { std::mem::transmute::<u8, puffkin::plugin::biomes::Biome>(index as u8) })
}

pub(crate) fn from_wit_biome(
    biome: puffkin::plugin::biomes::Biome,
) -> wasmtime::Result<&'static puffkin_data::biome::Biome> {
    let index = biome as usize;
    u8::try_from(index)
        .ok()
        .and_then(puffkin_data::biome::Biome::from_id)
        .ok_or_else(|| wasmtime::Error::msg(format!("Invalid biome index: {index}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::puffkin::plugin::world::HostChunk;
    use puffkin_util::math::vector2::Vector2;

    /// It used to stop the whole plugin, and no plugin can prevent that a chunk unloads.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_chunk_that_unloads_is_empty_and_stops_no_plugin()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let world = puffkin_test_support::world(&folder, puffkin_core::content::Content::EMPTY);
        let place = Vector2::new(3, -2);
        let chunks = &world.level.loaded_chunks;
        chunks.insert(place, ChunkData::empty_sync(place.x, place.y));
        let mut state = PluginHostState::new();
        let held = PluginChunk::new(world.clone(), chunks.get(&place).ok_or("No chunk")?.value());
        let owned: Resource<WitChunk> = state.add(held)?;
        let chunk = || Resource::new_borrow(owned.rep());
        let pos = || WitBlockPos { x: 5, y: 64, z: 7 };
        let stone = puffkin_data::Block::STONE.default_state.id.as_u16();
        let air = BlockStateId::AIR.as_u16();

        state.set_block_state(chunk(), pos(), stone)?;
        assert_eq!(state.get_block_state_id(chunk(), pos())?, stone);
        chunks.remove(&place);

        assert!(!state.is_loaded(chunk())?);
        assert_eq!((state.get_x(chunk())?, state.get_z(chunk())?), (3, -2));
        state.set_block_state(chunk(), pos(), stone)?;
        state.set_block_by_id(chunk(), pos(), puffkin_data::Block::STONE.id.as_u16())?;
        assert_eq!(state.get_block_state_id(chunk(), pos())?, air);
        assert_eq!(state.get_block_state(chunk(), pos())?.id, air);
        assert_eq!(state.get_block(chunk(), pos())?.name, "air");
        assert!(state.get_block_entity(chunk(), pos())?.is_none());
        assert_eq!(state.get_top_block_y(chunk(), 5, 7)?, world.min_y);
        assert_eq!(state.get_sky_light(chunk(), pos())?, 0);
        assert_eq!(state.get_block_light(chunk(), pos())?, 0);
        let plains = puffkin::plugin::biomes::Biome::Plains;
        state.set_biome(chunk(), pos(), puffkin::plugin::biomes::Biome::Desert)?;
        assert_eq!(state.get_biome(chunk(), pos())?, plains);
        assert_eq!(state.get_biome_raw_id(chunk(), pos())?, None);
        state.set_inhabited_time(chunk(), 9)?;
        assert_eq!(state.get_inhabited_time(chunk())?, 0);
        assert!(state.get_entities(chunk())?.is_empty());
        let (name, key) = (|| "test".to_string(), || "key".to_string());
        state.remove_custom_data(chunk(), name(), key())?;
        assert!(state.get_custom_data(chunk(), name(), key())?.is_none());
        assert!(!state.has_custom_data(chunk(), name(), key())?);
        state.set_force_loaded(chunk(), true)?;
        assert!(state.is_force_loaded(chunk())?);

        // Somebody comes back, and the plugin still holds the same chunk.
        chunks.insert(place, ChunkData::empty_sync(place.x, place.y));
        assert!(state.is_loaded(chunk())?);
        state.set_block_state(chunk(), pos(), stone)?;
        assert_eq!(state.get_block_state_id(chunk(), pos())?, stone);
        Ok(())
    }

    #[test]
    fn wit_game_rules_keep_their_meaning() {
        for (wit, internal) in [
            (WitGameRule::AdvanceTime, GameRule::AdvanceTime),
            (
                WitGameRule::CommandBlockOutput,
                GameRule::CommandBlockOutput,
            ),
            (WitGameRule::SpawnMobs, GameRule::SpawnMobs),
            (WitGameRule::SpawnerBlocksWork, GameRule::SpawnerBlocksWork),
            (
                WitGameRule::WaterSourceConversion,
                GameRule::WaterSourceConversion,
            ),
        ] {
            assert_eq!(from_wit_game_rule(wit), internal);
        }
    }

    #[test]
    fn wit_particle_ids_match_internal_particle_ids() {
        let cases = [
            (
                puffkin::plugin::particles::Particle::AngryVillager,
                puffkin_data::particle::Particle::AngryVillager,
            ),
            (
                puffkin::plugin::particles::Particle::HappyVillager,
                puffkin_data::particle::Particle::HappyVillager,
            ),
            (
                puffkin::plugin::particles::Particle::SulfurCubeGoo,
                puffkin_data::particle::Particle::SulfurCubeGoo,
            ),
        ];

        for (wit, internal) in cases {
            assert_eq!(
                puffkin_data::particle::Particle::from_id(wit as u16),
                Some(internal)
            );
        }
    }

    #[test]
    fn wit_sounds_match_internal_sounds() {
        let cases = [
            (
                puffkin::plugin::sounds::Sound::EntityAllayAmbientWithItem,
                puffkin_data::sound::Sound::EntityAllayAmbientWithItem,
            ),
            (
                puffkin::plugin::sounds::Sound::EntityExperienceOrbPickup,
                puffkin_data::sound::Sound::EntityExperienceOrbPickup,
            ),
            (
                puffkin::plugin::sounds::Sound::MusicDisc11,
                puffkin_data::sound::Sound::MusicDisc11,
            ),
            (
                puffkin::plugin::sounds::Sound::BlockRedShrubPlace,
                puffkin_data::sound::Sound::BlockRedShrubPlace,
            ),
        ];

        for (wit, internal) in cases {
            assert_eq!(from_wit_sound(wit).ok(), Some(internal));
        }
    }
}
