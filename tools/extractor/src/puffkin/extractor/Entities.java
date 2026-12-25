package puffkin.extractor;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.mojang.authlib.GameProfile;
import java.util.ArrayDeque;
import java.util.Arrays;
import java.util.Comparator;
import java.util.Deque;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.TreeMap;
import java.util.UUID;
import java.util.function.BiConsumer;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.syncher.EntityDataAccessor;
import net.minecraft.network.syncher.EntityDataSerializer;
import net.minecraft.network.syncher.EntityDataSerializers;
import net.minecraft.sounds.SoundEvent;
import net.minecraft.tags.TagKey;
import net.minecraft.util.StringRepresentable;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.EntityAttachment;
import net.minecraft.world.entity.EntityAttachments;
import net.minecraft.world.entity.EntityDimensions;
import net.minecraft.world.entity.EntitySpawnReason;
import net.minecraft.world.entity.EntitySpawnRequest;
import net.minecraft.world.entity.EntityType;
import net.minecraft.world.entity.EntityTypes;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.Mob;
import net.minecraft.world.entity.Pose;
import net.minecraft.world.entity.SpawnPlacementTypes;
import net.minecraft.world.entity.SpawnPlacements;
import net.minecraft.world.entity.ai.attributes.AttributeSupplier;
import net.minecraft.world.entity.ai.attributes.Attributes;
import net.minecraft.world.entity.ai.attributes.DefaultAttributes;
import net.minecraft.world.entity.animal.Animal;
import net.minecraft.world.entity.animal.axolotl.Axolotl;
import net.minecraft.world.entity.animal.camel.Camel;
import net.minecraft.world.entity.animal.cow.MushroomCow;
import net.minecraft.world.entity.animal.equine.AbstractHorse;
import net.minecraft.world.entity.animal.equine.Llama;
import net.minecraft.world.entity.animal.equine.Markings;
import net.minecraft.world.entity.animal.fish.Salmon;
import net.minecraft.world.entity.animal.fish.TropicalFish;
import net.minecraft.world.entity.animal.fox.Fox;
import net.minecraft.world.entity.animal.panda.Panda;
import net.minecraft.world.entity.animal.parrot.Parrot;
import net.minecraft.world.entity.animal.rabbit.Rabbit;
import net.minecraft.world.entity.monster.Enemy;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.entity.projectile.FishingHook;
import net.minecraft.world.entity.vehicle.boat.AbstractBoat;
import net.minecraft.world.level.GameType;
import net.minecraft.world.level.dimension.BuiltinDimensionTypes;
import net.minecraft.world.phys.Vec3;

/** Entity types, what their classes answer about them, their synched data and their variants. */
final class Entities {
    private static final int SOUND_ROLLS = 99;

    private final StubLevel level;

    private Entities(StubLevel level) {
        this.level = level;
    }

    static void extract(RegistryAccess registries, Map<String, JsonElement> files) {
        Entities extractor = new Entities(new StubLevel(registries, BuiltinDimensionTypes.OVERWORLD));
        Map<String, Entity> entities = new LinkedHashMap<>();
        for (EntityType<?> type : BuiltInRegistries.ENTITY_TYPE) {
            entities.put(BuiltInRegistries.ENTITY_TYPE.getKey(type).getPath(), extractor.create(type));
        }
        JsonObject json = new JsonObject();
        entities.forEach((name, entity) -> json.add(name, extractor.entity(entity)));
        files.put("entities.json", json);
        files.put("entity_pose.json", Protocol.names(Pose.values()));
        files.put("tracked_data.json", trackedData(entities));
        files.put("entity_variants.json", variants());
    }

    private Entity create(EntityType<?> type) {
        if (type == EntityTypes.PLAYER) {
            return new Player(level, new GameProfile(new UUID(0, 0), "Player")) {
                @Override
                public GameType gameMode() {
                    return GameType.SURVIVAL;
                }
            };
        }
        if (type == EntityTypes.FISHING_BOBBER) {
            return new FishingHook(EntityTypes.FISHING_BOBBER, level);
        }
        return type.create(level, new EntitySpawnRequest(EntitySpawnReason.LOAD, true));
    }

