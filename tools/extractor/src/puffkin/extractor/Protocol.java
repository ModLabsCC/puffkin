package puffkin.extractor;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import com.mojang.serialization.JsonOps;
import com.mojang.serialization.MapCodec;
import io.netty.buffer.Unpooled;
import java.io.IOException;
import java.io.InputStreamReader;
import java.lang.reflect.Field;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Comparator;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import net.minecraft.SharedConstants;
import net.minecraft.WorldVersion;
import net.minecraft.core.Registry;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.particles.ParticleOptions;
import net.minecraft.core.particles.ParticleType;
import net.minecraft.core.particles.ParticleTypes;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.network.ProtocolInfo;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.ChatType;
import net.minecraft.network.chat.ComponentSerialization;
import net.minecraft.network.codec.ByteBufCodecs;
import net.minecraft.network.codec.StreamCodec;
import net.minecraft.network.protocol.configuration.ConfigurationProtocols;
import net.minecraft.network.protocol.game.GameProtocols;
import net.minecraft.network.protocol.handshake.HandshakeProtocols;
import net.minecraft.network.protocol.login.LoginProtocols;
import net.minecraft.network.protocol.status.StatusProtocols;
import net.minecraft.network.syncher.EntityDataSerializer;
import net.minecraft.network.syncher.EntityDataSerializers;
import net.minecraft.resources.Identifier;
import net.minecraft.server.jsonrpc.api.Schema;
import net.minecraft.server.jsonrpc.methods.DiscoveryService;
import net.minecraft.server.packs.PackType;
import net.minecraft.sounds.SoundSource;
import net.minecraft.stats.Stat;
import net.minecraft.stats.StatFormatter;
import net.minecraft.stats.StatType;
import net.minecraft.world.entity.EntityEvent;
import net.minecraft.world.entity.monster.creaking.Creaking;
import net.minecraft.world.item.ItemStackTemplate;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.EyeblossomBlock;
import net.minecraft.world.level.block.LevelEvent;
import net.minecraft.world.level.gameevent.PositionSource;
import net.minecraft.world.phys.Vec3;
import net.minecraft.world.scores.DisplaySlot;

/** What the client and the server have to agree on: ids, packets and the layout of what is sent. */
final class Protocol {
    private static final Map<StreamCodec<?, ?>, String> FIELD_TYPES = Map.of(
        ByteBufCodecs.INT, "int",
        ByteBufCodecs.VAR_INT, "var_int",
        ByteBufCodecs.FLOAT, "float",
        Vec3.STREAM_CODEC, "vec3",
        PositionSource.STREAM_CODEC, "position_source",
        ItemStackTemplate.STREAM_CODEC, "item_stack",
        Block.BLOCK_STATE_REGISTRY_STREAM_CODEC, "var_int");
    private static final Map<StatFormatter, String> FORMATTERS = Map.of(
        StatFormatter.DEFAULT, "default",
        StatFormatter.DISTANCE, "distance",
        StatFormatter.DIVIDE_BY_TEN, "divide_by_ten",
        StatFormatter.TIME, "time");

    private Protocol() {}

    static void extract(RegistryAccess registries, Map<String, JsonElement> files) throws IOException {
        files.put("game_version.json", gameVersion());
        files.put("packets.json", packets());
        files.put("meta_data_type.json", metaDataTypes());
        files.put("particle_options.json", particleOptions(registries));
        files.put("command_registries.json", commandRegistries());
        files.put("message_type.json", messageTypes(registries));
        files.put("stats.json", stats());
        files.put("json-rpc-api-schema.json", DiscoveryService.DiscoverResponse.CODEC.codec()
            .encodeStart(JsonOps.INSTANCE, DiscoveryService.discover(Schema.getSchemaRegistry())).getOrThrow());
        files.put("en_us_java.json", translations());

        files.put("custom_stats.json", names(BuiltInRegistries.CUSTOM_STAT));
        files.put("particles.json", names(BuiltInRegistries.PARTICLE_TYPE));
        files.put("position_source_type.json", names(BuiltInRegistries.POSITION_SOURCE_TYPE));
        files.put("screens.json", names(BuiltInRegistries.MENU));
        files.put("sounds.json", names(BuiltInRegistries.SOUND_EVENT));

        files.put("scoreboard_display_slot.json", names(DisplaySlot.values()));
        files.put("sound_category.json", names(SoundSource.values()));
        files.put("entity_statuses.json", numbers(Reflect.constants(EntityEvent.class, byte.class)));
        files.put("world_event.json", numbers(Reflect.constants(LevelEvent.class, int.class)));
    }

