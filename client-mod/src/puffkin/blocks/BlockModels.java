package puffkin.blocks;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.mojang.logging.LogUtils;
import com.mojang.math.Quadrant;
import java.io.Reader;
import java.util.ArrayList;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import net.minecraft.client.Minecraft;
import net.minecraft.client.color.block.BlockColors;
import net.minecraft.client.color.block.BlockTintSource;
import net.minecraft.client.color.block.BlockTintSources;
import net.minecraft.client.renderer.block.dispatch.BlockStateModel;
import net.minecraft.client.renderer.block.dispatch.BlockStateModelPart;
import net.minecraft.client.renderer.block.dispatch.Variant;
import net.minecraft.client.resources.model.BlockStateModelLoader.LoadedModels;
import net.minecraft.client.resources.model.ModelBaker;
import net.minecraft.client.resources.model.sprite.Material;
import net.minecraft.resources.Identifier;
import net.minecraft.server.packs.resources.Resource;
import net.minecraft.server.packs.resources.ResourceManager;
import net.minecraft.util.RandomSource;
import net.minecraft.util.StrictJsonParser;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.Property;
import org.jspecify.annotations.Nullable;
import org.slf4j.Logger;

/**
 * How added blocks look. A file in {@code blockstates} of the resource pack says so, as for any
 * other block. Without one it is the item model that everybody else sees in the display.
 */
public final class BlockModels {
    private static final Logger LOGGER = LogUtils.getLogger();
    private static final Quadrant[] QUADRANTS = Quadrant.values();
    /** Properties that turn the block. The server doesn't tell them to the item either. */
    private static final Set<String> TURNING = Set.of("facing", "axis", "waterlogged");

    private BlockModels() {}

    /** Loads the resources again if they have no models for some blocks yet. */
    public static void loadMissing() {
        if (AddedBlocks.needModels()) {
            Minecraft.getInstance().reloadResourcePacks();
        }
    }

    /** The colors of an added block. Null if it has those that the game knows. */
    public static @Nullable List<BlockTintSource> tints(BlockColors colors, BlockState state) {
        AddedBlock added = AddedBlock.of(state);
        if (added == null || added.isOfOtherMod) {
            return null;
        }
        List<BlockTintSource> tints = added.tints.get(state);
        return tints == null ? colors.getTintSources(added.base.defaultBlockState()) : tints;
    }

    /** Adds the models of the added blocks to those that the game has loaded. */
    public static LoadedModels add(ResourceManager resources, LoadedModels loaded) {
        Map<BlockState, BlockStateModel.UnbakedRoot> models = loaded.models();
        for (AddedBlock added : AddedBlocks.all()) {
            if (added.isOfOtherMod) {
                continue;
            }
            String model = added.definition.model();
            JsonObject item = model.isEmpty() ? null : itemModel(resources, Identifier.parse(model));
            Map<BlockState, List<BlockTintSource>> tints = new IdentityHashMap<>();
            List<BlockState> states = added.states();
            for (int index = 0; index < states.size(); index++) {
                BlockState state = states.get(index);
                if (models.containsKey(state)) {
                    continue;
                }
                BlockState known = model.isEmpty() ? added.sent(state) : added.ofBase(state);
                Look look = item == null ? null : new Look(state, added.definition.turns().get(index));
                if (look != null) {
                    look.read(item);
                    if (look.tints != null) {
                        tints.put(state, look.tints);
                    }
                }
                List<Variant> variants = look == null ? null : look.variants;
                models.put(state, new Model(variants, known, models.get(known)));
            }
            added.tints = tints;
            added.hasModels = true;
        }
        return loaded;
    }

    private static @Nullable JsonObject itemModel(ResourceManager resources, Identifier name) {
        Identifier file = name.withPath(path -> "items/" + path + ".json");
        Resource resource = resources.getResource(file).orElse(null);
        if (resource == null) {
            return null;
        }
        try (Reader reader = resource.openAsReader()) {
            return StrictJsonParser.parse(reader).getAsJsonObject().getAsJsonObject("model");
        } catch (Exception error) {
            LOGGER.error("Can't read the item model {}", name, error);
            return null;
        }
    }

    /** What an item model shows in a display for a state. */
    private static final class Look {
        final BlockState state;
        final byte turns;
        final List<Variant> variants = new ArrayList<>();
        @Nullable List<BlockTintSource> tints;

        Look(BlockState state, byte turns) {
            this.state = state;
            this.turns = turns;
        }

