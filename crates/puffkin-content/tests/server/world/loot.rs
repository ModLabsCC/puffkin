use crate::test_support::world;
use puffkin_core::entity::Entity;
use puffkin_core::entity::mob::Mob;
use puffkin_core::entity::mob::cube_mob::CubeMob;
use puffkin_core::world::loot::{
    LootContextParameters, generate_dynamic_loot_with_context, get_loot_table,
};
use puffkin_data::chicken_variant::ChickenVariant;
use puffkin_data::entity::EntityType;
use puffkin_data::entity_variant::MooshroomVariant;
use puffkin_data::frog_variant::FrogVariant;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_mobs::mob::magma_cube::MagmaCubeEntity;
use puffkin_mobs::passive::chicken::ChickenEntity;
use puffkin_mobs::passive::frog::FrogEntity;
use puffkin_mobs::passive::mooshroom::MooshroomEntity;
use puffkin_mobs::passive::sheep::SheepEntity;
use puffkin_util::loot_table::parser::parse_loot_table;
use puffkin_util::math::vector3::Vector3;

fn assert_drops(
    key: &str,
    json: &str,
    params: &LootContextParameters<'_>,
    expected: &[(&Item, u8)],
) {
    let dynamic = parse_loot_table(json).unwrap();
    let static_table = get_loot_table(key).unwrap();
    for seed in 0..16 {
        for drops in [
            static_table.generate_loot_with_context(seed, params),
            generate_dynamic_loot_with_context(&dynamic, seed, params),
        ] {
            assert_eq!(drops.len(), expected.len(), "{key}, seed {seed}");
            for (stack, (item, count)) in drops.iter().zip(expected) {
                assert_eq!(stack.item, *item, "{key}, seed {seed}");
                assert_eq!(stack.item_count, *count, "{key}, seed {seed}");
            }
        }
    }
}

#[tokio::test]
async fn component_predicates_select_chicken_and_mooshroom_variants() {
    let folder = tempfile::tempdir().unwrap();
    let world = world(&folder);
    let chicken = ChickenEntity::new(Entity::new(
        world.clone(),
        Vector3::default(),
        &EntityType::CHICKEN,
    ));
    for (variant, item) in [
        (ChickenVariant::Temperate, &Item::EGG),
        (ChickenVariant::Warm, &Item::BROWN_EGG),
        (ChickenVariant::Cold, &Item::BLUE_EGG),
    ] {
        chicken.set_variant(variant);
        let params = LootContextParameters {
            world: Some(&world),
            this_entity: Some(chicken.as_ref()),
            ..Default::default()
        };
        assert_drops(
            "gameplay/chicken_lay",
            include_str!(
                "../../../../../assets/datapack/data/minecraft/loot_table/gameplay/chicken_lay.json"
            ),
            &params,
            &[(item, 1)],
        );
    }
    let mooshroom = MooshroomEntity::new(Entity::new(
        world.clone(),
        Vector3::default(),
        &EntityType::MOOSHROOM,
    ));
    for (variant, item) in [
        (MooshroomVariant::Red, &Item::RED_MUSHROOM),
        (MooshroomVariant::Brown, &Item::BROWN_MUSHROOM),
    ] {
        mooshroom.set_variant(variant);
        let params = LootContextParameters {
            world: Some(&world),
            this_entity: Some(mooshroom.as_ref()),
            ..Default::default()
        };
        assert_drops(
            "shearing/mooshroom",
            include_str!(
                "../../../../../assets/datapack/data/minecraft/loot_table/shearing/mooshroom.json"
            ),
            &params,
            &[(item, 1); 5],
        );
    }
}

#[tokio::test]
async fn chicken_variant_set_and_nbt_roundtrip() {
    let folder = tempfile::tempdir().unwrap();
    let world = world(&folder);
    let chicken = ChickenEntity::new(Entity::new(
        world.clone(),
        Vector3::default(),
        &EntityType::CHICKEN,
    ));
    chicken.mob_set_variant_name("warm");
    assert_eq!(
        chicken.variant.load(std::sync::atomic::Ordering::Relaxed),
        ChickenVariant::Warm.id()
    );

    let mut nbt = puffkin_nbt::compound::NbtCompound::new();
    chicken.mob_write_nbt(&mut nbt);
    assert_eq!(nbt.get_string("variant"), Some("minecraft:warm"));

    let chicken2 = ChickenEntity::new(Entity::new(world, Vector3::default(), &EntityType::CHICKEN));
    chicken2.mob_read_nbt(&nbt);
    assert_eq!(
        chicken2.variant.load(std::sync::atomic::Ordering::Relaxed),
        ChickenVariant::Warm.id()
    );
}

