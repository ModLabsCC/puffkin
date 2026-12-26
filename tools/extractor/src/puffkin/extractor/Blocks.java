package puffkin.extractor;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.mojang.serialization.JsonOps;
import it.unimi.dsi.fastutil.objects.Object2IntMap;
import java.util.HashMap;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Optional;
import java.util.Set;
import java.util.function.BiFunction;
import java.util.function.Predicate;
import java.util.stream.Collectors;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.Holder;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.sounds.SoundEvent;
import net.minecraft.util.valueproviders.IntProvider;
import net.minecraft.util.valueproviders.IntProviders;
import net.minecraft.world.entity.EntityType;
import net.minecraft.world.entity.EntityTypes;
import net.minecraft.world.level.EmptyBlockGetter;
import net.minecraft.world.level.block.BasePressurePlateBlock;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.ButtonBlock;
import net.minecraft.world.level.block.DoorBlock;
import net.minecraft.world.level.block.DropExperienceBlock;
import net.minecraft.world.level.block.DropExperienceEntityBlock;
import net.minecraft.world.level.block.FenceGateBlock;
import net.minecraft.world.level.block.FireBlock;
import net.minecraft.world.level.block.FlowerPotBlock;
import net.minecraft.world.level.block.InfestedBlock;
import net.minecraft.world.level.block.SignBlock;
import net.minecraft.world.level.block.SupportType;
import net.minecraft.world.level.block.TrapDoorBlock;
import net.minecraft.world.level.block.entity.BlockEntityType;
import net.minecraft.world.level.block.sounds.BlockSoundSet;
import net.minecraft.world.level.block.state.BlockBehaviour;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.BlockSetType;
import net.minecraft.world.level.block.state.properties.BlockStateProperties;
import net.minecraft.world.level.block.state.properties.BooleanProperty;
import net.minecraft.world.level.block.state.properties.IntegerProperty;
import net.minecraft.world.level.block.state.properties.Property;
import net.minecraft.world.level.block.state.properties.WoodType;
import net.minecraft.world.level.dimension.BuiltinDimensionTypes;
import net.minecraft.world.level.material.FlowingFluid;
import net.minecraft.world.level.material.Fluid;
import net.minecraft.world.level.material.FluidState;
import net.minecraft.world.level.material.MapColor;
import net.minecraft.world.phys.AABB;
import net.minecraft.world.phys.shapes.CollisionContext;
import net.minecraft.world.phys.shapes.VoxelShape;

/** Blocks with their states, properties and shapes, and the fluids. */
final class Blocks {
    // The names and values are those of BlockStateFlags in puffkin-data
    private static final int IS_AIR = 1;
    private static final int BURNABLE = 1 << 1;
    private static final int TOOL_REQUIRED = 1 << 2;
    private static final int SIDED_TRANSPARENCY = 1 << 3;
    private static final int REPLACEABLE = 1 << 4;
    private static final int IS_LIQUID = 1 << 5;
    private static final int IS_SOLID = 1 << 6;
    private static final int IS_FULL_CUBE = 1 << 7;
    private static final int IS_SOLID_BLOCK = 1 << 8;
    private static final int HAS_RANDOM_TICKS = 1 << 9;
    private static final int IS_SOLID_RENDER = 1 << 10;
    private static final int CAN_OCCLUDE = 1 << 11;
    private static final int HAS_ANALOG_OUTPUT_SIGNAL = 1 << 12;
    private static final int USE_SHAPE_FOR_LIGHT_OCCLUSION = 1 << 13;
    // 1 << 14 is set by puffkin-codegen
    private static final int IS_LIQUID_BLOCK = 1 << 15;

    private static final EmptyBlockGetter LEVEL = EmptyBlockGetter.INSTANCE;
    // Puffkin adds the shape offset relative to the one at this position, see shape_offset_delta in puffkin-data
    private static final BlockPos POS = BlockPos.ZERO;

    private final RegistryAccess registries;
    private final Map<Property<?>, Integer> propertyKeys = new IdentityHashMap<>();
    private final Map<BlockSetType, String> setTypes = names(BlockSetType.class);
    private final Map<WoodType, String> woodTypes = names(WoodType.class);
    private final Map<AABB, Integer> shapeIds = new HashMap<>();
    private final JsonArray shapes = new JsonArray();
    private final Map<EntityPredicate, String> spawnPredicates = Map.of(
        new EntityPredicate(type -> false), "never",
        new EntityPredicate(type -> true), "always",
        new EntityPredicate(type -> type == EntityTypes.OCELOT || type == EntityTypes.PARROT), "ocelot_or_parrot",
        new EntityPredicate(type -> type == EntityTypes.POLAR_BEAR), "polar_bear",
        new EntityPredicate(EntityType::fireImmune), "fire_immune");

