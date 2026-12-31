package puffkin.extractor;

import com.google.common.hash.HashCode;
import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import com.mojang.brigadier.exceptions.CommandSyntaxException;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.component.DataComponentType;
import net.minecraft.core.component.TypedDataComponent;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.nbt.NbtOps;
import net.minecraft.nbt.Tag;
import net.minecraft.nbt.TagParser;
import net.minecraft.resources.RegistryOps;
import net.minecraft.util.HashOps;
import net.minecraft.world.item.Item;

/** The hashes that clients send instead of an item's components, for tests. */
final class ComponentHashes {
    /** How many different values of the items in the game are taken for each component. */
    private static final int VALUES_OF_ITEMS = 12;

    private static final String TEXTS = """
        "Plain"
        "ä 😀"
        {text:"Red",color:"red",bold:true,italic:false}
        {text:"All",color:"#12ab34",shadow_color:-16776961,underlined:true,strikethrough:false,obfuscated:true,insertion:"in",font:"minecraft:alt"}
        {text:"",extra:["a",{text:"b",italic:true},{text:"c",extra:["d"]}]}
        {translate:"item.minecraft.stick",with:["a",{text:"b",bold:true}]}
        {keybind:"key.jump"}
        {selector:"@p",separator:", "}
        {score:{name:"@s",objective:"kills"}}
        {text:"Link",click_event:{action:"open_url",url:"https://example.com"},hover_event:{action:"show_text",value:{text:"Hover",bold:true}}}
        {text:"Page",click_event:{action:"change_page",page:3}}
        {text:"Item",hover_event:{action:"show_item",id:"minecraft:stone",count:2,components:{"minecraft:custom_data":{a:1b},"minecraft:enchantment_glint_override":true}}}
        {text:"Pig",hover_event:{action:"show_entity",id:"minecraft:pig",uuid:[I;1,2,3,4],name:"Piggy"}}
        """;
    private static final String COLORS = """
        "white"
        "light_blue"
        """;
    private static final String PREDICATES = """
        {blocks:"minecraft:stone"}
        {blocks:"#minecraft:logs",state:{axis:"y"}}
        [{blocks:["minecraft:chest","minecraft:barrel"]},{state:{level:{min:"1",max:"3"}}}]
        """;
    private static final String SIGN = """
        {messages:["a",{text:"b",bold:true},"","d"]}
        {messages:["","","",""],filtered_messages:["x","","",""],color:"red",has_glowing_text:true}
        """;

    /** Values in SNBT, one per line. What items have by default does not have to be here. */
    private static final Map<String, String> EXAMPLES = new LinkedHashMap<>();