    private JsonObject entity(Entity entity) {
        EntityType<?> type = entity.getType();
        JsonObject json = new JsonObject();
        json.addProperty("id", BuiltInRegistries.ENTITY_TYPE.getId(type));
        // The player's answers depend on its state, and the server has its own code for them
        if (type != EntityTypes.PLAYER) {
            behaviour(json, entity);
        }
        json.addProperty("is_enemy", entity instanceof Enemy);
        if (entity instanceof LivingEntity living) {
            json.add("poses", poses(living));
            attributes(json, DefaultAttributes.getSupplier(livingType(type)));
        }

        json.addProperty("summonable", type.canSummon());
        json.addProperty("saveable", type.canSerialize());
        json.addProperty("fire_immune", type.fireImmune());
        json.addProperty("immune_to", Reflect.<TagKey<?>>get(EntityType.class, "immuneTo", type).location().toString());
        json.addProperty("category", type.getCategory().name());
        json.addProperty("can_spawn_far_from_player", type.canSpawnFarFromPlayer());
        json.addProperty("allowed_in_peaceful", type.isAllowedInPeaceful());
        json.addProperty("client_tracking_range", type.clientTrackingRange());
        json.addProperty("update_interval", type.updateInterval());
        json.addProperty("track_deltas", type.trackDeltas());
        dimensions(json, type.getDimensions());
        json.addProperty("spawn_dimensions_scale", Reflect.<Float>get(EntityType.class, "spawnDimensionsScale", type));
        if (type == EntityTypes.WARDEN) {
            json.add("warden_chest_attachment", attachments(type.getDimensions(), EntityAttachment.WARDEN_CHEST).get(0));
        }
        JsonObject restriction = new JsonObject();
        restriction.addProperty("location", spawnLocation(type));
        restriction.addProperty("heightmap", SpawnPlacements.getHeightmapType(type).name());
        json.add("spawn_restriction", restriction);
        return json;
    }

    private void behaviour(JsonObject json, Entity entity) {
        json.addProperty("sound_source", entity.getSoundSource().name());
        json.addProperty("movement_emission", ((Enum<?>) Reflect.call(Entity.class, "getMovementEmission", entity)).name());
        sound(json, "swim_sound", entity, Entity.class, "getSwimSound");
        sound(json, "swim_splash_sound", entity, Entity.class, "getSwimSplashSound");
        sound(json, "swim_high_speed_splash_sound", entity, Entity.class, "getSwimHighSpeedSplashSound");
        json.addProperty("attackable", entity.isAttackable());
        json.addProperty("mob", entity instanceof Mob);
        json.addProperty("animal", entity instanceof Animal);
        json.addProperty("limit_per_chunk", entity instanceof Mob mob ? mob.getMaxSpawnClusterSize() : 0);
        if (entity instanceof AbstractBoat boat) {
            JsonObject seats = new JsonObject();
            seats.addProperty("ride_height", (Double) Reflect.call(AbstractBoat.class, "rideHeight", boat, boat.getType().getDimensions()));
            seats.addProperty("single_passenger_x_offset", (Float) Reflect.call(AbstractBoat.class, "getSinglePassengerXOffset", boat));
            json.add("boat", seats);
        }
        if (entity instanceof LivingEntity living) {
            // Animals roll 1 to 3 in code instead
            json.addProperty("experience_reward", living instanceof Mob ? Reflect.<Integer>get(Mob.class, "xpReward", living) : 0);
            json.addProperty("small_fall_sound", living.getFallSounds().small().location().getPath());
            json.addProperty("big_fall_sound", living.getFallSounds().big().location().getPath());
            sound(json, "hurt_sound", living, LivingEntity.class, "getHurtSound", level.damageSources().generic());
            sound(json, "death_sound", living, LivingEntity.class, "getDeathSound");
        }
        if (entity instanceof Mob mob) {
            sound(json, "ambient_sound", mob, Mob.class, "getAmbientSound");
            mountSounds(json, mob);
            mob.setBaby(true);
            if (mob.isBaby()) {
                JsonObject baby = new JsonObject();
                dimensions(baby, mob.getDimensions(Pose.STANDING));
                baby.add("poses", poses(mob));
                mountSounds(baby, mob);
                json.add("baby", baby);
                mob.setBaby(false);
            }
        }
        if (entity instanceof Camel camel) {
            sound(json, "sit_sound", camel, Camel.class, "getSitDownSound");
            sound(json, "stand_sound", camel, Camel.class, "getStandUpSound");
            sound(json, "dash_sound", camel, Camel.class, "getDashingSound");
            sound(json, "dash_ready_sound", camel, Camel.class, "getDashReadySound");
            json.addProperty("saddle_sound", camel.getSaddleEquipSound().value().location().getPath());
        }
    }

    private void mountSounds(JsonObject json, Mob mob) {
        if (mob instanceof AbstractHorse horse) {
            sound(json, "eating_sound", horse, AbstractHorse.class, "getEatingSound");
            sound(json, "angry_sound", horse, AbstractHorse.class, "getAngrySound");
        }
    }