    /** The entity types a predicate accepts. */
    private record EntityPredicate(Set<EntityType<?>> accepted) {
        EntityPredicate(Predicate<EntityType<?>> predicate) {
            this(BuiltInRegistries.ENTITY_TYPE.stream().filter(predicate).collect(Collectors.toSet()));
        }
    }

    private Blocks(RegistryAccess registries) {
        this.registries = registries;
    }

    static void extract(RegistryAccess registries, Map<String, JsonElement> files) {
        Blocks blocks = new Blocks(registries);
        files.put("properties.json", blocks.properties());
        files.put("block_set_types.json", blocks.blockSetTypes());
        files.put("wood_types.json", blocks.woodTypes());
        files.put("blocks.json", blocks.blocks());
        files.put("fluids.json", blocks.fluids());
        files.put("map_colors.json", mapColors());
        files.put("flower_pot_transformations.json", flowerPots());
        files.put("infested_blocks.json", infestedBlocks());
    }

    private static <T> Map<T, String> names(Class<T> owner) {
        Map<T, String> names = new IdentityHashMap<>();
        Reflect.constants(owner, owner).forEach((name, value) -> names.put(value, name.toLowerCase(Locale.ROOT)));
        return names;
    }

    private static String sound(SoundEvent sound) {
        return sound.location().getPath();
    }

    private JsonArray properties() {
        JsonArray json = new JsonArray();
        Reflect.constants(BlockStateProperties.class, Property.class).forEach((field, property) -> {
            String name = field.toLowerCase(Locale.ROOT);
            // Only links blocks.json to this file. Property.hashCode() differs from run to run.
            int key = name.hashCode();
            if (propertyKeys.containsValue(key)) {
                throw new IllegalStateException("Two properties have the key of " + name);
            }
            propertyKeys.put(property, key);

            JsonObject entry = new JsonObject();
            entry.addProperty("hash_key", key);
            entry.addProperty("enum_name", name);
            entry.addProperty("serialized_name", property.getName());
            List<?> values = property.getPossibleValues();
            if (property instanceof BooleanProperty) {
                entry.addProperty("type", "boolean");
            } else if (property instanceof IntegerProperty) {
                entry.addProperty("type", "int");
                entry.addProperty("min", (Integer) values.getFirst());
                entry.addProperty("max", (Integer) values.getLast());
            } else {
                entry.addProperty("type", "enum");
                entry.add("values", valueNames(property));
            }
            json.add(entry);
        });
        return json;
    }

    private static <T extends Comparable<T>> JsonArray valueNames(Property<T> property) {
        JsonArray names = new JsonArray();
        property.getPossibleValues().forEach(value -> names.add(property.getName(value)));
        return names;
    }

    private JsonArray blockSetTypes() {
        JsonArray json = new JsonArray();
        for (BlockSetType type : Reflect.constants(BlockSetType.class, BlockSetType.class).values()) {
            JsonObject entry = new JsonObject();
            entry.addProperty("name", setTypes.get(type));
            entry.addProperty("can_open_by_hand", type.canOpenByHand());
            entry.addProperty("can_open_by_wind_charge", type.canOpenByWindCharge());
            entry.addProperty("can_button_be_activated_by_arrows", type.canButtonBeActivatedByArrows());
            entry.addProperty("pressure_plate_sensitivity", type.pressurePlateSensitivity().name().toLowerCase(Locale.ROOT));
            entry.addProperty("sound_type", type.blockSoundSet().identifier().toString());
            entry.addProperty("door_close", sound(type.doorClose()));
            entry.addProperty("door_open", sound(type.doorOpen()));
            entry.addProperty("trapdoor_close", sound(type.trapdoorClose()));
            entry.addProperty("trapdoor_open", sound(type.trapdoorOpen()));
            entry.addProperty("pressure_plate_click_off", sound(type.pressurePlateClickOff()));
            entry.addProperty("pressure_plate_click_on", sound(type.pressurePlateClickOn()));
            entry.addProperty("button_click_off", sound(type.buttonClickOff()));
            entry.addProperty("button_click_on", sound(type.buttonClickOn()));
            json.add(entry);
        }
        return json;
    }

