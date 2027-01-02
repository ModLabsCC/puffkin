package puffkin.blocks;

import com.mojang.logging.LogUtils;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;
import java.util.function.Function;
import net.minecraft.core.MappedRegistry;
import net.minecraft.core.Registry;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.resources.Identifier;
import net.minecraft.resources.ResourceKey;
import net.minecraft.tags.TagKey;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.entity.BlockEntityType;
import net.minecraft.world.level.block.state.BlockBehaviour.Properties;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.Property;
import net.minecraft.world.level.material.MapColor;
import org.jspecify.annotations.Nullable;
import org.slf4j.Logger;
import puffkin.blocks.AddedBlock.Definition;
import puffkin.blocks.mixin.BlockBehaviourAccess;
import puffkin.blocks.mixin.BlockEntityTypeAccess;
import puffkin.blocks.mixin.HolderReferenceAccess;
import puffkin.blocks.mixin.MappedRegistryAccess;
import puffkin.blocks.mixin.PropertiesAccess;

/**
 * The blocks that servers add. Each one is made like its base and goes into the registries of the
 * game, so everything that knows blocks knows it. Only the main thread adds some.
 */
public final class AddedBlocks {
    private static final Logger LOGGER = LogUtils.getLogger();
    /** Chunks save the id of a state in this many bits. */
    private static final int MAX_STATES = 1 << 16;

    /** How the game makes its blocks. */
    private static final Map<Block, Function<Properties, Block>> FACTORIES =
            new IdentityHashMap<>();

    private static final Map<Definition, AddedBlock> ALL = new ConcurrentHashMap<>();
    /** The blocks of the last server that added some. */
    private static volatile Map<Identifier, AddedBlock> current = Map.of();
    /** Its states by their numbers in the messages. */
    private static BlockState[] states = {};

    private AddedBlocks() {}

    public static void remember(Block block, Function<Properties, Block> factory) {
        FACTORIES.put(block, factory);
    }

    /**
     * What the server says about a block.
     *
     * @param first the number of its first state
     */
    record Description(Definition definition, List<TagKey<Block>> tags, int first) {}

    static void learn(List<Description> blocks) {
        Map<Identifier, AddedBlock> learned = new HashMap<>();
        List<BlockState> numbers = new ArrayList<>();
        for (Description description : blocks) {
            Definition definition = description.definition();
            AddedBlock added = ALL.computeIfAbsent(definition, AddedBlocks::make);
            while (numbers.size() < description.first()) {
                numbers.add(null);
            }
            if (added == null) {
                definition.sent().forEach(sent -> numbers.add(Block.stateById(sent)));
                continue;
            }
            added.tags = description.tags();
            numbers.addAll(added.states());
            learned.put(definition.name(), added);
        }
        current = learned;
        states = numbers.toArray(BlockState[]::new);
        bindTags();
    }

    /** The state with a number. */
    static @Nullable BlockState state(int number) {
        return number >= 0 && number < states.length ? states[number] : null;
    }

    static List<AddedBlock> all() {
        return List.copyOf(ALL.values());
    }

    /** The block that the server means with a name. */
    public static @Nullable Block named(Identifier name) {
        AddedBlock added = current.get(name);
        return added == null ? null : added.block;
    }

    static boolean needModels() {
        return current.values().stream().anyMatch(added -> !added.hasModels);
    }

    /** Gives each block the tags of its base. Has to run whenever the game got new tags. */
    public static void bindTags() {
        for (AddedBlock added : ALL.values()) {
            Set<TagKey<Block>> tags = new HashSet<>(added.tags);
            added.base.builtInRegistryHolder().tags().forEach(tags::add);
            bindTags(added.block, tags);
        }
    }

    @SuppressWarnings("unchecked")
    private static void bindTags(Block block, Set<TagKey<Block>> tags) {
        ((HolderReferenceAccess<Block>) block.builtInRegistryHolder()).puffkin$bindTags(tags);
    }