    static {
        put("custom_data", """
            {}
            {a:1b,b:2s,c:3,d:4L,e:1.5f,f:2.5d,g:"x",h:{i:true,j:{}}}
            {list:[1b,0b],empty:[],maps:[{a:1},{b:2}],bytes:[B;1b,0b],ints:[I;1,-2],longs:[L;3L]}
            """);
        put("item_model", """
            "stick"
            "test:a"
            """);
        put("use_effects", """
            {can_sprint:true,interact_vibrations:false,speed_multiplier:0.5f}
            """);
        put("attack_range", """
            {}
            {min_reach:1.0f,max_reach:4.0f,min_creative_reach:0.5f,max_creative_reach:6.0f,hitbox_margin:0.5f,mob_factor:0.75f}
            {min_reach:1,max_reach:3}
            """);
        put("piercing_weapon", """
            {}
            {deals_knockback:false,dismounts:true,sound:"entity.pig.ambient",hit_sound:{sound_id:"hit"}}
            """);
        put("kinetic_weapon", """
            {}
            {contact_cooldown_ticks:5,delay_ticks:3,dismount_conditions:{max_duration_ticks:7},knockback_conditions:{max_duration_ticks:8,min_speed:1.5f,min_relative_speed:2.5f},forward_movement:0.5f,damage_multiplier:2.0f}
            """);
        put("attack_animation", """
            {type:"stab",duration:9}
            {type:"none"}
            """);
        put("interact_animation", """
            {type:"stab",duration:9}
            """);
        put("can_break", """
            {blocks:"stone"}
            [{blocks:["stone"]}]
            {blocks:"#logs"}
            [{blocks:["stone","dirt"]},{blocks:"oak_log",state:{axis:"y"}}]
            """);
        put("can_place_on", """
            [{blocks:["stone"]}]
            """);
        put("fireworks", """
            {flight_duration:0b}
            {flight_duration:-56b}
            """);
        put("firework_explosion", """
            {shape:"creeper",colors:[]}
            """);
        put("custom_name", TEXTS);
        put("item_name", TEXTS);
        put("lore", """
            []
            ["Hello"]
            ["a",{text:"b",color:"gold",italic:false},{translate:"block.minecraft.stone"}]
            """);
        put("max_damage", "7");
        put("damage", "3");
        put("unbreakable", "{}");
        put("minimum_attack_charge", "0.5f");
        put("damage_type", """
            "minecraft:arrow"
            "cactus"
            """);
        put("enchantments", """
            {"minecraft:sharpness":5,"minecraft:mending":1}
            {}
            {sharpness:2}
            """);
        put("stored_enchantments", """
            {"minecraft:sharpness":5,"minecraft:mending":1}
            {sharpness:2}
            """);
        put("can_place_on", PREDICATES);
        put("can_break", PREDICATES);
        put("attribute_modifiers", """
            []
            [{type:"minecraft:armor",id:"test:a",amount:2.5d,operation:"add_value"}]
            [{type:"minecraft:scale",id:"test:b",amount:-0.5d,operation:"add_multiplied_total",slot:"mainhand",display:{type:"hidden"}},{type:"minecraft:armor",id:"test:c",amount:1d,operation:"add_multiplied_base",slot:"armor",display:{type:"override",value:{text:"x",bold:true}}}]
            [{type:"scale",id:"a",amount:1,operation:"add_value",slot:"any",display:{type:"default"}}]
            """);
        put("custom_model_data", """
            {}
            {floats:[1.0f,2.5f],flags:[true,false],strings:["a","b"],colors:[255,16711680]}
            """);
        put("tooltip_display", """
            {hide_tooltip:true}
            {hidden_components:["minecraft:lore","minecraft:damage"]}
            {}
            {hide_tooltip:false,hidden_components:["lore"]}
            """);
        put("repair_cost", "4");
        put("enchantment_glint_override", "true\nfalse");
        put("intangible_projectile", "{}");
        put("food", "{nutrition:4,saturation:2.4f,can_always_eat:true}");
        put("consumable", """
            {}
            {consume_seconds:2.0f,animation:"drink",sound:{sound_id:"test:sip",range:8.0f},has_consume_particles:false,on_consume_effects:[{type:"minecraft:apply_effects",effects:[{id:"minecraft:speed",amplifier:2b,duration:200,ambient:true,show_particles:false}],probability:0.5f},{type:"minecraft:remove_effects",effects:"minecraft:poison"},{type:"minecraft:clear_all_effects"},{type:"minecraft:teleport_randomly",diameter:8.0f},{type:"minecraft:play_sound",sound:"minecraft:entity.pig.ambient"}]}
            {sound:"entity.pig.ambient",on_consume_effects:[{type:"apply_effects",effects:[{id:"speed"},{id:"poison",amplifier:-56b,duration:5}]},{type:"teleport_randomly"},{type:"remove_effects",effects:["speed","poison"]}]}
            """);
        put("use_remainder", """
            {id:"minecraft:bowl"}
            {id:"minecraft:stone",count:3,components:{"minecraft:custom_data":{a:1b},"minecraft:unbreakable":{},"!minecraft:lore":{}}}
            "bowl"
            """);
        put("use_cooldown", """
            {seconds:1.5f}
            {seconds:1.5f,cooldown_group:"test:group"}
            {seconds:1,cooldown_group:"group"}
            """);
        put("damage_resistant", """
            {types:"#minecraft:is_fire"}
            {types:["minecraft:arrow","minecraft:fall"]}
            {types:"cactus"}
            {types:"#is_fire"}
            """);
        put("tool", """
            {rules:[]}
            {rules:[{blocks:"minecraft:stone",speed:3.0f,correct_for_drops:true},{blocks:"#minecraft:logs",correct_for_drops:false}],default_mining_speed:2.0f,damage_per_block:2,can_destroy_blocks_in_creative:false}
            """);
        put("weapon", "{item_damage_per_attack:2,disable_blocking_for_seconds:5.0f}");
        put("enchantable", "{value:10}");
        put("equippable", """
            {slot:"head"}
            {slot:"body",equip_sound:"minecraft:entity.pig.ambient",asset_id:"test:a",camera_overlay:"test:o",allowed_entities:["minecraft:pig","minecraft:cow"],dispensable:false,swappable:false,damage_on_hurt:false,equip_on_interact:true,can_be_sheared:true,shearing_sound:{sound_id:"test:snip"}}
            {slot:"feet",asset_id:"a",camera_overlay:"o",allowed_entities:"pig",equip_sound:"entity.pig.ambient",shearing_sound:"entity.pig.ambient"}
            {slot:"saddle",allowed_entities:"#skeletons"}
            """);
        put("repairable", """
            {items:"minecraft:stick"}
            {items:["minecraft:stick","minecraft:stone"]}
            {items:"#minecraft:planks"}
            {items:"stick"}
            """);
        put("glider", "{}");
        put("tooltip_style", """
            "test:style"
            "style"
            """);
        put("death_protection", """
            {}
            {death_effects:[{type:"minecraft:clear_all_effects"}]}
            """);
        put("blocks_attacks", """
            {}
            {block_delay_seconds:0.25f,disable_cooldown_scale:0.5f,damage_reductions:[{type:"#minecraft:is_fire",horizontal_blocking_angle:45.0f,base:1.0f,factor:0.5f},{base:0.0f,factor:1.0f}],item_damage:{threshold:3.0f,base:1.0f,factor:1.0f},bypassed_by:"#minecraft:bypasses_shield",block_sound:"minecraft:item.shield.block",disabled_sound:"minecraft:item.shield.break"}
            """);
        put("villager_food", "{nutrition:4}");
        put("dye", COLORS);
        put("dyed_color", """
            1193046
            [1.0f,0.5f,0.0f]
            """);
        put("map_id", "10");
        put("map_decorations", """
            {a:{type:"minecraft:player",x:1.5d,z:-2.0d,rotation:90.0f}}
            {a:{type:"player",x:1,z:2,rotation:3}}
            """);
        put("charged_projectiles", """
            []
            [{id:"minecraft:arrow"},{id:"minecraft:firework_rocket",components:{"minecraft:fireworks":{flight_duration:2b}}}]
            ["arrow"]
            """);
        put("bundle_contents", """
            []
            [{id:"minecraft:stick",count:5},{id:"minecraft:stone",components:{"minecraft:lore":["a"]}}]
            """);
        put("potion_contents", """
            {}
            {potion:"minecraft:swiftness"}
            {potion:"minecraft:healing",custom_color:255,custom_effects:[{id:"minecraft:speed",duration:100,show_icon:false,hidden_effect:{id:"minecraft:speed",duration:200}},{id:"minecraft:poison",amplifier:1b,duration:-1}],custom_name:"mine"}
            "swiftness"
            {potion:"swiftness",custom_effects:[{id:"speed",show_particles:false}]}
            """);
        put("potion_duration_scale", "0.25f");
        put("suspicious_stew_effects", """
            []
            [{id:"minecraft:speed"},{id:"minecraft:poison",duration:7}]
            [{id:"speed",duration:160}]
            """);
        put("writable_book_content", """
            {}
            {pages:["a",{raw:"b"}]}
            """);
        put("written_book_content", """
            {title:"T",author:"A"}
            {title:{raw:"T"},author:"A",generation:2,pages:["a",{raw:{text:"b",bold:true}},{text:"d",color:"red"}],resolved:true}
            """);
        put("trim", """
            {material:"minecraft:gold",pattern:"minecraft:coast"}
            {material:"gold",pattern:"coast"}
            """);
        put("debug_stick_state", "{\"minecraft:oak_log\":\"axis\"}");
        put("entity_data", """
            {id:"minecraft:pig",Glowing:1b,Health:3.0f,Tags:["a"]}
            {id:"pig"}
            """);
        put("bucket_entity_data", "{NoAI:1b,Health:3.0f,Age:5}");
        put("block_entity_data", """
            {id:"minecraft:chest",a:1b,Items:[{Slot:0b,id:"minecraft:stone",count:1}]}
            {id:"chest"}
            """);
        put("instrument", """
            "minecraft:ponder_goat_horn"
            "ponder_goat_horn"
            """);
        put("provides_trim_material", """
            "minecraft:gold"
            "gold"
            """);
        put("ominous_bottle_amplifier", "3");
        put("jukebox_playable", """
            "minecraft:cat"
            "cat"
            """);
        put("provides_banner_patterns", """
            "#minecraft:pattern_item/globe"
            "#pattern_item/globe"
            """);
        put("recipes", """
            ["minecraft:stick","test:a"]
            ["stick"]
            """);
        put("lodestone_tracker", """
            {}
            {target:{dimension:"minecraft:the_nether",pos:[I;1,-2,3]},tracked:false}
            {target:{dimension:"overworld",pos:[I;1,2,3]}}
            """);
        String explosion = "{shape:\"star\",colors:[I;255,16711680],fade_colors:[I;1],has_trail:true,has_twinkle:true}";
        put("firework_explosion", "{shape:\"small_ball\"}\n" + explosion);
        put("fireworks", "{}\n{flight_duration:3b,explosions:[{shape:\"burst\"}," + explosion + "]}");
        put("profile", """
            "Steve"
            {}
            {name:"Alex",id:[I;1,2,3,4]}
            {name:"Alex",id:[I;1,2,3,4],properties:[{name:"textures",value:"dmFsdWU=",signature:"c2ln"},{name:"other",value:"dg=="}]}
            {texture:"test:skin",cape:"test:cape",model:"slim"}
            {texture:"skin"}
            """);
        put("note_block_sound", """
            "test:sound"
            "sound"
            """);
        put("banner_patterns", """
            []
            [{pattern:"minecraft:creeper",color:"red"},{pattern:"minecraft:globe",color:"light_blue"}]
            [{pattern:"creeper",color:"red"}]
            """);
        put("pot_decorations", """
            {}
            {back:{id:"minecraft:brick"},left:{id:"minecraft:angler_pottery_sherd",components:{"minecraft:custom_data":{a:1b}}},front:{id:"minecraft:brick",count:1}}
            {back:"brick"}
            """);
        put("container", """
            []
            [{slot:0,item:{id:"minecraft:stone",count:2}},{slot:13,item:{id:"minecraft:stick",components:{"minecraft:custom_name":{text:"x",bold:true},"minecraft:custom_data":{a:1b}}}}]
            [{slot:1,item:"stone"}]
            """);
        put("block_state", "{axis:\"y\",lit:\"true\"}");
        put("bees", """
            []
            [{entity_data:{id:"minecraft:bee",HasNectar:1b},ticks_in_hive:5,min_ticks_in_hive:600}]
            """);
        put("sulfur_cube_content", """
            {id:"minecraft:stone"}
            {id:"stone",count:1}
            """);
        put("lock", """
            {}
            {items:"minecraft:stick",count:{min:1},components:{"minecraft:custom_name":"Key"},predicates:{"minecraft:damage":{damage:{max:4}}}}
            """);
        put("container_loot", """
            {loot_table:"minecraft:chests/igloo_chest"}
            {loot_table:"minecraft:chests/igloo_chest",seed:5L}
            {loot_table:"chests/igloo_chest",seed:0}
            """);
        put("break_sound", """
            "minecraft:entity.pig.ambient"
            {sound_id:"test:crack"}
            {sound_id:"test:crack",range:4.0f}
            "entity.pig.ambient"
            {sound_id:"crack"}
            """);
        put("mob_visibility", """
            {targeting_entity_types:"minecraft:pig",visibility:0.5f}
            {targeting_entity_types:["pig"],visibility:1}
            {targeting_entity_types:"#skeletons",visibility:0.25f}
            """);
        put("sign_text_front", SIGN);
        put("sign_text_back", SIGN);
        put("waxed", "{}");
        for (String color : List.of("base_color", "wolf/collar", "tropical_fish/base_color", "tropical_fish/pattern_color",
            "cat/collar", "sheep/color", "shulker/color", "cushion/color")) {
            put(color, COLORS);
        }
        put("villager/variant", """
            "minecraft:taiga"
            "plains"
            """);
        put("wolf/variant", """
            "minecraft:pale"
            "pale"
            """);
        put("wolf/sound_variant", "\"minecraft:classic\"");
        put("fox/variant", "\"snow\"");
        put("salmon/size", "\"large\"");
        put("parrot/variant", "\"blue\"");
        put("tropical_fish/pattern", "\"kob\"");
        put("mooshroom/variant", "\"brown\"");
        put("rabbit/variant", "\"evil\"");
        put("pig/variant", """
            "minecraft:cold"
            "cold"
            """);
        put("pig/sound_variant", "\"minecraft:classic\"");
        put("cow/variant", """
            "minecraft:warm"
            "cold"
            """);
        put("cow/sound_variant", "\"minecraft:classic\"");
        put("chicken/variant", """
            "minecraft:warm"
            "cold"
            """);
        put("chicken/sound_variant", "\"minecraft:classic\"");
        put("zombie_nautilus/variant", "\"minecraft:warm\"");
        put("frog/variant", """
            "minecraft:warm"
            "warm"
            """);
        put("horse/variant", "\"gray\"");
        put("painting/variant", """
            "minecraft:kebab"
            "kebab"
            """);
        put("llama/variant", "\"brown\"");
        put("axolotl/variant", "\"cyan\"");
        put("cat/variant", """
            "minecraft:tabby"
            "tabby"
            """);
        put("cat/sound_variant", "\"minecraft:classic\"");
    }

