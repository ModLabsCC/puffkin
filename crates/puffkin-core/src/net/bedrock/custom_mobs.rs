//! The mobs that packs add, as actors of their own for Bedrock players, see
//! [`puffkin_data::custom_mob`].
//!
//! A client learns of them when it joins, and gets their models in
//! [`BuiltInPack`](super::built_in_pack::BuiltInPack).

use puffkin_data::{custom_mob::BedrockLook, entity::EntityType};
use serde_json::{Map, Value, json};
use tracing::warn;

use super::custom_items::icon;

/// The list of models in a file, and the name of each in there.
const GEOMETRY: &str = "minecraft:geometry";
const WALK: &str = "walk";
const ATTACK: &str = "attack";
/// The other animations that clients play, and how much.
const PLAYED_WHILE: [(&str, &str); 2] = [
    ("idle", "math.clamp(1 - query.modified_move_speed, 0, 1)"),
    (WALK, "query.modified_move_speed"),
];
/// Plays the attack to its end, which can take longer than a swing.
const ATTACK_CONTROLLER: &str = "attack_controller";
const LOOK_AT_TARGET: &str = "look_at_target";
/// The bones that move in mobs of the game, and how far their swing goes.
const WALKING_BONES: [(&str, f32); 8] = [
    ("leg0", 80.0),
    ("leg1", -80.0),
    ("leg2", -80.0),
    ("leg3", 80.0),
    ("rightleg", 80.0),
    ("leftleg", -80.0),
    ("rightarm", -57.3),
    ("leftarm", 57.3),
];

/// Which added mobs a client can show. For those that a reload adds after it joined, it gets
/// their base.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KnownMobs {
    /// The id after that of the last one.
    end: u16,
}

impl KnownMobs {
    /// Those in `mobs`, which are [`puffkin_data::custom_mob::all`].
    #[must_use]
    pub fn new(mobs: &[&'static EntityType]) -> Self {
        Self {
            end: mobs.last().map_or(0, |mob| mob.tag_id() + 1),
        }
    }

    /// The identifier of a mob that the client shows as itself and not as its base.
    #[must_use]
    pub fn own_identifier(self, mob: &EntityType) -> Option<&'static str> {
        mob.bedrock_look()?;
        (mob.tag_id() < self.end).then(|| mob.name())
    }
}

/// The files of the mobs in the pack for clients.
pub(super) fn pack_files<'a>(
    mobs: &'a [&'static EntityType],
) -> impl Iterator<Item = (String, &'a [u8])> {
    mobs.iter()
        .filter_map(|mob| mob.bedrock_look())
        .flat_map(|look| &look.files)
        .map(|(path, data)| (path.to_string(), &**data))
}