    private JsonArray woodTypes() {
        JsonArray json = new JsonArray();
        for (WoodType type : Reflect.constants(WoodType.class, WoodType.class).values()) {
            JsonObject entry = new JsonObject();
            entry.addProperty("name", type.name());
            entry.addProperty("set_type", setTypes.get(type.setType()));
            entry.addProperty("sound_type", type.blockSoundSet().identifier().toString());
            entry.addProperty("hanging_sign_sound_type", type.hangingSignSoundSet().identifier().toString());
            entry.addProperty("fence_gate_close", sound(type.fenceGateClose()));
            entry.addProperty("fence_gate_open", sound(type.fenceGateOpen()));
            json.add(entry);
        }
        return json;
    }

    private JsonObject blocks() {
        JsonArray soundTypes = new JsonArray();
        var soundSets = registries.lookupOrThrow(Registries.BLOCK_SOUND_SET);
        soundSets.listElements().forEach(entry -> {
            BlockSoundSet sounds = entry.value();
            JsonObject type = new JsonObject();
            type.addProperty("name", entry.key().identifier().toString());
            type.addProperty("volume", sounds.volume());
            type.addProperty("pitch", sounds.pitch());
            sound(type, "break_sound", sounds.breakSound());
            sound(type, "step_sound", sounds.stepSound());
            sound(type, "place_sound", sounds.placeSound());
            sound(type, "hit_sound", sounds.hitSound());
            sound(type, "fall_sound", sounds.fallSound());
            soundTypes.add(type);
        });

        JsonArray blocks = new JsonArray();
        BuiltInRegistries.BLOCK.forEach(block -> blocks.add(block(block)));

        JsonObject json = new JsonObject();
        json.add("block_entity_types", Protocol.names(BuiltInRegistries.BLOCK_ENTITY_TYPE));
        json.add("shapes", shapes);
        json.add("sound_types", soundTypes);
        json.add("blocks", blocks);
        return json;
    }

    private static void sound(JsonObject json, String name, Optional<Holder<SoundEvent>> sound) {
        sound.ifPresent(event -> json.addProperty(name, sound(event.value())));
    }

    private JsonObject block(Block block) {
        BlockState defaultState = block.defaultBlockState();
        JsonObject json = new JsonObject();
        json.addProperty("id", BuiltInRegistries.BLOCK.getId(block));
        json.addProperty("name", BuiltInRegistries.BLOCK.getKey(block).getPath());
        json.addProperty("translation_key", block.getDescriptionId());
        json.addProperty("slipperiness", block.getFriction());
        json.addProperty("velocity_multiplier", block.getSpeedFactor());
        json.addProperty("jump_velocity_multiplier", block.getJumpFactor());
        json.addProperty("bounce_restitution", block.getBounceRestitution());
        json.addProperty("fall_distance_reduction", block.getFallDistanceReduction());
        json.addProperty("hardness", block.defaultDestroyTime());
        json.addProperty("blast_resistance", block.getExplosionResistance());
        json.addProperty("map_color", block.defaultMapColor().id);
        json.addProperty("item_id", BuiltInRegistries.ITEM.getId(block.asItem()));
        block.getLootTable().ifPresent(table -> json.addProperty("loot_table", table.identifier().toString()));
        if (defaultState.hasOffsetFunction()) {
            json.add("shape_offset", shapeOffset(defaultState));
        }
        FireBlock fire = (FireBlock) net.minecraft.world.level.block.Blocks.FIRE;
        Object2IntMap<Block> igniteOdds = Reflect.get(FireBlock.class, "igniteOdds", fire);
        Object2IntMap<Block> burnOdds = Reflect.get(FireBlock.class, "burnOdds", fire);
        if (igniteOdds.containsKey(block)) {
            JsonObject flammable = new JsonObject();
            flammable.addProperty("spread_chance", igniteOdds.getInt(block));
            flammable.addProperty("burn_chance", burnOdds.getInt(block));
            json.add("flammable", flammable);
        }
        experience(block).ifPresent(range -> {
            JsonObject experience = new JsonObject();
            experience.add("experience", IntProviders.CODEC.encodeStart(JsonOps.INSTANCE, range).getOrThrow());
            json.add("experience", experience);
        });
        spawnFloorPredicate(block).ifPresent(name -> json.addProperty("spawn_floor_predicate", name));
        suffocationPredicate(block).ifPresent(name -> json.addProperty("suffocation_predicate", name));
        setType(block).ifPresent(type -> json.addProperty("block_set_type", setTypes.get(type)));
        woodType(block).ifPresent(type -> json.addProperty("wood_type", woodTypes.get(type)));

        JsonArray properties = new JsonArray();
        block.getStateDefinition().getProperties().forEach(property -> properties.add(propertyKeys.get(property)));
        json.add("properties", properties);
        json.addProperty("default_state_id", Block.getId(defaultState));
        json.addProperty("block_flags", blockFlags(block));
        json.addProperty("instrument", defaultState.instrument().getSerializedName());
        json.addProperty("piston_behavior", defaultState.getPistonPushReaction().name());
        Optional<Integer> soundType = soundType(defaultState);
        soundType.ifPresent(type -> json.addProperty("sound_type", type));
        for (BlockEntityType<?> type : BuiltInRegistries.BLOCK_ENTITY_TYPE) {
            if (type.isValid(defaultState)) {
                json.addProperty("block_entity_type", BuiltInRegistries.BLOCK_ENTITY_TYPE.getId(type));
            }
        }

        JsonArray states = new JsonArray();
        for (BlockState state : block.getStateDefinition().getPossibleStates()) {
            JsonObject entry = state(state);
            Optional<Integer> stateSoundType = soundType(state);
            if (!stateSoundType.equals(soundType)) {
                entry.addProperty("sound_type", stateSoundType.orElseThrow());
            }
            states.add(entry);
        }
        json.add("states", states);
        return json;
    }

