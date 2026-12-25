package puffkin.extractor;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.mojang.brigadier.arguments.IntegerArgumentType;
import com.mojang.serialization.JsonOps;
import java.util.Map;
import java.util.Set;
import java.util.TreeSet;
import java.util.function.Predicate;
import net.minecraft.commands.arguments.BrigadierWrapperArgument;
import net.minecraft.core.Holder;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.network.chat.ComponentSerialization;
import net.minecraft.resources.Identifier;
import net.minecraft.resources.ResourceKey;
import net.minecraft.world.attribute.AttributeType;
import net.minecraft.world.attribute.EnvironmentAttribute;
import net.minecraft.world.entity.ai.village.poi.PoiType;
import net.minecraft.world.entity.npc.villager.VillagerProfession;
import net.minecraft.world.entity.npc.villager.VillagerType;
import net.minecraft.world.level.biome.Biome;
import net.minecraft.world.level.biome.Climate;
import net.minecraft.world.level.biome.MultiNoiseBiomeSourceParameterList;
import net.minecraft.world.level.biome.MultiNoiseBiomeSourceParameterLists;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.status.ChunkStatus;
import net.minecraft.world.level.gameevent.vibrations.VibrationSystem;
import net.minecraft.world.level.gamerules.GameRule;

/** Rules and lists the world and its villages work with. */
final class World {
    private static final Class<?> TREE_NODE = nested(Climate.class, "RTree$Node");
    private static final Class<?> TREE_BRANCH = nested(Climate.class, "RTree$SubTree");
    private static final Class<?> TREE_LEAF = nested(Climate.class, "RTree$Leaf");

    private World() {}

    static void extract(RegistryAccess registries, Map<String, JsonElement> files) {
        files.put("chunk_status.json", chunkStatus());
        files.put("game_event.json", gameEvents());
        files.put("game_rules.json", gameRules());
        files.put("environment_attributes.json", environmentAttributes());
        files.put("map_decorations.json", mapDecorations());
        files.put("poi_types.json", poiTypes());
        files.put("villager_data.json", villagers());

        JsonObject trees = new JsonObject();
        trees.add("overworld", biomeTree(registries, MultiNoiseBiomeSourceParameterLists.OVERWORLD));
        trees.add("nether", biomeTree(registries, MultiNoiseBiomeSourceParameterLists.NETHER));
        files.put("multi_noise_biome_tree.json", trees);
    }

    private static JsonArray chunkStatus() {
        JsonArray json = new JsonArray();
        ChunkStatus.getStatusList().forEach(status -> json.add(BuiltInRegistries.CHUNK_STATUS.getKey(status).getPath()));
        return json;
    }

    private static JsonArray gameEvents() {
        JsonArray json = new JsonArray();
        BuiltInRegistries.GAME_EVENT.listElements().forEach(entry -> {
            JsonObject event = new JsonObject();
            event.addProperty("name", entry.key().identifier().getPath());
            event.addProperty("notification_radius", entry.value().notificationRadius());
            event.addProperty("vibration_frequency", VibrationSystem.getGameEventFrequency(entry));
            json.add(event);
        });
        return json;
    }

    private static JsonObject gameRules() {
        JsonObject json = new JsonObject();
        for (GameRule<?> rule : BuiltInRegistries.GAME_RULE) {
            String name = BuiltInRegistries.GAME_RULE.getKey(rule).getPath();
            switch (rule.defaultValue()) {
                case Boolean value -> json.addProperty(name, value);
                case Integer value -> {
                    IntegerArgumentType argument = Reflect.get(
                        BrigadierWrapperArgument.class, "original", Reflect.get(GameRule.class, "argument", rule));
                    JsonObject number = new JsonObject();
                    number.addProperty("default", value);
                    number.addProperty("min", argument.getMinimum());
                    number.addProperty("max", argument.getMaximum());
                    json.add(name, number);
                }
                default -> throw new IllegalStateException("Unknown type of game rule " + name);
            }
        }
        return json;
    }

    private static JsonArray environmentAttributes() {
        JsonArray json = new JsonArray();
        for (EnvironmentAttribute<?> attribute : BuiltInRegistries.ENVIRONMENT_ATTRIBUTE) {
            AttributeType<?> type = attribute.type();
            JsonObject entry = new JsonObject();
            entry.addProperty("id", BuiltInRegistries.ENVIRONMENT_ATTRIBUTE.getId(attribute));
            entry.addProperty("name", BuiltInRegistries.ENVIRONMENT_ATTRIBUTE.getKey(attribute).getPath());
            entry.addProperty("type", BuiltInRegistries.ATTRIBUTE_TYPE.getKey(type).getPath());
            entry.addProperty("syncable", attribute.isSyncable());
            entry.addProperty("positional", attribute.isPositional());
            entry.addProperty("spatially_interpolated", attribute.isSpatiallyInterpolated());
            json.add(entry);
        }
        return json;
    }

    private static JsonArray mapDecorations() {
        JsonArray json = new JsonArray();
        BuiltInRegistries.MAP_DECORATION_TYPE.listElements().forEach(entry -> {
            JsonObject decoration = new JsonObject();
            decoration.addProperty("name", entry.key().identifier().getPath());
            decoration.addProperty("asset_name", entry.value().assetId().getPath());
            decoration.addProperty("show_on_item_frame", entry.value().showOnItemFrame());
            decoration.addProperty("track_count", entry.value().trackCount());
            json.add(decoration);
        });
        return json;
    }

