use super::plant::crop::gourds::attached_stem::AttachedStemBlock;
use super::plant::crop::gourds::stem::StemBlock;
use crate::amethyst::{AmethystBlock, AmethystClusterBlock, BuddingAmethystBlock};
use crate::anvil::AnvilBlock;
use crate::banners::BannerBlock;
use crate::barrel::BarrelBlock;
use crate::barrier::BarrierBlock;
use crate::beacon::BeaconBlock;
use crate::bed::BedBlock;
use crate::beehive::BeehiveBlock;
use crate::blast_furnace::BlastFurnaceBlock;
use crate::bonemealable_feature_placer::BonemealableFeaturePlacerBlock;
use crate::brewing_stand::BrewingStandBlock;
use crate::brushable_block::BrushableBlock;
use crate::bubble_column::BubbleColumnBlock;
use crate::cake::CakeBlock;
use crate::campfire::CampfireBlock;
use crate::candle_cakes::CandleCakeBlock;
use crate::candles::CandleBlock;
use crate::carpet::{CarpetBlock, MossCarpetBlock, PaleMossCarpetBlock};
use crate::cartography_table::CartographyTableBlock;
use crate::carved_pumpkin::CarvedPumpkinBlock;
use crate::cauldron::CauldronBlock;
use crate::chain::ChainBlock;
use crate::chests::{ChestBlock, CopperChestBlock, TrappedChestBlock};
use crate::chiseled_bookshelf::ChiseledBookshelfBlock;
use crate::cobweb::CobwebBlock;
use crate::command::CommandBlock;
use crate::composter::ComposterBlock;
use crate::conduit::ConduitBlock;
use crate::coral::coral_block::CoralBlock;
use crate::coral::coral_fan::CoralFanBlock;
use crate::coral::coral_plant::CoralPlantBlock;
use crate::crafting_table::CraftingTableBlock;
use crate::creaking_heart::CreakingHeartBlock;
use crate::decorated_pot::DecoratedPotBlock;
use crate::dirt_path::DirtPathBlock;
use crate::doors::DoorBlock;
use crate::dragon_egg::DragonEggBlock;
use crate::dried_ghast::DriedGhastBlock;
use crate::enchanting_table::EnchantingTableBlock;
use crate::end_gateway::EndGatewayBlock;
use crate::end_portal::EndPortalBlock;
use crate::end_portal_frame::EndPortalFrameBlock;
use crate::end_rod::EndRodBlock;
use crate::ender_chest::EnderChestBlock;
use crate::falling::FallingBlock;
use crate::farmland::FarmlandBlock;
use crate::fence_gates::FenceGateBlock;
use crate::fences::FenceBlock;
use crate::fire::fire::FireBlock;
use crate::fire::soul_fire::SoulFireBlock;
use crate::fletching_table::FletchingTableBlock;
use crate::flower_pots::FlowerPotBlock;
use crate::frogspawn::FrogspawnBlock;
use crate::furnace::FurnaceBlock;
use crate::glass_panes::GlassPaneBlock;
use crate::glazed_terracotta::GlazedTerracottaBlock;
use crate::grass_block::GrassBlock;
use crate::grindstone::GrindstoneBlock;
use crate::hay::HayBlock;
use crate::honey::HoneyBlock;
use crate::hopper::HopperBlock;
use crate::huge_mushroom::HugeMushroomBlock;
use crate::ice::{BrittleIceBlock, FrostedIceBlock, IceBlock};
use crate::infested::InfestedBlock;
use crate::iron_bars::IronBarsBlock;
use crate::jigsaw::JigsawBlock;
use crate::jukebox::JukeboxBlock;
use crate::ladder::LadderBlock;
use crate::lanterns::LanternBlock;
use crate::leaves::LeavesBlock;
use crate::lectern::LecternBlock;
use crate::light::LightBlock;
use crate::logs::LogBlock;
use crate::loom::LoomBlock;
use crate::magma::MagmaBlock;
use crate::mangrove_roots::MangroveRootsBlock;
use crate::mud::MudBlock;
use crate::nether_portal::NetherPortalBlock;
use crate::netherrack::NetherrackBlock;
use crate::note::NoteBlock;
use crate::nylium::NyliumBlock;
use crate::piston::piston::PistonBlock;
use crate::piston::piston_extension::PistonExtensionBlock;
use crate::piston::piston_head::PistonHeadBlock;
use crate::plant::azalea::AzaleaBlock;
use crate::plant::bamboo::BambooBlock;
use crate::plant::bamboo_sapling::BambooSaplingBlock;
use crate::plant::big_dripleaf::BigDripleafBlock;
use crate::plant::big_dripleaf_stem::BigDripleafStemBlock;
use crate::plant::bush::BushBlock;
use crate::plant::cactus::CactusBlock;
use crate::plant::cactus_flower::CactusFlowerBlock;
use crate::plant::cave_vines::CaveVinesBlock;
use crate::plant::chorus_flower::ChorusFlowerBlock;
use crate::plant::chorus_plant::ChorusPlantBlock;
use crate::plant::cocoa::CocoaBlock;
use crate::plant::crop::beetroot::BeetrootBlock;
use crate::plant::crop::carrot::CarrotBlock;
use crate::plant::crop::nether_wart::NetherWartBlock;
use crate::plant::crop::pitcher_crop::PitcherCropBlock;
use crate::plant::crop::potatoes::PotatoBlock;
use crate::plant::crop::sweet_berry_bush::SweetBerryBushBlock;
use crate::plant::crop::torch_flower::TorchFlowerBlock;
use crate::plant::crop::wheat::WheatBlock;
use crate::plant::dry_vegetation::DryVegetationBlock;
use crate::plant::eyeblossom::EyeblossomBlock;
use crate::plant::flower::FlowerBlock;
use crate::plant::flowerbed::FlowerbedBlock;
use crate::plant::fungus::FungusBlock;
use crate::plant::hanging_roots::HangingRootsBlock;
use crate::plant::kelp::KelpBlock;
use crate::plant::leaf_litter::LeafLitterBlock;
use crate::plant::lily_pad::LilyPadBlock;
use crate::plant::mangrove_propagule::MangrovePropaguleBlock;
use crate::plant::mushroom_plant::MushroomPlantBlock;
use crate::plant::nether_sprouts::NetherSproutsBlock;
use crate::plant::pale_hanging_moss::PaleHangingMossBlock;
use crate::plant::roots::RootsBlock;
use crate::plant::sapling::SaplingBlock;
use crate::plant::sea_pickles::SeaPickleBlock;
use crate::plant::seagrass::SeaGrassBlock;
use crate::plant::shelf_mushroom::ShelfMushroomBlock;
use crate::plant::short_plant::ShortPlantBlock;
use crate::plant::small_dripleaf::SmallDripleafBlock;
use crate::plant::spore_blossom::SporeBlossomBlock;
use crate::plant::sugar_cane::SugarCaneBlock;
use crate::plant::tall_plant::TallPlantBlock;
use crate::plant::tall_seagrass::TallSeaGrassBlock;
use crate::plant::twisting_vines::TwistingVinesBlock;
use crate::plant::weeping_vines::WeepingVinesBlock;
use crate::plant::wither_rose::WitherRoseBlock;
use crate::potent_sulfur::PotentSulfurBlock;
use crate::powder_snow::PowderSnowBlock;
use crate::pumpkin::PumpkinBlock;
use crate::redstone::bell::BellBlock;
use crate::redstone::buttons::ButtonBlock;
use crate::redstone::comparator::ComparatorBlock;
use crate::redstone::copper_bulb::CopperBulbBlock;
use crate::redstone::crafter::CrafterBlock;
use crate::redstone::daylight_detector::DaylightDetectorBlock;
use crate::redstone::dispenser::DispenserBlock;
use crate::redstone::dropper::DropperBlock;
use crate::redstone::lever::LeverBlock;
use crate::redstone::lightning_rod::LightningRodBlock;
use crate::redstone::observer::ObserverBlock;
use crate::redstone::pressure_plate::plate::PressurePlateBlock;
use crate::redstone::pressure_plate::weighted::WeightedPressurePlateBlock;
use crate::redstone::rails::detector_rail::DetectorRailBlock;
use crate::redstone::rails::powered_rail::PoweredRailBlock;
use crate::redstone::rails::rail::RailBlock;
use crate::redstone::redstone_block::RedstoneBlock;
use crate::redstone::redstone_lamp::RedstoneLamp;
use crate::redstone::redstone_ore::RedstoneOreBlock;
use crate::redstone::redstone_torch::RedstoneTorchBlock;
use crate::redstone::redstone_wire::RedstoneWireBlock;
use crate::redstone::repeater::RepeaterBlock;
use crate::redstone::sculk_sensor::SculkSensorBlock;
use crate::redstone::target_block::TargetBlock;
use crate::redstone::tripwire::TripwireBlock;
use crate::redstone::tripwire_hook::TripwireHookBlock;
use crate::respawn_anchor::RespawnAnchorBlock;
use crate::rooted_dirt::RootedDirtBlock;
use crate::scaffolding::ScaffoldingBlock;
use crate::sculk::sculk_catalyst::SculkCatalystBlock;
use crate::sculk::sculk_shrieker::SculkShriekerBlock;
use crate::sculk::sculk_vein::MultifaceBlock;
use crate::shelf::ShelfBlock;
use crate::shulker_box::ShulkerBoxBlock;
use crate::signs::SignBlock;
use crate::skull_block::SkullBlock;
use crate::slabs::SlabBlock;
use crate::slime::SlimeBlock;
use crate::smithing_table::SmithingTableBlock;
use crate::smoker::SmokerBlock;
use crate::sniffer_egg::SnifferEggBlock;
use crate::snow::LayeredSnowBlock;
use crate::soul_sand::SoulSandBlock;
use crate::spawner::SpawnerBlock;
use crate::speleothem::SpeleothemBlock;
use crate::sponge::{SpongeBlock, WetSpongeBlock};
use crate::spreading_snowy_block::{MyceliumBlock, PodzolBlock};
use crate::stairs::StairBlock;
use crate::stonecutter::StonecutterBlock;
use crate::straw_bed::StrawBedBlock;
use crate::structure_block::StructureBlock;
use crate::structure_void::StructureVoidBlock;
use crate::test_block::{TestBlock, TestInstanceBlock};
use crate::tinted_glass::TintedGlassBlock;
use crate::tnt::TNTBlock;
use crate::torches::TorchBlock;
use crate::trapdoor::TrapDoorBlock;
use crate::trial_spawner::TrialSpawnerBlock;
use crate::turtle_egg::TurtleEggBlock;
use crate::vault::VaultBlock;
use crate::vine::VineBlock;
use crate::walls::WallBlock;
use crate::weathering_copper::{
    CopperGolemStatueBlock, WeatheringCopperBlock, WeatheringCopperGrateBlock,
};
use crate::wither_skull::WitherSkeletonSkullBlock;
use puffkin_core::block::fluid::lava::FlowingLava;
use puffkin_core::block::fluid::water::FlowingWater;
use puffkin_core::block::registry::BlockRegistry;
use std::sync::Arc;