    static JsonArray names(Registry<?> registry) {
        JsonArray names = new JsonArray();
        registry.listElements().forEach(entry -> names.add(entry.key().identifier().getPath()));
        return names;
    }

    static JsonArray names(Enum<?>[] values) {
        JsonArray names = new JsonArray();
        for (Enum<?> value : values) {
            names.add(value.name());
        }
        return names;
    }

    private static JsonObject numbers(Map<String, ? extends Number> constants) {
        JsonObject numbers = new JsonObject();
        constants.forEach(numbers::addProperty);
        return numbers;
    }

    private static <T> JsonObject ids(Registry<T> registry) {
        JsonObject ids = new JsonObject();
        for (T value : registry) {
            ids.addProperty(registry.getKey(value).toString(), registry.getId(value));
        }
        return ids;
    }

    private static JsonObject gameVersion() {
        WorldVersion version = SharedConstants.getCurrentVersion();
        JsonObject json = new JsonObject();
        json.addProperty("id", version.id());
        json.addProperty("name", version.name());
        json.addProperty("world_version", version.dataVersion().version());
        json.addProperty("series", version.dataVersion().series());
        json.addProperty("protocol_version", version.protocolVersion());
        json.addProperty("stable", version.stable());
        json.addProperty("data_pack_major", version.packVersion(PackType.SERVER_DATA).major());
        json.addProperty("data_pack_minor", version.packVersion(PackType.SERVER_DATA).minor());
        json.addProperty("resource_pack_major", version.packVersion(PackType.CLIENT_RESOURCES).major());
        json.addProperty("resource_pack_minor", version.packVersion(PackType.CLIENT_RESOURCES).minor());
        return json;
    }

    private static JsonObject packets() {
        JsonObject json = new JsonObject();
        json.addProperty("version", SharedConstants.getProtocolVersion());
        json.add("serverbound", packets(
            HandshakeProtocols.SERVERBOUND_TEMPLATE,
            StatusProtocols.SERVERBOUND_TEMPLATE,
            LoginProtocols.SERVERBOUND_TEMPLATE,
            ConfigurationProtocols.SERVERBOUND_TEMPLATE,
            GameProtocols.SERVERBOUND_TEMPLATE));
        json.add("clientbound", packets(
            StatusProtocols.CLIENTBOUND_TEMPLATE,
            LoginProtocols.CLIENTBOUND_TEMPLATE,
            ConfigurationProtocols.CLIENTBOUND_TEMPLATE,
            GameProtocols.CLIENTBOUND_TEMPLATE));
        return json;
    }

    private static JsonObject packets(ProtocolInfo.DetailsProvider... phases) {
        JsonObject json = new JsonObject();
        for (ProtocolInfo.DetailsProvider phase : phases) {
            ProtocolInfo.Details details = phase.details();
            JsonObject packets = new JsonObject();
            details.listPackets((type, id) -> packets.addProperty(type.id().getPath(), id));
            String name = details.id().id();
            json.add(name.equals("configuration") ? "config" : name, packets);
        }
        return json;
    }

    private static JsonObject metaDataTypes() {
        JsonObject json = new JsonObject();
        Reflect.constants(EntityDataSerializers.class, EntityDataSerializer.class).forEach((name, serializer) ->
            json.addProperty(name.toLowerCase(Locale.ROOT), EntityDataSerializers.getSerializedId(serializer)));
        return json;
    }

    private static JsonArray particleOptions(RegistryAccess registries) {
        JsonArray json = new JsonArray();
        BuiltInRegistries.PARTICLE_TYPE.listElements().forEach(entry -> {
            JsonObject particle = particle(entry.value(), registries);
            particle.addProperty("name", entry.key().identifier().getPath());
            json.add(particle);
        });
        return json;
    }

    private static <T extends ParticleOptions> JsonObject particle(ParticleType<T> type, RegistryAccess registries) {
        JsonObject json = new JsonObject();
        List<String> names = type.codec().keys(JsonOps.INSTANCE).map(JsonElement::getAsString).distinct().toList();
        List<String> types = names.isEmpty() ? List.of() : fieldTypes(type.streamCodec());
        if (names.size() != types.size()) {
            throw new IllegalStateException(names + " is sent as " + types);
        }
        JsonArray fields = new JsonArray();
        for (int i = 0; i < names.size(); i++) {
            JsonObject field = new JsonObject();
            field.addProperty("name", names.get(i));
            field.addProperty("type", types.get(i));
            fields.add(field);
        }
        json.add("fields", fields);

        // Options that can all be left out, as in a command without them
        MapCodec<T> codec = type.codec();
        if (!names.isEmpty()) {
            codec.codec().parse(JsonOps.INSTANCE, new JsonObject()).ifSuccess(options -> {
                var buffer = new RegistryFriendlyByteBuf(Unpooled.buffer(), registries);
                type.streamCodec().encode(buffer, options);
                JsonArray bytes = new JsonArray();
                while (buffer.isReadable()) {
                    bytes.add(buffer.readUnsignedByte());
                }
                json.add("default_options", bytes);
            });
        }
        if (type == ParticleTypes.TRAIL) {
            json.add("block_colors", trailColors());
        }
        return json;
    }