    /** Null if this game can't have the block. Then it stays what the server sends. */
    private static @Nullable AddedBlock make(Definition definition) {
        Block base = BuiltInRegistries.BLOCK.getOptional(definition.base()).orElse(null);
        Function<Properties, Block> factory = FACTORIES.get(base);
        int count = definition.sent().size();
        if (factory == null || base.getStateDefinition().getPossibleStates().size() != count) {
            LOGGER.warn("{} is based on {}, which is not the same in this game", definition.name(),
                    definition.base());
            return null;
        }
        Block other = BuiltInRegistries.BLOCK.getOptional(definition.name()).orElse(null);
        boolean isOfOtherMod = other != null && ((AddedBlock.Holder) other).puffkin$added() == null
                && hasSameProperties(other, base);
        if (!isOfOtherMod && Block.BLOCK_STATE_REGISTRY.size() + count > MAX_STATES) {
            LOGGER.warn("There is no room for {}. Restart the game", definition.name());
            return null;
        }
        Block block = isOfOtherMod ? other : register(definition, base, factory);
        AddedBlock added = new AddedBlock(definition, block, base, isOfOtherMod);
        ((AddedBlock.Holder) block).puffkin$setAdded(added);
        return added;
    }

    private static boolean hasSameProperties(Block block, Block base) {
        List<Property<?>> properties = List.copyOf(block.getStateDefinition().getProperties());
        return properties.equals(List.copyOf(base.getStateDefinition().getProperties()));
    }

    private static Block register(
            Definition definition, Block base, Function<Properties, Block> factory) {
        ResourceKey<Block> key = ResourceKey.create(Registries.BLOCK, freeName(definition.name()));
        MappedRegistryAccess registry = (MappedRegistryAccess) BuiltInRegistries.BLOCK;
        registry.puffkin$setFrozen(false);
        registry.puffkin$setUnregisteredIntrusiveHolders(new IdentityHashMap<>());
        Block block;
        try {
            block = factory.apply(properties(definition, base).setId(key));
            Registry.register(BuiltInRegistries.BLOCK, key, block);
        } finally {
            registry.puffkin$setUnregisteredIntrusiveHolders(null);
            registry.puffkin$setFrozen(true);
        }
        bindTags(block, Set.of());
        for (BlockState state : block.getStateDefinition().getPossibleStates()) {
            // Fabric API also does this.
            if (Block.BLOCK_STATE_REGISTRY.getId(state) < 0) {
                Block.BLOCK_STATE_REGISTRY.add(state);
            }
            state.initCache();
        }
        for (BlockEntityType<?> type : BuiltInRegistries.BLOCK_ENTITY_TYPE) {
            if (type.isValid(base.defaultBlockState())) {
                BlockEntityTypeAccess access = (BlockEntityTypeAccess) type;
                Set<Block> blocks = new HashSet<>(access.puffkin$validBlocks());
                blocks.add(block);
                access.puffkin$setValidBlocks(blocks);
            }
        }
        return block;
    }

    /** Another server can have another block with the same name. */
    private static Identifier freeName(Identifier name) {
        Identifier free = name;
        for (int number = 2; BuiltInRegistries.BLOCK.containsKey(free); number++) {
            free = name.withSuffix("_" + number);
        }
        return free;
    }

    private static Properties properties(Definition definition, Block base) {
        Identifier name = definition.name();
        Properties properties = Properties.ofFullCopy(base)
                .fallDistanceReduction(((BlockBehaviourAccess) base).puffkin$fallDistanceReduction())
                .overrideDescription(name.toLanguageKey("block"))
                .destroyTime(definition.hardness())
                .explosionResistance(definition.blastResistance());
        if (definition.light() >= 0) {
            properties.lightLevel(state -> definition.light());
        }
        if (definition.requiresTool() >= 0) {
            ((PropertiesAccess) properties).puffkin$setRequiresTool(definition.requiresTool() > 0);
        }
        if (!definition.sound().isEmpty()) {
            properties.sound(ResourceKey.create(
                    Registries.BLOCK_SOUND_SET, Identifier.parse(definition.sound())));
        }
        if (definition.mapColor() >= 0) {
            properties.mapColor(MapColor.byId(definition.mapColor()));
        }
        return properties;
    }
}