#[must_use]
#[expect(clippy::too_many_lines)]
pub fn default_registry() -> Arc<BlockRegistry> {
    let mut manager = BlockRegistry::default();

    // Blocks
    manager.register(AnvilBlock);
    manager.register(BeaconBlock);
    manager.register(BedBlock);
    manager.register(StrawBedBlock);
    manager.register(SaplingBlock);
    manager.register_override(MangrovePropaguleBlock);
    manager.register(CactusBlock);
    manager.register(ChorusFlowerBlock);
    manager.register(ChorusPlantBlock);
    manager.register(CocoaBlock);
    manager.register(CarpetBlock);
    manager.register(CarvedPumpkinBlock);
    manager.register(WitherSkeletonSkullBlock);
    manager.register(CampfireBlock);
    manager.register(MossCarpetBlock);
    manager.register(PaleMossCarpetBlock);
    manager.register(ChestBlock);
    manager.register_override(TrappedChestBlock);
    manager.register(CopperChestBlock);
    manager.register(EnderChestBlock);
    manager.register(CraftingTableBlock);
    manager.register(EnchantingTableBlock);
    manager.register(DirtPathBlock);
    manager.register(DoorBlock);
    manager.register(FarmlandBlock);
    manager.register(FenceGateBlock);
    manager.register(FenceBlock);
    manager.register(FlowerPotBlock);
    manager.register(FurnaceBlock);
    manager.register(BrewingStandBlock);
    manager.register(BlastFurnaceBlock);
    manager.register(SmokerBlock);
    manager.register(GlassPaneBlock);
    manager.register(GlazedTerracottaBlock);
    manager.register(HayBlock);
    manager.register(HugeMushroomBlock);
    manager.register(GrindstoneBlock);
    manager.register(IceBlock);
    manager.register(FrostedIceBlock);
    manager.register(BrittleIceBlock);
    manager.register(IronBarsBlock);
    manager.register(InfestedBlock);
    manager.register(JukeboxBlock);
    manager.register(LogBlock);
    manager.register(LeavesBlock);
    manager.register(BambooBlock);
    manager.register(BambooSaplingBlock);
    manager.register(BannerBlock);
    manager.register(SignBlock);
    manager.register(SlabBlock);
    manager.register(SlimeBlock);
    manager.register(HoneyBlock);
    manager.register(MudBlock);
    manager.register(SoulSandBlock);
    manager.register(ScaffoldingBlock);
    manager.register(LightBlock);
    manager.register(StructureVoidBlock);
    manager.register(TintedGlassBlock);
    manager.register(StairBlock);
    manager.register(StonecutterBlock);
    manager.register(LoomBlock);
    manager.register(CartographyTableBlock);
    manager.register(SmithingTableBlock);
    manager.register(FletchingTableBlock);
    manager.register(StructureBlock);
    manager.register(TestBlock);
    manager.register(TestInstanceBlock);
    manager.register(ShortPlantBlock);
    manager.register(DryVegetationBlock);
    manager.register(LilyPadBlock);
    manager.register(SugarCaneBlock);
    manager.register(VineBlock);
    manager.register(TNTBlock);
    manager.register(TrialSpawnerBlock);
    manager.register(VaultBlock);
    manager.register(DecoratedPotBlock);
    manager.register(CreakingHeartBlock);
    manager.register(DriedGhastBlock);
    manager.register(FrogspawnBlock);
    manager.register(SnifferEggBlock);
    manager.register(TurtleEggBlock);
    manager.register(BrushableBlock);
    manager.register(BushBlock);
    manager.register(FlowerBlock);
    manager.register_override(EyeblossomBlock);
    manager.register(PotatoBlock);
    manager.register(BeetrootBlock);
    manager.register(TorchFlowerBlock);
    manager.register(PitcherCropBlock);
    manager.register(CaveVinesBlock);
    manager.register_override(AzaleaBlock);
    manager.register(HangingRootsBlock);
    manager.register(PaleHangingMossBlock);
    manager.register(CarrotBlock);
    manager.register(SweetBerryBushBlock);
    manager.register(SeaGrassBlock);
    manager.register(TallSeaGrassBlock);
    manager.register(KelpBlock);
    manager.register(NetherWartBlock);
    manager.register(WheatBlock);
    manager.register(TorchBlock);
    manager.register(TrapDoorBlock);
    manager.register(MushroomPlantBlock);
    manager.register(ShelfMushroomBlock);
    manager.register(FlowerbedBlock);
    manager.register(LeafLitterBlock);
    manager.register(WallBlock);
    manager.register(RootsBlock);
    manager.register(NetherPortalBlock);
    manager.register(TallPlantBlock);
    manager.register(NoteBlock);
    manager.register(PotentSulfurBlock);
    manager.register(PowderSnowBlock);
    manager.register(SpongeBlock);
    manager.register(PumpkinBlock);
    manager.register(WetSpongeBlock);

    // Weathering copper blocks
    manager.register(CopperGolemStatueBlock);
    manager.register(WeatheringCopperBlock);
    manager.register(WeatheringCopperGrateBlock);
    manager.register(CommandBlock);
    manager.register(JigsawBlock);
    manager.register(ComposterBlock);
    manager.register(CauldronBlock);
    manager.register(BeehiveBlock);
    manager.register(PressurePlateBlock);
    manager.register(WeightedPressurePlateBlock);
    manager.register(EndGatewayBlock);
    manager.register(EndPortalBlock);
    manager.register(SpawnerBlock);
    manager.register(EndPortalFrameBlock);
    manager.register(RespawnAnchorBlock);
    manager.register(CandleBlock);
    manager.register(SeaPickleBlock);
    manager.register(CakeBlock);
    manager.register(CandleCakeBlock);
    manager.register(SkullBlock);
    manager.register(ChiseledBookshelfBlock);
    manager.register(ShelfBlock);
    manager.register(LecternBlock);
    manager.register(DragonEggBlock);
    manager.register(StemBlock);
    manager.register(AttachedStemBlock);
    manager.register(ChainBlock);
    manager.register(LanternBlock);
    manager.register(EndRodBlock);
    manager.register(BarrierBlock);
    manager.register(MangroveRootsBlock);
    manager.register(LayeredSnowBlock);
    manager.register(CobwebBlock);
    manager.register_override(WitherRoseBlock);
    manager.register(FungusBlock);
    manager.register(NetherSproutsBlock);
    manager.register(SporeBlossomBlock);
    manager.register(ConduitBlock);
    manager.register(SpeleothemBlock);
    manager.register(TwistingVinesBlock);
    manager.register(WeepingVinesBlock);
    manager.register(CactusFlowerBlock);
    manager.register(SmallDripleafBlock);
    manager.register(BigDripleafStemBlock);
    manager.register(BigDripleafBlock);
    manager.register(CoralFanBlock);
    manager.register(CoralPlantBlock);
    manager.register(CoralBlock);
    manager.register(AmethystBlock);
    manager.register(AmethystClusterBlock);
    manager.register(BuddingAmethystBlock);
    manager.register(GrassBlock);
    manager.register(BonemealableFeaturePlacerBlock);
    manager.register(MyceliumBlock);
    manager.register(PodzolBlock);
    manager.register(RootedDirtBlock);
    manager.register(NyliumBlock);
    manager.register(BubbleColumnBlock);
    manager.register(NetherrackBlock);

    manager.register(FallingBlock);

    // Fire
    manager.register(SoulFireBlock);
    manager.register(FireBlock);
    manager.register(MagmaBlock);

    // Redstone
    manager.register(ButtonBlock);
    manager.register(BellBlock);
    manager.register(LeverBlock);
    manager.register(LightningRodBlock);
    manager.register(SculkSensorBlock);
    manager.register(MultifaceBlock);
    manager.register(SculkCatalystBlock);
    manager.register(SculkShriekerBlock);
    manager.register(ObserverBlock);
    manager.register(TripwireBlock);
    manager.register(TripwireHookBlock);

    // Piston
    manager.register(PistonBlock);
    manager.register(PistonExtensionBlock);
    manager.register(PistonHeadBlock);

    manager.register(RedstoneBlock);
    manager.register(RedstoneLamp);
    manager.register(RedstoneOreBlock);
    manager.register(CopperBulbBlock);
    manager.register(RedstoneTorchBlock);
    manager.register(RedstoneWireBlock);
    manager.register(RepeaterBlock);
    manager.register(ComparatorBlock);
    manager.register(CrafterBlock);
    manager.register(TargetBlock);
    manager.register(BarrelBlock);
    manager.register(HopperBlock);
    manager.register(ShulkerBoxBlock);
    manager.register(DropperBlock);
    manager.register(DispenserBlock);
    manager.register(LadderBlock);
    manager.register(DaylightDetectorBlock);

    // Rails
    manager.register(RailBlock);
    manager.register(DetectorRailBlock);
    manager.register(PoweredRailBlock);

    // Fluids
    manager.register_fluid(FlowingWater);
    manager.register_fluid(FlowingLava);
    Arc::new(manager)
}