    private Optional<Integer> soundType(BlockState state) {
        var soundSets = registries.lookupOrThrow(Registries.BLOCK_SOUND_SET);
        return state.getSounds().map(key -> soundSets.getId(soundSets.getOrThrow(key).value()));
    }

    private static JsonObject shapeOffset(BlockState state) {
        boolean vertical = BlockPos.betweenClosedStream(0, 0, 0, 15, 0, 0).anyMatch(pos -> state.getOffset(pos).y != 0);
        JsonObject json = new JsonObject();
        json.addProperty("type", vertical ? "xyz" : "xz");
        json.addProperty("max_horizontal", maxOffset(state.getBlock(), "getMaxHorizontalOffset"));
        json.addProperty("max_vertical", maxOffset(state.getBlock(), "getMaxVerticalOffset"));
        return json;
    }

    private static float maxOffset(Block block, String getter) {
        return (Float) Reflect.call(BlockBehaviour.class, getter, block);
    }

    private static Optional<IntProvider> experience(Block block) {
        return switch (block) {
            case DropExperienceBlock ore -> Optional.of(Reflect.get(DropExperienceBlock.class, "xpRange", ore));
            case DropExperienceEntityBlock sculk -> Optional.of(Reflect.get(DropExperienceEntityBlock.class, "xpRange", sculk));
            default -> Optional.empty();
        };
    }

    private static Optional<BlockSetType> setType(Block block) {
        return switch (block) {
            case DoorBlock door -> Optional.of(door.type());
            case TrapDoorBlock trapdoor -> Optional.of(Reflect.get(TrapDoorBlock.class, "type", trapdoor));
            case ButtonBlock button -> Optional.of(Reflect.get(ButtonBlock.class, "type", button));
            case BasePressurePlateBlock plate -> Optional.of(Reflect.get(BasePressurePlateBlock.class, "type", plate));
            default -> Optional.empty();
        };
    }

    private static Optional<WoodType> woodType(Block block) {
        return switch (block) {
            case SignBlock sign -> Optional.of(sign.type());
            case FenceGateBlock gate -> Optional.of(Reflect.get(FenceGateBlock.class, "type", gate));
            default -> Optional.empty();
        };
    }

    private Optional<String> spawnFloorPredicate(Block block) {
        return ownPredicate(block, "isValidSpawn",
            (BlockBehaviour.StateArgumentPredicate<EntityType<?>> predicate, BlockState state) ->
                new EntityPredicate(type -> predicate.test(state, LEVEL, POS, type)),
            spawnPredicates);
    }

    private static Optional<String> suffocationPredicate(Block block) {
        return ownPredicate(block, "isSuffocating",
            (BlockBehaviour.StatePredicate predicate, BlockState state) -> predicate.test(state, LEVEL, POS),
            Map.of(true, "always", false, "never"));
    }