    /** Adds the sound a getter returns, if there is one. Some getters pick at random, so this is what they pick most often. */
    private void sound(JsonObject json, String name, Entity entity, Class<?> owner, String getter, Object... arguments) {
        entity.getRandom().setSeed(0);
        level.getRandom().setSeed(0);
        Map<String, Integer> picks = new TreeMap<>();
        for (int i = 0; i < SOUND_ROLLS; i++) {
            SoundEvent sound = (SoundEvent) Reflect.call(owner, getter, entity, arguments);
            picks.merge(sound == null ? "" : sound.location().getPath(), 1, Integer::sum);
        }
        String sound = picks.entrySet().stream().max(Map.Entry.comparingByValue()).orElseThrow().getKey();
        if (!sound.isEmpty()) {
            json.addProperty(name, sound);
        }
    }

    @SuppressWarnings("unchecked")
    private static EntityType<? extends LivingEntity> livingType(EntityType<?> type) {
        return (EntityType<? extends LivingEntity>) type;
    }

    private static void attributes(JsonObject json, AttributeSupplier supplier) {
        JsonArray attributes = new JsonArray();
        BuiltInRegistries.ATTRIBUTE.listElements().filter(supplier::hasAttribute).forEach(attribute -> {
            JsonObject entry = new JsonObject();
            entry.addProperty(attribute.key().identifier().getPath(), supplier.getBaseValue(attribute));
            attributes.add(entry);
        });
        json.addProperty("max_health", supplier.getBaseValue(Attributes.MAX_HEALTH));
        json.add("attributes", attributes);
    }

    /** The poses that change the size of an entity. */
    private static JsonObject poses(LivingEntity entity) {
        JsonObject standing = new JsonObject();
        dimensions(standing, entity.getDimensions(Pose.STANDING));
        JsonObject json = new JsonObject();
        for (Pose pose : Pose.values()) {
            JsonObject dimensions = new JsonObject();
            dimensions(dimensions, entity.getDimensions(pose));
            if (!dimensions.equals(standing)) {
                json.add(pose.getSerializedName(), dimensions);
            }
        }
        return json;
    }

    private static void dimensions(JsonObject json, EntityDimensions dimensions) {
        JsonArray size = new JsonArray();
        size.add(dimensions.width());
        size.add(dimensions.height());
        json.add("dimension", size);
        json.addProperty("eye_height", dimensions.eyeHeight());
        json.add("passenger_attachments", attachments(dimensions, EntityAttachment.PASSENGER));
        json.add("vehicle_attachment", attachments(dimensions, EntityAttachment.VEHICLE).get(0));
    }

    private static JsonArray attachments(EntityDimensions dimensions, EntityAttachment attachment) {
        Map<EntityAttachment, List<Vec3>> points = Reflect.get(EntityAttachments.class, "attachments", dimensions.attachments());
        JsonArray json = new JsonArray();
        points.get(attachment).forEach(point -> json.add(Blocks.vector(point.x, point.y, point.z)));
        return json;
    }

    private static String spawnLocation(EntityType<?> type) {
        var placement = SpawnPlacements.getPlacementType(type);
        if (placement == SpawnPlacementTypes.NO_RESTRICTIONS) {
            return "UNRESTRICTED";
        }
        return Reflect.constants(SpawnPlacementTypes.class, net.minecraft.world.entity.SpawnPlacementType.class).entrySet().stream()
            .filter(entry -> entry.getValue() == placement).findFirst().orElseThrow().getKey();
    }

    /** The synched fields of every entity type, and of every class they inherit from. */
    private static JsonObject trackedData(Map<String, Entity> entities) {
        Map<EntityDataSerializer<?>, String> serializers = new LinkedHashMap<>();
        Reflect.constants(EntityDataSerializers.class, EntityDataSerializer.class)
            .forEach((name, serializer) -> serializers.put(serializer, name.toLowerCase(Locale.ROOT)));

        Map<String, Class<?>> classes = new TreeMap<>();
        entities.forEach((name, entity) -> {
            Class<?> type = entity instanceof Player ? Player.class : entity.getClass();
            for (Class<?> parent = type; parent != Object.class; parent = parent.getSuperclass()) {
                classes.put(parent.getSimpleName().replaceAll("(?<=[a-z])(?=[A-Z])", "_").toLowerCase(Locale.ROOT), parent);
            }
        });
        entities.forEach((name, entity) -> classes.put(name, entity instanceof Player ? Player.class : entity.getClass()));

        JsonObject json = new JsonObject();
        classes.forEach((name, type) -> {
            Deque<Class<?>> hierarchy = new ArrayDeque<>();
            for (Class<?> parent = type; parent != Object.class; parent = parent.getSuperclass()) {
                hierarchy.push(parent);
            }
            JsonObject fields = new JsonObject();
            for (Class<?> parent : hierarchy) {
                Reflect.constants(parent, EntityDataAccessor.class).forEach((field, accessor) -> {
                    JsonObject entry = new JsonObject();
                    entry.addProperty("id", accessor.id());
                    entry.addProperty("type", serializers.get(accessor.serializer()));
                    entry.addProperty("type_id", EntityDataSerializers.getSerializedId(accessor.serializer()));
                    fields.add(field, entry);
                });
            }
            json.add(name, fields);
        });
        return json;
    }