#[cfg(test)]
mod tests {
    use puffkin_data::tag::{self, Taggable};
    use puffkin_data::{Block, BlockId};

    fn all_blocks() -> impl Iterator<Item = &'static Block> {
        (0..BlockId::COUNT)
            .filter_map(BlockId::new)
            .map(BlockId::to_block)
    }

    /// The registry itself asserts both in debug builds.
    #[test]
    fn registrations_are_unique_and_overrides_replace_something() {
        let _registry = super::default_registry();
    }

    /// Vanilla uses one class per family (copper variants extend it), so every member
    /// must resolve to the family behaviour.
    #[test]
    fn block_families_resolve_to_their_vanilla_behaviour() {
        let registry = super::default_registry();
        let families: [(&tag::Tag, &str); 5] = [
            (&tag::Block::MINECRAFT_DOORS, "DoorBlock"),
            (&tag::Block::MINECRAFT_TRAPDOORS, "TrapDoorBlock"),
            (&tag::Block::MINECRAFT_STAIRS, "StairBlock"),
            (&tag::Block::MINECRAFT_SLABS, "SlabBlock"),
            (&tag::Block::MINECRAFT_CHAINS, "ChainBlock"),
        ];
        let mut mismatches = Vec::new();
        for (family, expected) in families {
            for block in all_blocks().filter(|block| block.has_tag(family)) {
                let actual = registry.behaviour_name(block.id);
                if actual != Some(expected) {
                    mismatches.push(format!("{}: {actual:?}, expected {expected}", block.name));
                }
            }
        }
        assert!(mismatches.is_empty(), "{mismatches:#?}");
    }

    /// Vanilla `BrushableBlock`, `CopperChestBlock`, `CopperGolemStatueBlock` and
    /// `TrappedChestBlock` are their own classes, not the falling or chest family.
    #[test]
    fn special_blocks_are_not_shadowed_by_broader_families() {
        let registry = super::default_registry();
        let mut expected: Vec<(&Block, &str)> = vec![
            (&Block::SUSPICIOUS_SAND, "BrushableBlock"),
            (&Block::SUSPICIOUS_GRAVEL, "BrushableBlock"),
            (&Block::TRAPPED_CHEST, "TrappedChestBlock"),
            (&Block::CHEST, "ChestBlock"),
        ];
        for block in all_blocks() {
            if block.has_tag(&tag::Block::MINECRAFT_COPPER_CHESTS) {
                expected.push((block, "CopperChestBlock"));
            }
            if block.has_tag(&tag::Block::MINECRAFT_COPPER_GOLEM_STATUES) {
                expected.push((block, "CopperGolemStatueBlock"));
            }
        }
        for (block, behaviour) in expected {
            assert_eq!(
                registry.behaviour_name(block.id),
                Some(behaviour),
                "{} resolves to the wrong behaviour",
                block.name
            );
        }
    }

    /// Vanilla `shouldChangedStateKeepBlockEntity` is only true within `#copper_chests`
    /// and within `#copper_golem_statues`.
    #[test]
    fn only_copper_chests_and_statues_keep_block_entities_across_block_changes() {
        let registry = super::default_registry();
        let with_entity: Vec<&Block> = all_blocks().filter(|b| b.has_block_entity()).collect();
        let mut mismatches = Vec::new();
        for new in &with_entity {
            let behaviour = registry.get_puffkin_block(new.id);
            for old in &with_entity {
                if new.id == old.id {
                    continue;
                }
                let both_in =
                    |family: &'static tag::Tag| new.has_tag(family) && old.has_tag(family);
                let expected = both_in(&tag::Block::MINECRAFT_COPPER_CHESTS)
                    || both_in(&tag::Block::MINECRAFT_COPPER_GOLEM_STATUES);
                let actual =
                    behaviour.is_some_and(|b| b.should_changed_state_keep_block_entity(old));
                if actual != expected {
                    mismatches.push(format!("{} -> {}: {actual}", old.name, new.name));
                }
            }
        }
        assert!(mismatches.is_empty(), "{mismatches:#?}");
    }
}