/// Makes what clients need for the mob `name` of a picture and the files that Blockbench exports:
/// its model, and its animations if it has any. `scale` is its attribute, which clients don't know.
///
/// # Errors
/// One of the files isn't what it has to be.
pub fn look(
    name: &str,
    scale: f64,
    picture: Box<[u8]>,
    model: Value,
    animations: Option<Value>,
) -> Result<BedrockLook, String> {
    let icon = icon(name);
    let geometry = format!("geometry.{icon}");
    let (model, bones) = rename_model(model, &geometry)
        .ok_or("its model has no geometry, export it as the one of a Bedrock entity")?;
    let has_bone = |wanted: &str| bones.iter().any(|bone| bone.eq_ignore_ascii_case(wanted));

    let mut animations = match animations {
        Some(file) => {
            rename_animations(name, file).ok_or("its animations file has no animations")?
        }
        None => Map::new(),
    };
    if !animations.contains_key(WALK) {
        let moving = WALKING_BONES.iter().filter(|(bone, _)| has_bone(bone));
        let moving: Map<_, _> = moving
            .map(|(bone, degrees)| {
                let swing = format!("math.cos(query.anim_time * 38.17) * {degrees}");
                ((*bone).to_owned(), json!({ "rotation": [swing, 0, 0] }))
            })
            .collect();
        if !moving.is_empty() {
            let walk = json!({
                "loop": true,
                "anim_time_update": "query.modified_distance_moved",
                "bones": moving,
            });
            animations.insert(WALK.into(), walk);
        }
    }

    let full_name = |animation: &str| format!("animation.{icon}.{animation}");
    let mut names: Map<_, _> = animations
        .keys()
        .map(|animation| (animation.clone(), full_name(animation).into()))
        .collect();
    let mut played: Vec<_> = PLAYED_WHILE
        .iter()
        .filter(|(animation, _)| animations.contains_key(*animation))
        .map(|(animation, share)| json!({ *animation: share }))
        .collect();
    if has_bone("head") {
        names.insert(
            LOOK_AT_TARGET.into(),
            "animation.common.look_at_target".into(),
        );
        played.push(LOOK_AT_TARGET.into());
    }

    let mut files = vec![(format!("textures/entity/{icon}.png"), picture)];
    let mut add =
        |path: String, json: Value| files.push((path, json.to_string().into_bytes().into()));
    if animations.contains_key(ATTACK) {
        let controller = format!("controller.animation.{icon}.{ATTACK}");
        names.insert(ATTACK_CONTROLLER.into(), controller.as_str().into());
        played.push(ATTACK_CONTROLLER.into());
        add(
            format!("animation_controllers/{icon}.animation_controllers.json"),
            attack_controller(&controller),
        );
    }
    if !animations.is_empty() {
        let animations: Map<_, _> = animations
            .into_iter()
            .map(|(animation, content)| (full_name(&animation), content))
            .collect();
        add(
            format!("animations/{icon}.animation.json"),
            json!({ "format_version": "1.8.0", "animations": animations }),
        );
    }
    add(format!("models/entity/{icon}.geo.json"), model);
    add(
        format!("entity/{icon}.entity.json"),
        json!({
            "format_version": "1.10.0",
            "minecraft:client_entity": { "description": {
                "identifier": name,
                "materials": { "default": "entity_alphatest" },
                "textures": { "default": format!("textures/entity/{icon}") },
                "geometry": { "default": geometry },
                "animations": names,
                "scripts": { "scale": scale.to_string(), "animate": played },
                "render_controllers": ["controller.render.default"],
            }},
        }),
    );
    let files = files.into_iter().map(|(path, data)| (path.into(), data));
    Ok(BedrockLook {
        files: files.collect(),
    })
}

/// Plays the animation of an attack when the mob starts to swing.
fn attack_controller(name: &str) -> Value {
    json!({
        "format_version": "1.10.0",
        "animation_controllers": { name: {
            "initial_state": "ready",
            "states": {
                "ready": { "transitions": [{ ATTACK: "variable.attack_time > 0" }] },
                ATTACK: {
                    "animations": [ATTACK],
                    "transitions": [{ "ready": "query.all_animations_finished" }],
                    "blend_transition": 0.1,
                },
            },
        }},
    })
}

/// Gives the first geometry of a file another name and leaves out the others. Also returns its
/// bones.
fn rename_model(mut file: Value, name: &str) -> Option<(Value, Vec<String>)> {
    let geometries = file.get_mut(GEOMETRY)?.as_array_mut()?;
    geometries.truncate(1);
    let geometry = geometries.first_mut()?;
    let description = geometry.get_mut("description")?.as_object_mut()?;
    description.insert("identifier".into(), name.into());
    let bones = geometry.get("bones")?.as_array()?.iter();
    let bones = bones.filter_map(|bone| Some(bone.get("name")?.as_str()?.to_owned()));
    let bones = bones.collect();
    Some((file, bones))
}

