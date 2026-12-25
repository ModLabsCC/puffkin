package puffkin.extractor;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.mojang.serialization.JsonOps;
import java.util.Map;
import java.util.Optional;
import net.minecraft.core.Holder;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.component.DataComponentMap;
import net.minecraft.core.component.DataComponentType;
import net.minecraft.core.particles.ParticleTypes;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.resources.Identifier;
import net.minecraft.resources.RegistryOps;
import net.minecraft.sounds.SoundEvent;
import net.minecraft.util.CommonColors;
import net.minecraft.world.effect.MobEffect;
import net.minecraft.world.effect.MobEffectInstance;
import net.minecraft.world.entity.ai.attributes.Attribute;
import net.minecraft.world.entity.ai.attributes.RangedAttribute;
import net.minecraft.world.inventory.SlotRanges;
import net.minecraft.world.item.DyeColor;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStackTemplate;
import net.minecraft.world.item.alchemy.Potion;
import net.minecraft.world.item.component.FireworkExplosion;
import net.minecraft.world.level.block.SuspiciousEffectHolder;
import net.minecraft.world.level.material.MapColor;

/** Items with their default components, and the effects, attributes and colours that items use. */
final class Items {
    private Items() {}

    static void extract(RegistryAccess registries, Map<String, JsonElement> files) {
        files.put("items.json", items(registries.createSerializationContext(JsonOps.INSTANCE)));
        files.put("data_component.json", components());
        files.put("attributes.json", attributes());
        files.put("effect.json", effects());
        files.put("potion.json", potions());
        files.put("suspicious_effects.json", suspiciousEffects());
        files.put("dye_colors.json", dyeColors());
        files.put("slot_ranges.json", slotRanges());
    }

    private static JsonObject items(RegistryOps<JsonElement> ops) {
        JsonObject json = new JsonObject();
        for (Item item : BuiltInRegistries.ITEM) {
            JsonObject entry = new JsonObject();
            entry.addProperty("id", BuiltInRegistries.ITEM.getId(item));
            if (item.getCraftingRemainder() != null) {
                entry.add("crafting_remainder", ItemStackTemplate.CODEC.encodeStart(ops, item.getCraftingRemainder()).getOrThrow());
            }
            DataComponentMap persistent = item.components().filter(type -> !type.isTransient());
            // The map has another order in every run
            JsonObject components = new JsonObject();
            DataComponentMap.CODEC.encodeStart(ops, persistent).getOrThrow().getAsJsonObject().entrySet().stream()
                .sorted(Map.Entry.comparingByKey())
                .forEach(component -> components.add(component.getKey(), component.getValue()));
            entry.add("components", components);
            json.add(BuiltInRegistries.ITEM.getKey(item).getPath(), entry);
        }
        return json;
    }

    private static JsonObject components() {
        JsonObject json = new JsonObject();
        for (DataComponentType<?> type : BuiltInRegistries.DATA_COMPONENT_TYPE) {
            JsonObject entry = new JsonObject();
            entry.addProperty("id", BuiltInRegistries.DATA_COMPONENT_TYPE.getId(type));
            entry.addProperty("persistent", !type.isTransient());
            entry.addProperty("ignore_swap_animation", type.ignoreSwapAnimation());
            json.add(BuiltInRegistries.DATA_COMPONENT_TYPE.getKey(type).toString(), entry);
        }
        return json;
    }

    private static JsonObject attributes() {
        JsonObject json = new JsonObject();
        for (Attribute attribute : BuiltInRegistries.ATTRIBUTE) {
            RangedAttribute ranged = (RangedAttribute) attribute;
            JsonObject entry = new JsonObject();
            entry.addProperty("id", BuiltInRegistries.ATTRIBUTE.getId(attribute));
            entry.addProperty("default_value", ranged.getDefaultValue());
            entry.addProperty("min_value", ranged.getMinValue());
            entry.addProperty("max_value", ranged.getMaxValue());
            entry.addProperty("client_syncable", ranged.isClientSyncable());
            json.add(BuiltInRegistries.ATTRIBUTE.getKey(attribute).getPath(), entry);
        }
        return json;
    }