    /** Names a block's own predicate, unless the default one gives the same results for all of its states. */
    private static <P, R> Optional<String> ownPredicate(
            Block block, String field, BiFunction<P, BlockState, R> test, Map<R, String> names) {
        P own = Reflect.get(BlockBehaviour.Properties.class, field, block.properties());
        P standard = Reflect.get(BlockBehaviour.Properties.class, field, BlockBehaviour.Properties.of());
        List<BlockState> states = block.getStateDefinition().getPossibleStates();
        if (own.getClass() == standard.getClass()
                || states.stream().allMatch(state -> test.apply(own, state).equals(test.apply(standard, state)))) {
            return Optional.empty();
        }
        Set<R> results = states.stream().map(state -> test.apply(own, state)).collect(Collectors.toSet());
        String name = results.size() == 1 ? names.get(results.iterator().next()) : null;
        if (name == null) {
            throw new IllegalStateException("No name for " + field + " of " + block);
        }
        return Optional.of(name);
    }

    private static int blockFlags(Block block) {
        BlockState state = block.defaultBlockState();
        return flag(state.isAir(), IS_AIR)
            | flag(state.ignitedByLava(), BURNABLE)
            | flag(state.requiresCorrectToolForDrops(), TOOL_REQUIRED)
            | flag(state.canBeReplaced(), REPLACEABLE)
            | flag(state.isSolid(), IS_SOLID)
            | flag(state.canOcclude(), CAN_OCCLUDE)
            | flag(state.hasAnalogOutputSignal(), HAS_ANALOG_OUTPUT_SIGNAL)
            | flag(state.liquid(), IS_LIQUID_BLOCK);
    }

    private JsonObject state(BlockState state) {
        int stateFlags = flag(state.propagatesSkylightDown(), SIDED_TRANSPARENCY)
            | flag(!state.getFluidState().isEmpty(), IS_LIQUID)
            | flag(state.isCollisionShapeFullBlock(LEVEL, POS), IS_FULL_CUBE)
            | flag(state.isRedstoneConductor(LEVEL, POS), IS_SOLID_BLOCK)
            | flag(state.isRandomlyTicking(), HAS_RANDOM_TICKS)
            | flag(state.isSolidRender(), IS_SOLID_RENDER)
            | flag(state.useShapeForLightOcclusion(), USE_SHAPE_FOR_LIGHT_OCCLUSION);
        int sideFlags = flag(state.isFaceSturdy(LEVEL, POS, Direction.DOWN, SupportType.CENTER), 1 << 6)
            | flag(state.isFaceSturdy(LEVEL, POS, Direction.UP, SupportType.CENTER), 1 << 7);
        int occlusionFlags = 0;
        for (Direction side : Direction.values()) {
            int bit = 1 << side.get3DDataValue();
            sideFlags |= flag(state.isFaceSturdy(LEVEL, POS, side), bit);
            occlusionFlags |= flag(Block.isShapeFullBlock(state.getFaceOcclusionShape(side)), bit);
        }

        JsonObject json = new JsonObject();
        json.addProperty("id", Block.getId(state));
        json.addProperty("state_flags", stateFlags);
        json.addProperty("side_flags", sideFlags);
        json.addProperty("face_occlusion_flags", occlusionFlags);
        json.addProperty("luminance", state.getLightEmission());
        json.addProperty("opacity", state.getLightDampening());
        json.add("collision_shapes", shape(state.getCollisionShape(LEVEL, POS)));
        json.add("outline_shapes", shape(state.getShape(LEVEL, POS)));
        json.add("support_shapes", shape(state.getBlockSupportShape(LEVEL, POS)));
        json.add("occlusion_shapes", shape(state.getOcclusionShape()));
        json.add("interaction_shapes", shape(state.getInteractionShape(LEVEL, POS)));
        json.add("visual_shapes", shape(state.getVisualShape(LEVEL, POS, CollisionContext.empty())));
        return json;
    }

    private static int flag(boolean set, int flag) {
        return set ? flag : 0;
    }

    /** Puts the boxes of a shape in the list of shapes and returns their indexes. */
    private JsonArray shape(VoxelShape shape) {
        JsonArray json = new JsonArray();
        for (AABB box : shape.toAabbs()) {
            json.add(shapeIds.computeIfAbsent(box, key -> {
                JsonObject entry = new JsonObject();
                entry.add("min", vector(box.minX, box.minY, box.minZ));
                entry.add("max", vector(box.maxX, box.maxY, box.maxZ));
                shapes.add(entry);
                return shapes.size() - 1;
            }));
        }
        return json;
    }