/// The animations that clients play, by what comes last in their names.
fn rename_animations(mob: &str, mut file: Value) -> Option<Map<String, Value>> {
    let Value::Object(animations) = file.get_mut("animations")?.take() else {
        return None;
    };
    let animations = animations.into_iter().filter_map(|(name, content)| {
        let last = name.rsplit('.').next().unwrap_or(&name);
        let is_played = last == ATTACK || PLAYED_WHILE.iter().any(|(played, _)| *played == last);
        if !is_played {
            warn!(
                "Animation {name} of mob {mob} is none of idle, walk and attack, so it never plays"
            );
        }
        is_played.then(|| (last.to_owned(), content))
    });
    Some(animations.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(bones: &[&str]) -> Value {
        let bones: Vec<_> = bones.iter().map(|bone| json!({ "name": bone })).collect();
        json!({
            "format_version": "1.12.0",
            GEOMETRY: [{
                "description": { "identifier": "geometry.unknown", "texture_width": 64 },
                "bones": bones,
            }],
        })
    }

    fn file(look: &BedrockLook, path: &str) -> Value {
        serde_json::from_slice(&look.files[path]).unwrap()
    }

    fn description(look: &BedrockLook, name: &str) -> Value {
        let mut entity = file(look, &format!("entity/{name}.entity.json"));
        entity["minecraft:client_entity"]["description"].take()
    }

    #[test]
    fn a_mob_gets_the_walk_of_the_game_and_looks_around() {
        let bones = model(&["body", "Head", "leg0", "leg1", "tail"]);
        let look = look("demo:big/golem", 1.5, b"png"[..].into(), bones, None).unwrap();
        assert_eq!(&*look.files["textures/entity/demo.big_golem.png"], b"png");
        let model = file(&look, "models/entity/demo.big_golem.geo.json");
        let geometry = &model[GEOMETRY][0];
        assert_eq!(
            geometry["description"]["identifier"],
            "geometry.demo.big_golem"
        );
        assert_eq!(geometry["description"]["texture_width"], 64);
        assert_eq!(geometry["bones"].as_array().unwrap().len(), 5);

        let animations = file(&look, "animations/demo.big_golem.animation.json");
        let walk = &animations["animations"]["animation.demo.big_golem.walk"];
        let moving: Vec<_> = walk["bones"].as_object().unwrap().keys().collect();
        assert_eq!(moving, ["leg0", "leg1"]);
        let description = description(&look, "demo.big_golem");
        assert_eq!(description["identifier"], "demo:big/golem");
        assert_eq!(description["scripts"]["scale"], "1.5");
        assert_eq!(
            description["geometry"]["default"],
            "geometry.demo.big_golem"
        );
        assert_eq!(
            description["animations"],
            json!({
                "walk": "animation.demo.big_golem.walk",
                "look_at_target": "animation.common.look_at_target",
            })
        );
        let played = json!([{ "walk": "query.modified_move_speed" }, "look_at_target"]);
        assert_eq!(description["scripts"]["animate"], played);
    }

    #[test]
    fn a_mob_moves_as_its_pack_says() {
        let animations = json!({
            "format_version": "1.8.0",
            "animations": {
                "animation.golem.walk": { "loop": true, "animation_length": 2 },
                "animation.model.attack": { "animation_length": 1 },
                "animation.golem.wave": {},
            },
        });
        let bones = model(&["leg0"]);
        let look = look("demo:own", 1.0, b"png"[..].into(), bones, Some(animations)).unwrap();
        let animations = file(&look, "animations/demo.own.animation.json");
        assert_eq!(
            animations["animations"],
            json!({
                "animation.demo.own.walk": { "loop": true, "animation_length": 2 },
                "animation.demo.own.attack": { "animation_length": 1 },
            })
        );
        let description = description(&look, "demo.own");
        let controller = "controller.animation.demo.own.attack";
        assert_eq!(description["animations"][ATTACK_CONTROLLER], controller);
        let played = json!([{ "walk": "query.modified_move_speed" }, ATTACK_CONTROLLER]);
        assert_eq!(description["scripts"]["animate"], played);
        let path = "animation_controllers/demo.own.animation_controllers.json";
        assert!(file(&look, path)["animation_controllers"][controller].is_object());
    }

    #[test]
    fn a_mob_that_stands_still_needs_no_animations() {
        let look = look(
            "demo:statue",
            1.0,
            b"png"[..].into(),
            model(&["body"]),
            None,
        )
        .unwrap();
        let description = description(&look, "demo.statue");
        assert_eq!(description["scripts"]["animate"], json!([]));
        assert_eq!(look.files.len(), 3);
    }

    #[test]
    fn tells_which_file_is_wrong() {
        let error =
            |model, animations| look("demo:wrong", 1.0, [].into(), model, animations).unwrap_err();
        let old = json!({ "format_version": "1.8.0", "geometry.golem": { "bones": [] } });
        assert!(error(old, None).contains("its model has no geometry"));
        assert!(error(json!({ GEOMETRY: [] }), None).contains("its model has no geometry"));
        let animations = Some(json!({ "animations": [] }));
        assert!(error(model(&[]), animations).contains("no animations"));
    }
}