    private static JsonObject effects() {
        JsonObject json = new JsonObject();
        BuiltInRegistries.MOB_EFFECT.listElements().forEach(holder -> {
            MobEffect effect = holder.value();
            JsonObject entry = new JsonObject();
            entry.addProperty("id", BuiltInRegistries.MOB_EFFECT.getId(effect));
            entry.addProperty("category", effect.getCategory().name());
            entry.addProperty("color", effect.getColor());
            entry.addProperty("instantaneous", effect.isInstantaneous());
            if (effect.getBlendInDurationTicks() != 0) {
                entry.addProperty("fade_in_ticks", effect.getBlendInDurationTicks());
            }
            if (effect.getBlendOutDurationTicks() != 0) {
                entry.addProperty("fade_out_ticks", effect.getBlendOutDurationTicks());
            }
            if (effect.getBlendOutAdvanceTicks() != 0) {
                entry.addProperty("fade_out_threshold_ticks", effect.getBlendOutAdvanceTicks());
            }
            entry.addProperty("translation_key", effect.getDescriptionId());
            var particle = effect.createParticleOptions(new MobEffectInstance(holder)).getType();
            if (particle != ParticleTypes.ENTITY_EFFECT) {
                entry.addProperty("particle", BuiltInRegistries.PARTICLE_TYPE.getKey(particle).toString());
            }
            Reflect.<Optional<SoundEvent>>get(MobEffect.class, "soundOnAdded", effect)
                .ifPresent(sound -> entry.addProperty("apply_sound", sound.location().toString()));

            Map<Holder<Attribute>, ?> templates = Reflect.get(MobEffect.class, "attributeModifiers", effect);
            JsonArray modifiers = new JsonArray();
            BuiltInRegistries.ATTRIBUTE.listElements().filter(templates::containsKey).forEach(attribute -> {
                Object template = templates.get(attribute);
                JsonObject modifier = new JsonObject();
                modifier.addProperty("id", Reflect.<Identifier>get(template.getClass(), "id", template).toString());
                modifier.addProperty("amount", Reflect.<Double>get(template.getClass(), "amount", template));
                modifier.addProperty("operation",
                    Reflect.<net.minecraft.world.entity.ai.attributes.AttributeModifier.Operation>get(
                        template.getClass(), "operation", template).getSerializedName());
                modifier.addProperty("attribute", attribute.key().identifier().getPath());
                modifiers.add(modifier);
            });
            entry.add("attribute_modifiers", modifiers);
            json.add(holder.key().identifier().getPath(), entry);
        });
        return json;
    }

    private static JsonObject potions() {
        JsonObject json = new JsonObject();
        for (Potion potion : BuiltInRegistries.POTION) {
            JsonObject entry = new JsonObject();
            entry.addProperty("id", BuiltInRegistries.POTION.getId(potion));
            entry.addProperty("base_name", potion.name());
            entry.add("effects", MobEffectInstance.CODEC.listOf().encodeStart(JsonOps.INSTANCE, potion.getEffects()).getOrThrow());
            json.add(BuiltInRegistries.POTION.getKey(potion).getPath(), entry);
        }
        return json;
    }

    private static JsonObject suspiciousEffects() {
        JsonObject json = new JsonObject();
        for (Item item : BuiltInRegistries.ITEM) {
            SuspiciousEffectHolder holder = SuspiciousEffectHolder.tryGet(item);
            if (holder == null) {
                continue;
            }
            JsonArray effects = new JsonArray();
            holder.getSuspiciousEffects().effects().forEach(effect -> {
                JsonObject entry = new JsonObject();
                entry.addProperty("id", effect.effect().unwrapKey().orElseThrow().identifier().toString());
                entry.addProperty("duration", effect.duration());
                effects.add(entry);
            });
            json.add(BuiltInRegistries.ITEM.getKey(item).getPath(), effects);
        }
        return json;
    }

    private static JsonArray dyeColors() {
        JsonArray json = new JsonArray();
        for (DyeColor color : DyeColor.VALUES) {
            JsonObject entry = new JsonObject();
            entry.addProperty("id", color.getId());
            entry.addProperty("name", color.getName());
            entry.addProperty("map_color_id", MapColor.DYE_TO_DEFAULT_COLOR.pick(color).id);
            entry.addProperty("terracotta_color_id", MapColor.DYE_TO_TERRACOTTA_COLOR.pick(color).id);
            entry.addProperty("texture_diffuse_color", rgb(CommonColors.TEXTURE_TINT_COLORS.pick(color)));
            entry.addProperty("firework_color", rgb(FireworkExplosion.DEFAULT_COLOR_TINTS.pick(color)));
            json.add(entry);
        }
        return json;
    }

    private static int rgb(int argb) {
        return argb & 0xFFFFFF;
    }

    private static JsonObject slotRanges() {
        JsonObject json = new JsonObject();
        SlotRanges.allNames().forEach(name -> {
            JsonArray slots = new JsonArray();
            SlotRanges.nameToIds(name).slots().forEach(slots::add);
            json.add(name, slots);
        });
        return json;
    }
}