    private static JsonObject poiTypes() {
        JsonObject json = new JsonObject();
        for (PoiType type : BuiltInRegistries.POINT_OF_INTEREST_TYPE) {
            Set<String> blocks = new TreeSet<>();
            Set<Integer> states = new TreeSet<>();
            for (BlockState state : type.matchingStates()) {
                blocks.add(BuiltInRegistries.BLOCK.getKey(state.getBlock()).toString());
                states.add(Block.getId(state));
            }
            JsonArray blockNames = new JsonArray();
            blocks.forEach(blockNames::add);
            JsonArray stateIds = new JsonArray();
            states.forEach(stateIds::add);

            JsonObject entry = new JsonObject();
            entry.addProperty("id", BuiltInRegistries.POINT_OF_INTEREST_TYPE.getId(type));
            entry.addProperty("max_tickets", type.maxTickets());
            entry.addProperty("valid_range", type.validRange());
            entry.add("blocks", blockNames);
            entry.add("state_ids", stateIds);
            json.add(BuiltInRegistries.POINT_OF_INTEREST_TYPE.getKey(type).getPath(), entry);
        }
        return json;
    }

    private static JsonObject villagers() {
        JsonObject professions = new JsonObject();
        for (VillagerProfession profession : BuiltInRegistries.VILLAGER_PROFESSION) {
            JsonObject entry = new JsonObject();
            entry.add("name", ComponentSerialization.CODEC.encodeStart(JsonOps.INSTANCE, profession.name()).getOrThrow());
            JsonArray items = new JsonArray();
            profession.requestedItems().forEach(item -> items.add(BuiltInRegistries.ITEM.getKey(item).toString()));
            entry.add("requested_items", items);
            JsonArray blocks = new JsonArray();
            profession.secondaryPoi().forEach(block -> blocks.add(BuiltInRegistries.BLOCK.getKey(block).toString()));
            entry.add("secondary_poi", blocks);
            entry.add("held_job_site", jobSites(profession.heldJobSite()));
            entry.add("acquirable_job_site", jobSites(profession.acquirableJobSite()));
            if (profession.workSound() != null) {
                entry.addProperty("work_sound", profession.workSound().location().toString());
            }
            JsonObject trades = new JsonObject();
            profession.tradeSetsByLevel().keySet().intStream().sorted().forEach(level ->
                trades.addProperty(Integer.toString(level), profession.getTrades(level).identifier().toString()));
            entry.add("trade_sets", trades);
            professions.add(BuiltInRegistries.VILLAGER_PROFESSION.getKey(profession).getPath(), entry);
        }
        JsonObject types = new JsonObject();
        for (VillagerType type : BuiltInRegistries.VILLAGER_TYPE) {
            Identifier name = BuiltInRegistries.VILLAGER_TYPE.getKey(type);
            types.addProperty(name.getPath(), name.toString());
        }
        JsonObject json = new JsonObject();
        json.add("professions", professions);
        json.add("types", types);
        return json;
    }

    private static JsonArray jobSites(Predicate<Holder<PoiType>> accepts) {
        JsonArray json = new JsonArray();
        BuiltInRegistries.POINT_OF_INTEREST_TYPE.listElements().filter(accepts)
            .forEach(type -> json.add(type.key().identifier().getPath()));
        return json;
    }

    private static JsonObject biomeTree(
            RegistryAccess registries, ResourceKey<MultiNoiseBiomeSourceParameterList> key) {
        var parameters = registries.lookupOrThrow(Registries.MULTI_NOISE_BIOME_SOURCE_PARAMETER_LIST).getOrThrow(key).value().parameters();
        Object tree = Reflect.get(Climate.ParameterList.class, "index", parameters);
        return biomeNode(Reflect.get(tree.getClass(), "root", tree));
    }

    private static JsonObject biomeNode(Object node) {
        JsonArray parameters = new JsonArray();
        for (Climate.Parameter parameter : Reflect.<Climate.Parameter[]>get(TREE_NODE, "parameterSpace", node)) {
            JsonObject range = new JsonObject();
            range.addProperty("min", parameter.min());
            range.addProperty("max", parameter.max());
            parameters.add(range);
        }
        JsonObject json = new JsonObject();
        json.add("parameters", parameters);
        if (TREE_BRANCH.isInstance(node)) {
            JsonArray children = new JsonArray();
            for (Object child : Reflect.<Object[]>get(TREE_BRANCH, "children", node)) {
                children.add(biomeNode(child));
            }
            json.addProperty("_type", "branch");
            json.add("subTree", children);
        } else {
            Holder<Biome> biome = Reflect.get(TREE_LEAF, "value", node);
            json.addProperty("_type", "leaf");
            json.addProperty("biome", biome.unwrapKey().orElseThrow().identifier().toString());
        }
        return json;
    }

    private static Class<?> nested(Class<?> owner, String name) {
        try {
            return Class.forName(owner.getName() + "$" + name);
        } catch (ClassNotFoundException e) {
            throw new IllegalStateException(e);
        }
    }
}
