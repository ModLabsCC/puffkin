//! Compare the actual entity loader, saved fields and geometry against vanilla.
use std::{io::Cursor, path::Path, sync::Arc};

use puffkin_core::{
    entity::{EntityBase, player::Player, r#type::load_entity_from_nbt},
    server::Server,
    world::World,
};
use puffkin_data::{damage::DamageType, dimension::Dimension, item::Item, item_stack::ItemStack};
use puffkin_nbt::{Nbt, NbtCompound, deserializer::NbtReadHelperJava};
use puffkin_util::{GameMode, math::vector3::Vector3};
use serde::Deserialize;

use super::Result;

#[derive(Deserialize)]
struct Trace {
    name: String,
    input: String,
    keys: Vec<String>,
    frames: [Frame; 3],
}

#[derive(Deserialize)]
struct Frame {
    data: String,
    bounds: [f64; 3],
    pickable: bool,
    projectile: bool,
    pushable: bool,
    attacked: bool,
    interacted: bool,
}

fn decode(data: &str) -> Result<NbtCompound> {
    let mut reader = NbtReadHelperJava::new(Cursor::new(hex::decode(data)?));
    Ok(Nbt::read(&mut reader)?.root_tag)
}

fn snapshot(
    entity: &dyn EntityBase,
    player: &Player,
    age: i64,
    keys: &[String],
    frame: &Frame,
    differences: &mut Vec<String>,
) -> Result<NbtCompound> {
    let mut saved = NbtCompound::new();
    entity.write_custom_nbt(&mut saved);
    let expected = decode(&frame.data)?;
    for key in keys {
        if saved.get(key) != expected.get(key) {
            differences.push(format!(
                "{key}: expected {:?}, got {:?}",
                expected.get(key),
                saved.get(key)
            ));
        }
    }
    let b = entity.get_entity().bounding_box.load();
    let bounds = [b.max.x - b.min.x, b.max.y - b.min.y, b.max.z - b.min.z];
    if bounds
        .iter()
        .zip(frame.bounds)
        .any(|(x, y)| (x - y).abs() > 1.0e-6)
    {
        differences.push(format!(
            "bounds: expected {:?}, got {bounds:?}",
            frame.bounds
        ));
    }
    let matches = |key| {
        saved.get_compound(key).is_some_and(|tag| {
            tag.get_uuid("player") == Some(player.gameprofile.id)
                && tag.get_long("timestamp") == Some(age)
        })
    };
    for (field, actual, want) in [
        ("pickable", entity.can_hit(), frame.pickable),
        (
            "projectile",
            entity.can_be_hit_by_projectile(),
            frame.projectile,
        ),
        ("pushable", entity.is_pushable(), frame.pushable),
        ("attack", matches("attack"), frame.attacked),
        ("interaction", matches("interaction"), frame.interacted),
    ] {
        if actual != want {
            differences.push(format!("{field}: expected {want}, got {actual}"));
        }
    }
    Ok(saved)
}

fn check(
    server: &Server,
    world: &Arc<World>,
    player: &Arc<Player>,
    trace: &Trace,
) -> Result<Vec<String>> {
    let input = decode(&trace.input)?;
    let id = input.get_string("id").ok_or("missing entity id")?;
    let pos = Vector3::new(8.0, 270.0, 8.0);
    let mut entity = load_entity_from_nbt(&input, pos, world).ok_or("unknown entity")?;
    let mut differences = Vec::new();
    for (i, frame) in trace.frames.iter().enumerate() {
        if i == 1 {
            entity.get_entity().set_pos(Vector3::new(9.0, 271.0, 10.0));
            if id == "minecraft:interaction" {
                entity.interact(player, &mut ItemStack::new(0, &Item::AIR));
                entity.damage_with_context(
                    entity.as_ref(),
                    1.0,
                    DamageType::GENERIC,
                    None,
                    Some(player.as_ref()),
                    None,
                );
            }
            entity.tick(entity.as_ref(), server);
        }
        let mut saved = snapshot(
            entity.as_ref(),
            player,
            world.get_world_age(),
            &trace.keys,
            frame,
            &mut differences,
        )?;
        if !differences.is_empty() {
            differences.insert(0, format!("{} phase {i}", trace.name));
            break;
        }
        if i == 1 {
            saved.put_string("id", id.to_owned());
            entity = load_entity_from_nbt(&saved, pos, world).ok_or("reload failed")?;
        }
    }
    Ok(differences)
}

pub async fn replay(server: &Arc<Server>, bytes: &[u8], output: &Path) -> Result<()> {
    let cases: Vec<Trace> = serde_json::from_slice(bytes)?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let bot = server
        .spawn_simulated_player(
            &world,
            "Parity",
            Vector3::new(8.0, 270.0, 8.0),
            GameMode::Creative,
        )
        .await?;
    let player = world
        .get_player_by_name("Parity")
        .ok_or("missing simulated player")?;
    let result = cases
        .iter()
        .map(|trace| check(server, &world, &player, trace))
        .collect::<Result<Vec<_>>>();
    bot.disconnect().await?;
    std::fs::write(output, serde_json::to_vec(&result?)?)?;
    Ok(())
}