    private static JsonObject variants() {
        JsonObject json = new JsonObject();
        json.add("axolotl_variant", variants(Axolotl.Variant.class, "id", Axolotl.Variant.DEFAULT,
            (entry, variant) -> entry.addProperty("common", Reflect.<Boolean>get(Axolotl.Variant.class, "common", variant))));
        json.add("fox_variant", variants(Fox.Variant.class, "id", Fox.Variant.DEFAULT, (entry, variant) -> {}));
        json.add("horse_markings", variants(Markings.class, "id", null, (entry, markings) -> {}));
        json.add("horse_variant", variants(net.minecraft.world.entity.animal.equine.Variant.class, "id", null, (entry, variant) -> {}));
        json.add("llama_variant", variants(Llama.Variant.class, "id", Llama.Variant.DEFAULT, (entry, variant) -> {}));
        json.add("mooshroom_variant", variants(MushroomCow.Variant.class, "id", MushroomCow.Variant.DEFAULT,
            (entry, variant) -> entry.addProperty(
                "mushroom", BuiltInRegistries.BLOCK.getKey(variant.getBlockState().getBlock()).toString())));
        json.add("panda_gene", variants(Panda.Gene.class, "id", null,
            (entry, gene) -> entry.addProperty("recessive", gene.isRecessive())));
        json.add("parrot_variant", variants(Parrot.Variant.class, "id", Parrot.Variant.DEFAULT, (entry, variant) -> {}));
        json.add("rabbit_variant", variants(Rabbit.Variant.class, "id", Rabbit.Variant.DEFAULT, (entry, variant) -> {}));
        json.add("salmon_size", variants(Salmon.Variant.class, "id", Salmon.Variant.DEFAULT,
            (entry, size) -> entry.addProperty(
                "bounding_box_scale", Reflect.<Float>get(Salmon.Variant.class, "boundingBoxScale", size))));

        JsonObject patterns = variants(
            TropicalFish.Pattern.class, "packedId", TropicalFish.DEFAULT_VARIANT.pattern(), (entry, pattern) -> {});
        JsonArray common = new JsonArray();
        for (TropicalFish.Variant variant : TropicalFish.COMMON_VARIANTS) {
            JsonObject entry = new JsonObject();
            entry.addProperty("pattern", variant.pattern().getSerializedName());
            entry.addProperty("base_color", variant.baseColor().getSerializedName());
            entry.addProperty("pattern_color", variant.patternColor().getSerializedName());
            common.add(entry);
        }
        patterns.add("common_variants", common);
        json.add("tropical_fish_pattern", patterns);
        return json;
    }

    private static <T extends Enum<T>> JsonObject variants(
            Class<T> type, String idField, T defaultValue, BiConsumer<JsonObject, T> addExtras) {
        List<T> sorted = Arrays.stream(type.getEnumConstants())
            .sorted(Comparator.comparingInt(value -> Reflect.<Integer>get(type, idField, value)))
            .toList();
        JsonArray entries = new JsonArray();
        for (T value : sorted) {
            JsonObject entry = new JsonObject();
            entry.addProperty("id", Reflect.<Integer>get(type, idField, value));
            entry.addProperty("name", name(value));
            addExtras.accept(entry, value);
            entries.add(entry);
        }
        JsonObject json = new JsonObject();
        json.add("entries", entries);
        if (defaultValue != null) {
            json.addProperty("default", name(defaultValue));
        }

        T first = sorted.getFirst();
        T last = sorted.getLast();
        int end = Reflect.<Integer>get(type, idField, last) + 1;
        Object below = Reflect.call(type, "byId", null, -1);
        Object above = Reflect.call(type, "byId", null, end);
        if (below == above) {
            json.addProperty("out_of_bounds", "fallback");
            json.addProperty("fallback", name(type.cast(below)));
        } else if (below == first && above == last) {
            json.addProperty("out_of_bounds", "clamp");
        } else if (below == last && above == first) {
            json.addProperty("out_of_bounds", "wrap");
        } else {
            throw new IllegalStateException("Unknown way to handle other ids in " + type);
        }
        return json;
    }

    private static String name(Enum<?> value) {
        return value instanceof StringRepresentable named ? named.getSerializedName() : value.name().toLowerCase(Locale.ROOT);
    }
}