    private ComponentHashes() {}

    private static void put(String component, String values) {
        EXAMPLES.put("minecraft:" + component, values);
    }

    static JsonObject extract(RegistryAccess registries) throws CommandSyntaxException {
        RegistryOps<Tag> nbt = registries.createSerializationContext(NbtOps.INSTANCE);
        RegistryOps<HashCode> hash = registries.createSerializationContext(HashOps.CRC32C_INSTANCE);
        TagParser<Tag> parser = TagParser.create(nbt);
        JsonObject json = new JsonObject();
        for (DataComponentType<?> type : BuiltInRegistries.DATA_COMPONENT_TYPE) {
            if (type.isTransient()) {
                continue;
            }
            String name = BuiltInRegistries.DATA_COMPONENT_TYPE.getKey(type).toString();
            // The same value can be written in several ways
            Map<String, TypedDataComponent<?>> values = new LinkedHashMap<>();
            for (String line : EXAMPLES.getOrDefault(name, "").lines().toList()) {
                values.put(line, parse(type, nbt, parser.parseFully(line), name));
            }
            BuiltInRegistries.ITEM.stream()
                .map(Item::components)
                .map(components -> components.getTyped(type))
                .filter(component -> component != null)
                .distinct()
                .limit(VALUES_OF_ITEMS)
                .forEach(value -> values.put(value.encodeValue(nbt).getOrThrow().toString(), value));
            if (values.isEmpty()) {
                throw new IllegalStateException("No value for " + name);
            }
            JsonArray entries = new JsonArray();
            values.forEach((written, value) -> {
                JsonObject entry = new JsonObject();
                entry.addProperty("written", written);
                entry.addProperty("saved", value.encodeValue(nbt).getOrThrow().toString());
                entry.addProperty("hash", value.encodeValue(hash).getOrThrow().asInt());
                entries.add(entry);
            });
            json.add(name, entries);
        }
        return json;
    }

    private static <T> TypedDataComponent<T> parse(DataComponentType<T> type, RegistryOps<Tag> ops, Tag value, String name) {
        T parsed = type.codecOrThrow().parse(ops, value)
            .getOrThrow(error -> new IllegalArgumentException(name + " " + value + ": " + error));
        return new TypedDataComponent<>(type, parsed);
    }
}