    static JsonArray vector(double x, double y, double z) {
        JsonArray json = new JsonArray();
        json.add(x);
        json.add(y);
        json.add(z);
        return json;
    }

    private JsonArray fluids() {
        StubLevel overworld = new StubLevel(registries, BuiltinDimensionTypes.OVERWORLD);
        StubLevel nether = new StubLevel(registries, BuiltinDimensionTypes.NETHER);
        JsonArray json = new JsonArray();
        for (Fluid fluid : BuiltInRegistries.FLUID) {
            List<FluidState> possible = fluid.getStateDefinition().getPossibleStates();
            JsonArray properties = new JsonArray();
            for (Property<?> property : fluid.getStateDefinition().getProperties()) {
                JsonObject entry = new JsonObject();
                entry.addProperty("name", property.getName());
                entry.add("values", valueNames(property));
                properties.add(entry);
            }
            JsonArray states = new JsonArray();
            for (FluidState state : possible) {
                JsonObject entry = new JsonObject();
                entry.addProperty("height", state.getOwnHeight());
                entry.addProperty("level", state.getAmount());
                entry.addProperty("is_empty", state.isEmpty());
                entry.addProperty("blast_resistance", state.getExplosionResistance());
                entry.addProperty("block_state_id", Block.getId(state.createLegacyBlock()));
                entry.addProperty("is_still", state.isSource());
                states.add(entry);
            }
            JsonObject entry = new JsonObject();
            entry.addProperty("id", BuiltInRegistries.FLUID.getId(fluid));
            entry.addProperty("name", BuiltInRegistries.FLUID.getKey(fluid).getPath());
            entry.add("properties", properties);
            entry.add("flow", flow(fluid, overworld));
            entry.add("fast_lava_flow", flow(fluid, nether));
            entry.addProperty("default_state_index", possible.indexOf(fluid.defaultFluidState()));
            entry.add("states", states);
            json.add(entry);
        }
        return json;
    }

    private static JsonObject flow(Fluid fluid, StubLevel level) {
        JsonObject json = new JsonObject();
        json.addProperty("tick_delay", fluid.getTickDelay(level));
        if (fluid instanceof FlowingFluid) {
            json.addProperty("drop_off", (Integer) Reflect.call(FlowingFluid.class, "getDropOff", fluid, level));
            json.addProperty("slope_find_distance", (Integer) Reflect.call(FlowingFluid.class, "getSlopeFindDistance", fluid, level));
        }
        return json;
    }

    private static JsonArray mapColors() {
        Map<MapColor, String> names = names(MapColor.class);
        JsonArray json = new JsonArray();
        MapColor[] colors = Reflect.get(MapColor.class, "MATERIAL_COLORS", null);
        for (int id = 0; id < colors.length; id++) {
            MapColor color = MapColor.byId(id);
            JsonArray rgb = new JsonArray();
            rgb.add(color.col >> 16 & 0xFF);
            rgb.add(color.col >> 8 & 0xFF);
            rgb.add(color.col & 0xFF);
            JsonObject entry = new JsonObject();
            entry.addProperty("id", id);
            entry.addProperty("name", names.get(color));
            entry.addProperty("col", color.col);
            entry.addProperty("hex", String.format(Locale.ROOT, "#%06X", color.col));
            entry.add("rgb", rgb);
            json.add(entry);
        }
        return json;
    }

    private static JsonObject flowerPots() {
        Map<Block, Block> potted = Reflect.get(FlowerPotBlock.class, "POTTED_BY_CONTENT", null);
        JsonObject json = new JsonObject();
        for (Block content : BuiltInRegistries.BLOCK) {
            if (potted.containsKey(content) && !content.defaultBlockState().isAir()) {
                String item = Integer.toString(BuiltInRegistries.ITEM.getId(content.asItem()));
                json.addProperty(item, BuiltInRegistries.BLOCK.getId(potted.get(content)));
            }
        }
        return json;
    }

    private static JsonObject infestedBlocks() {
        JsonObject json = new JsonObject();
        for (Block block : BuiltInRegistries.BLOCK) {
            if (block instanceof InfestedBlock infested) {
                json.addProperty(
                    BuiltInRegistries.BLOCK.getKey(infested).getPath(),
                    BuiltInRegistries.BLOCK.getKey(infested.getHostBlock()).getPath());
            }
        }
        return json;
    }
}