#[tokio::test]
async fn component_predicates_use_the_current_entity_color() {
    let folder = tempfile::tempdir().unwrap();
    let world = world(&folder);
    let sheep = SheepEntity::new(Entity::new(
        world.clone(),
        Vector3::default(),
        &EntityType::SHEEP,
    ));
    let dynamic = parse_loot_table(include_str!(
        "../../../../../assets/datapack/data/minecraft/loot_table/entities/sheep.json"
    ))
    .unwrap();
    let table = get_loot_table("entities/sheep").unwrap();
    for color in 0..16 {
        sheep.set_color(color);
        let wool_name = format!(
            "{}_wool",
            puffkin_data::dye_color::DyeColor::from(color).name()
        );
        let wool = Item::from_registry_key(&wool_name).unwrap();
        {
            let params = LootContextParameters {
                world: Some(&world),
                this_entity: Some(sheep.as_ref()),
                ..Default::default()
            };
            for seed in 0..8 {
                for drops in [
                    table.generate_loot_with_context(seed, &params),
                    generate_dynamic_loot_with_context(&dynamic, seed, &params),
                ] {
                    let wool_drops: Vec<_> = drops
                        .iter()
                        .filter(|stack| stack.item != &Item::MUTTON)
                        .collect();
                    assert_eq!(wool_drops.len(), 1);
                    assert!(
                        wool_drops
                            .iter()
                            .all(|stack| stack.item == wool && stack.item_count == 1)
                    );
                    assert!(
                        drops.iter().any(|stack| stack.item == &Item::MUTTON
                            && (1..=2).contains(&stack.item_count))
                    );
                }
            }
        }
    }
}

#[tokio::test]
async fn damage_source_predicates_use_the_attackers_components() {
    let folder = tempfile::tempdir().unwrap();
    let world = world(&folder);
    let cube = MagmaCubeEntity::new(Entity::new(
        world.clone(),
        Vector3::default(),
        &EntityType::MAGMA_CUBE,
    ));
    let frog = FrogEntity::new(Entity::new(
        world.clone(),
        Vector3::default(),
        &EntityType::FROG,
    ));
    let json = include_str!(
        "../../../../../assets/datapack/data/minecraft/loot_table/entities/magma_cube.json"
    );
    for size in [1, 2] {
        cube.set_size(size, true);
        for (variant, light) in [
            (FrogVariant::Temperate, &Item::OCHRE_FROGLIGHT),
            (FrogVariant::Warm, &Item::PEARLESCENT_FROGLIGHT),
            (FrogVariant::Cold, &Item::VERDANT_FROGLIGHT),
        ] {
            frog.set_variant(variant);
            let params = LootContextParameters {
                world: Some(&world),
                this_entity: Some(cube.as_ref()),
                killer_entity: Some(frog.as_ref()),
                ..Default::default()
            };
            assert_drops("entities/magma_cube", json, &params, &[(light, 1)]);
        }
    }
}