    /** Which type each field is sent as. A composite codec keeps the codecs of its fields in codec1, codec2, ... */
    private static List<String> fieldTypes(StreamCodec<?, ?> codec) {
        String known = FIELD_TYPES.get(codec);
        if (known != null) {
            return List.of(known);
        }
        List<Field> parts = Arrays.stream(codec.getClass().getDeclaredFields())
            .filter(field -> StreamCodec.class.isAssignableFrom(field.getType()))
            .sorted(Comparator.comparing(Field::getName))
            .toList();
        if (parts.isEmpty()) {
            throw new IllegalStateException("Unknown particle field codec " + codec);
        }
        List<String> types = new ArrayList<>();
        for (Field part : parts) {
            types.addAll(fieldTypes(Reflect.get(codec.getClass(), part.getName(), codec)));
        }
        return types;
    }

    /** The colours of the trails that blocks send. A creaking heart picks one by the direction of the trail. */
    private static JsonObject trailColors() {
        JsonObject json = new JsonObject();
        JsonArray heart = new JsonArray();
        heart.add(Creaking.CREAKING_GRAY);
        heart.add(Creaking.CREAKING_ORANGE);
        json.add("creaking_heart", heart);
        for (EyeblossomBlock.Type type : EyeblossomBlock.Type.values()) {
            JsonArray color = new JsonArray();
            color.add(Reflect.<Integer>get(EyeblossomBlock.Type.class, "particleColor", type));
            json.add(BuiltInRegistries.BLOCK.getKey(type.block()).getPath(), color);
        }
        return json;
    }

    private static JsonObject commandRegistries() {
        JsonObject json = new JsonObject();
        json.add("argument_type", ids(BuiltInRegistries.COMMAND_ARGUMENT_TYPE));
        json.add("suggestion_type", ids(BuiltInRegistries.COMMAND_SUGGESTION_TYPE));
        json.add("context_key_set", ids(BuiltInRegistries.CONTEXT_KEY_SET));
        return json;
    }

    private static JsonObject messageTypes(RegistryAccess registries) {
        JsonObject json = new JsonObject();
        Registry<ChatType> chatTypes = registries.lookupOrThrow(Registries.CHAT_TYPE);
        chatTypes.listElements().forEach(entry -> {
            JsonObject type = new JsonObject();
            type.addProperty("id", chatTypes.getId(entry.value()));
            type.add("components", ChatType.DIRECT_CODEC.encodeStart(JsonOps.INSTANCE, entry.value()).getOrThrow());
            json.add(entry.key().identifier().getPath(), type);
        });
        return json;
    }

    private static JsonObject stats() {
        JsonObject json = new JsonObject();
        for (StatType<?> type : BuiltInRegistries.STAT_TYPE) {
            JsonObject entry = new JsonObject();
            entry.addProperty("id", BuiltInRegistries.STAT_TYPE.getId(type));
            entry.addProperty("registry", type.getRegistry().key().identifier().toString());
            entry.add("display_name", ComponentSerialization.CODEC.encodeStart(JsonOps.INSTANCE, type.getDisplayName()).getOrThrow());
            entry.add("entries", type.getRegistry() == BuiltInRegistries.CUSTOM_STAT ? customStats() : new JsonObject());
            json.add(BuiltInRegistries.STAT_TYPE.getKey(type).toString(), entry);
        }
        return json;
    }

    private static JsonObject customStats() {
        JsonObject json = new JsonObject();
        for (Identifier name : BuiltInRegistries.CUSTOM_STAT) {
            Stat<Identifier> stat = net.minecraft.stats.Stats.CUSTOM.get(name);
            JsonObject entry = new JsonObject();
            entry.addProperty("id", BuiltInRegistries.CUSTOM_STAT.getId(name));
            entry.addProperty("formatter", FORMATTERS.get(Reflect.<StatFormatter>get(Stat.class, "formatter", stat)));
            json.add(name.toString(), entry);
        }
        return json;
    }

    private static JsonElement translations() throws IOException {
        try (var stream = Main.class.getResourceAsStream("/assets/minecraft/lang/en_us.json");
                var reader = new InputStreamReader(stream, StandardCharsets.UTF_8)) {
            return JsonParser.parseReader(reader);
        }
    }
}