        void read(@Nullable JsonObject model) {
            if (model == null) {
                return;
            }
            switch (name(model, "type")) {
                case "model" -> {
                    Variant variant = new Variant(Identifier.parse(model.get("model").getAsString()))
                            .withXRot(QUADRANTS[turns & 3])
                            .withYRot(QUADRANTS[turns >> 2 & 3]);
                    variants.add(variant);
                    if (model.has("tints")) {
                        tints = tints(model.getAsJsonArray("tints"));
                    }
                }
                case "composite" ->
                        model.getAsJsonArray("models").forEach(part -> read(part.getAsJsonObject()));
                case "condition" -> read(model.getAsJsonObject("on_false"));
                case "select" -> read(select(model));
                case "range_dispatch" -> read(range(model));
                default -> {}
            }
        }

        private static String name(JsonObject model, String key) {
            return Identifier.parse(model.get(key).getAsString()).getPath();
        }

        private @Nullable JsonObject select(JsonObject model) {
            String value = switch (name(model, "property")) {
                case "block_state" -> property(model.get("block_state_property").getAsString());
                case "display_context" -> "none";
                default -> null;
            };
            for (JsonElement one : model.getAsJsonArray("cases")) {
                JsonObject chosen = one.getAsJsonObject();
                JsonElement when = chosen.get("when");
                List<JsonElement> values =
                        when instanceof JsonArray list ? list.asList() : List.of(when);
                for (JsonElement wanted : values) {
                    if (wanted.isJsonPrimitive() && wanted.getAsString().equals(value)) {
                        return chosen.getAsJsonObject("model");
                    }
                }
            }
            return model.getAsJsonObject("fallback");
        }

        private @Nullable String property(String name) {
            for (Property<?> property : state.getProperties()) {
                if (property.getName().equals(name) && !TURNING.contains(name)) {
                    return valueOf(property);
                }
            }
            return null;
        }

        private <T extends Comparable<T>> String valueOf(Property<T> property) {
            return property.getName(state.getValue(property));
        }

        /** An item that nothing happened to has 0 of everything. */
        private static @Nullable JsonObject range(JsonObject model) {
            JsonObject chosen = model.getAsJsonObject("fallback");
            float highest = Float.NEGATIVE_INFINITY;
            for (JsonElement one : model.getAsJsonArray("entries")) {
                JsonObject entry = one.getAsJsonObject();
                float threshold = entry.get("threshold").getAsFloat();
                if (threshold <= 0 && threshold >= highest) {
                    highest = threshold;
                    chosen = entry.getAsJsonObject("model");
                }
            }
            return chosen;
        }

        /** Null if one depends on the place. Then the base knows better. */
        private static @Nullable List<BlockTintSource> tints(JsonArray tints) {
            List<BlockTintSource> sources = new ArrayList<>();
            for (JsonElement one : tints) {
                JsonObject tint = one.getAsJsonObject();
                if (!name(tint, "type").equals("constant")
                        || !tint.get("value").isJsonPrimitive()) {
                    return null;
                }
                sources.add(BlockTintSources.constant(0xff000000 | tint.get("value").getAsInt()));
            }
            return sources;
        }
    }

    /** Some models, or the one of {@code known} if there are none that a block can have. */
    private static final class Model implements BlockStateModel.UnbakedRoot {
        private final @Nullable List<Variant> variants;
        private final BlockState known;
        private final BlockStateModel.@Nullable UnbakedRoot modelOfKnown;

        Model(
                @Nullable List<Variant> variants,
                BlockState known,
                BlockStateModel.@Nullable UnbakedRoot modelOfKnown) {
            this.variants = variants;
            this.known = known;
            this.modelOfKnown = modelOfKnown;
        }

        @Override
        public void resolveDependencies(Resolver resolver) {
            if (variants != null) {
                variants.forEach(variant -> variant.resolveDependencies(resolver));
            }
            if (modelOfKnown != null) {
                modelOfKnown.resolveDependencies(resolver);
            }
        }

        @Override
        public BlockStateModel bake(BlockState state, ModelBaker baker) {
            BlockStateModelPart missing = baker.missingBlockModelPart();
            List<BlockStateModelPart> parts = variants == null
                    ? List.of(missing)
                    : variants.stream().map(variant -> variant.bake(baker)).toList();
            // Blocks can't have the textures of items.
            if (modelOfKnown != null && parts.contains(missing)) {
                return modelOfKnown.bake(known, baker);
            }
            return new Parts(parts, missing.particleMaterial());
        }

        @Override
        public Object visualEqualityGroup(BlockState state) {
            return this;
        }
    }

    private record Parts(List<BlockStateModelPart> parts, Material.Baked particles)
            implements BlockStateModel {
        @Override
        public void collectParts(RandomSource random, List<BlockStateModelPart> output) {
            output.addAll(parts);
        }

        @Override
        public Material.Baked particleMaterial() {
            return parts.isEmpty() ? particles : parts.getFirst().particleMaterial();
        }

        @Override
        public int materialFlags() {
            return parts.stream().mapToInt(BlockStateModelPart::materialFlags).reduce(0, (a, b) -> a | b);
        }
    }
}