#[tokio::test]
async fn enchanted_count_uses_the_attackers_allowed_equipment_and_float_rounding() {
    use puffkin_data::{Enchantment, data_component_impl::EquipmentSlot};
    let folder = tempfile::tempdir().unwrap();
    let world = world(&folder);
    let attacker = SheepEntity::new(Entity::new(world, Vector3::default(), &EntityType::SHEEP));
    let mut sword = ItemStack::new(1, &Item::DIAMOND_SWORD);
    sword.add_enchantment(&Enchantment::LOOTING, 3);
    attacker
        .mob_entity
        .living_entity
        .entity_equipment
        .lock()
        .unwrap()
        .put(&EquipmentSlot::MAIN_HAND, sword);
    let mut helmet = ItemStack::new(1, &Item::DIAMOND_HELMET);
    helmet.add_enchantment(&Enchantment::LOOTING, 10);
    attacker
        .mob_entity
        .living_entity
        .entity_equipment
        .lock()
        .unwrap()
        .put(&EquipmentSlot::HEAD, helmet);
    let mut tool = ItemStack::new(1, &Item::DIAMOND_PICKAXE);
    tool.add_enchantment(&Enchantment::FORTUNE, 10);
    let params = LootContextParameters {
        killer_entity: Some(attacker.as_ref()),
        tool: Some(tool),
        ..Default::default()
    };
    let table = parse_loot_table(r#"{"pools":[{"entries":[{"type":"minecraft:item","name":"minecraft:diamond","modifier":[{"type":"minecraft:set_count","count":0},{"type":"minecraft:enchanted_count_increase","enchantment":"minecraft:looting","count":{"type":"minecraft:uniform","min":0.0,"max":1.0}}]}]}]}"#).unwrap();
    let mut bins = [0; 4];
    // The shift spreads the first numbers of the seeds.
    for seed in (0..4096i64).map(|seed| seed << 36) {
        let drops = generate_dynamic_loot_with_context(&table, seed, &params);
        let count = drops
            .first()
            .map_or(0, |stack| usize::from(stack.item_count));
        bins[count] += 1;
    }
    assert!(
        (500..900).contains(&bins[0]) && (500..900).contains(&bins[3]),
        "{bins:?}"
    );
    assert!(
        (1150..1600).contains(&bins[1]) && (1150..1600).contains(&bins[2]),
        "{bins:?}"
    );
    for (base, count, limit, expected) in [(0, 0.5, 0, 2), (0, 0.5, 1, 1), (-2, 1.0, 0, 3)] {
        let json = format!(
            r#"{{"pools":[{{"entries":[{{"type":"minecraft:item","name":"minecraft:diamond","modifier":[{{"type":"minecraft:set_count","count":{base}}},{{"type":"minecraft:enchanted_count_increase","enchantment":"minecraft:looting","count":{count},"limit":{limit}}}]}}]}}]}}"#
        );
        let table = parse_loot_table(&json).unwrap();
        let drops = generate_dynamic_loot_with_context(&table, 0, &params);
        assert_eq!(drops[0].item_count, expected);
        assert!(
            generate_dynamic_loot_with_context(
                &table,
                0,
                &LootContextParameters {
                    tool: params.tool.clone(),
                    ..Default::default()
                }
            )
            .iter()
            .all(|stack| stack.item_count == base.max(0) as u8)
        );
    }
    attacker
        .mob_entity
        .living_entity
        .entity_equipment
        .lock()
        .unwrap()
        .equipment
        .get_mut(&EquipmentSlot::MAIN_HAND)
        .unwrap()
        .item_count = 0;
    assert!(generate_dynamic_loot_with_context(&table, 0, &params).is_empty());
}

#[tokio::test]
async fn component_predicates_do_not_discard_the_existing_fire_condition() {
    let folder = tempfile::tempdir().unwrap();
    let world = world(&folder);
    let chicken = ChickenEntity::new(Entity::new(world, Vector3::default(), &EntityType::CHICKEN));
    let table = parse_loot_table(r#"{"pools":[{"entries":[{"type":"minecraft:alternatives","children":[{"type":"minecraft:item","name":"minecraft:diamond","condition":{"type":"minecraft:entity_properties","entity":"this","predicate":{"minecraft:flags":{"is_on_fire":true},"minecraft:components":{"minecraft:chicken/variant":"minecraft:warm"}}}},{"type":"minecraft:item","name":"minecraft:stone"}]}]}]}"#).unwrap();
    for (variant, on_fire, expected) in [
        (ChickenVariant::Warm, false, &Item::STONE),
        (ChickenVariant::Warm, true, &Item::DIAMOND),
        (ChickenVariant::Cold, true, &Item::STONE),
    ] {
        chicken.set_variant(variant);
        let params = LootContextParameters {
            this_entity: Some(chicken.as_ref()),
            is_on_fire: Some(on_fire),
            ..Default::default()
        };
        assert_eq!(
            generate_dynamic_loot_with_context(&table, 0, &params)[0].item,
            expected
        );
    }
}

#[tokio::test]
async fn random_chance_with_looting_respects_level_and_multiplier() {
    use puffkin_data::{Enchantment, data_component_impl::EquipmentSlot};

    let folder = tempfile::tempdir().unwrap();
    let world = world(&folder);
    let attacker = SheepEntity::new(Entity::new(world, Vector3::default(), &EntityType::SHEEP));
    let mut sword = ItemStack::new(1, &Item::DIAMOND_SWORD);
    sword.add_enchantment(&Enchantment::LOOTING, 2);
    attacker
        .mob_entity
        .living_entity
        .entity_equipment
        .lock()
        .unwrap()
        .put(&EquipmentSlot::MAIN_HAND, sword);

    let json = r#"{"pools":[{"entries":[{"type":"minecraft:item","name":"minecraft:diamond","conditions":[{"condition":"minecraft:random_chance_with_looting","chance":0.0,"looting_multiplier":0.5}]}]}]}"#;
    let table = parse_loot_table(json).unwrap();

    let no_looting_params = LootContextParameters::default();
    let drops = generate_dynamic_loot_with_context(&table, 0, &no_looting_params);
    assert!(drops.is_empty());

    let looting_params = LootContextParameters {
        killer_entity: Some(attacker.as_ref()),
        ..Default::default()
    };
    let drops = generate_dynamic_loot_with_context(&table, 0, &looting_params);
    assert_eq!(drops.len(), 1);
    assert_eq!(drops[0].item, &Item::DIAMOND);
}

#[tokio::test]
async fn entity_properties_evaluates_flags_distance_and_type_specific() {
    use std::sync::atomic::Ordering;

    let folder = tempfile::tempdir().unwrap();
    let world = world(&folder);
    let sheep = SheepEntity::new(Entity::new(
        world.clone(),
        Vector3::default(),
        &EntityType::SHEEP,
    ));
    let cube = MagmaCubeEntity::new(Entity::new(
        world,
        Vector3::new(10.0, 0.0, 0.0),
        &EntityType::MAGMA_CUBE,
    ));
    cube.set_size(4, false);

    // Test flags: is_sneaking
    sheep
        .mob_entity
        .living_entity
        .entity
        .sneaking
        .store(true, Ordering::Relaxed);
    let sneaking_json = r#"{"pools":[{"entries":[{"type":"minecraft:item","name":"minecraft:diamond","conditions":[{"condition":"minecraft:entity_properties","entity":"this","predicate":{"flags":{"is_sneaking":true}}}]}]}]}"#;
    let table_sneaking = parse_loot_table(sneaking_json).unwrap();
    let params_sheep = LootContextParameters {
        this_entity: Some(sheep.as_ref()),
        ..Default::default()
    };
    assert_eq!(
        generate_dynamic_loot_with_context(&table_sneaking, 0, &params_sheep).len(),
        1
    );

    sheep
        .mob_entity
        .living_entity
        .entity
        .sneaking
        .store(false, Ordering::Relaxed);
    assert!(generate_dynamic_loot_with_context(&table_sneaking, 0, &params_sheep).is_empty());

    // Test distance: horizontal
    let dist_json = r#"{"pools":[{"entries":[{"type":"minecraft:item","name":"minecraft:diamond","conditions":[{"condition":"minecraft:entity_properties","entity":"this","predicate":{"distance":{"horizontal":{"min":9.0,"max":11.0}}}}]}]}]}"#;
    let table_dist = parse_loot_table(dist_json).unwrap();
    let params_cube = LootContextParameters {
        this_entity: Some(cube.as_ref()),
        position: Some(Vector3::default()),
        ..Default::default()
    };
    assert_eq!(
        generate_dynamic_loot_with_context(&table_dist, 0, &params_cube).len(),
        1
    );

    // Test type_specific: cube_mob size
    let size_json = r#"{"pools":[{"entries":[{"type":"minecraft:item","name":"minecraft:diamond","conditions":[{"condition":"minecraft:entity_properties","entity":"this","predicate":{"type_specific":{"type":"minecraft:slime","size":4}}}]}]}]}"#;
    let table_size = parse_loot_table(size_json).unwrap();
    assert_eq!(
        generate_dynamic_loot_with_context(&table_size, 0, &params_cube).len(),
        1
    );

    cube.set_size(1, false);
    assert!(generate_dynamic_loot_with_context(&table_size, 0, &params_cube).is_empty());
}
