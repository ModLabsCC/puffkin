//! Shows skins with their 3D shape to players with the mod
//! [Customizable Player Models](https://github.com/tom5454/CustomPlayerModels).

mod animation;
mod download;
mod geometry;
mod model;
mod persona;
mod players;
mod surface;

use puffkin_protocol::bedrock::client::Skin;

pub use players::{CHANNELS, Cpm};

/// Converts a skin to the file format of the mod. `None` if the mod can't show it. Personas also
/// need the glTF file from Bedrock's servers.
fn convert(skin: &Skin, persona: Option<&[u8]>) -> Option<Vec<u8>> {
    let mut model = if skin.is_persona {
        persona::model(persona?)?
    } else {
        geometry::model(skin)?
    };
    animation::add_all(&mut model, skin);
    model.encode()
}

#[cfg(test)]
mod tests {
    use base64::prelude::*;
    use puffkin_core::entity::player::bedrock_skin::decode_png;
    use puffkin_protocol::bedrock::client::SkinAnimation;
    use serde_json::{Value, json};

    use super::*;

    const TEXTURE: u8 = 17;

    fn var_int(bytes: &mut &[u8]) -> usize {
        let mut value = 0;
        for shift in (0..).step_by(7) {
            let byte = *bytes.split_off_first().unwrap();
            value |= usize::from(byte & 0x7f) << shift;
            if byte < 0x80 {
                break;
            }
        }
        value
    }

    /// Splits a model into its blocks, with pixels in place of the PNG. Encoders write different
    /// ones for the same image.
    fn blocks(model: &[u8]) -> Vec<(u8, Vec<u8>)> {
        let (bytes, checksum) = model.split_at(model.len() - 2);
        let (header, mut bytes) = bytes.split_first().unwrap();
        assert_eq!(*header, 0x53);
        let sum: u32 = bytes.iter().map(|byte| u32::from(*byte)).sum();
        assert_eq!(checksum, (sum as u16).to_be_bytes());
        let mut blocks = Vec::new();
        while let Some(kind) = bytes.split_off_first() {
            let length = var_int(&mut bytes);
            let mut block = bytes.split_off(..length).unwrap();
            let mut data = Vec::new();
            if *kind == TEXTURE {
                data.extend_from_slice(block.split_off(..5).unwrap());
                assert_eq!(var_int(&mut block), block.len());
                data.extend(decode_png(block, 1024).unwrap().2);
            } else {
                data.extend_from_slice(block);
            }
            blocks.push((*kind, data));
        }
        blocks
    }

    /// Without the blocks in the message, which are too long for it.
    fn has_same_blocks(model: &[u8], expected: &[u8]) -> bool {
        blocks(model) == blocks(expected)
    }

    fn classic() -> Skin {
        let mut skin = Skin::steve();
        skin.resource_patch = br#"{"geometry":{"default":"geometry.test"}}"#.to_vec();
        skin.geometry_data = include_bytes!("../../assets/test/classic.json").to_vec();
        skin.skin_data = (0..64 * 64 * 4).map(|byte| (byte * 7) as u8).collect();
        skin
    }

    /// The expected files are from `BetterGeyserSkins`, which writes them with CPM's own code.
    #[test]
    fn models_are_the_same_as_those_of_the_plugin() {
        let model = convert(&classic(), None).unwrap();
        let expected = include_bytes!("../../assets/test/classic.cpm");
        assert!(has_same_blocks(&model, expected));

        let persona: Value =
            serde_json::from_slice(include_bytes!("../../assets/test/persona.json")).unwrap();
        let number = |name: &str| persona["face"][name].as_f64().unwrap() as u32;
        let face = SkinAnimation {
            image_width: number("ImageWidth"),
            image_height: number("ImageHeight"),
            image_data: BASE64_STANDARD
                .decode(persona["face"]["Image"].as_str().unwrap())
                .unwrap(),
            animation_type: number("Type"),
            frames: number("Frames") as f32,
            expression_type: number("AnimationExpression"),
        };
        // A part of the body that changes its color
        let clothes = SkinAnimation {
            image_width: 128,
            image_height: 512,
            image_data: (0..512 * 128)
                .flat_map(|pixel| {
                    let (x, y, frame) = (pixel % 128, pixel / 128 % 128, pixel / 128 / 128);
                    if (20..56).contains(&x) && (16..50).contains(&y) {
                        [frame * 60, x, y, 255].map(|color| color as u8)
                    } else {
                        [9, 9, 9, 255]
                    }
                })
                .collect(),
            animation_type: 3,
            frames: 4.0,
            expression_type: 0,
        };
        let mut skin = Skin::steve();
        skin.is_persona = true;
        skin.resource_patch = persona["patch"].to_string().into();
        skin.geometry_data = persona["geometry"].to_string().into();
        skin.animations = vec![face, clothes];
        let gltf = include_bytes!("../../assets/test/persona.glb");
        let model = convert(&skin, Some(gltf)).unwrap();
        let expected = include_bytes!("../../assets/test/persona.cpm");
        assert!(has_same_blocks(&model, expected));

        // An animation that doesn't work leaves the rest of the model.
        let count =
            |model: &[u8], kind| blocks(model).iter().filter(|block| block.0 == kind).count();
        assert_eq!(count(&model, 18), 4);
        skin.animations[0].frames = 1.5;
        skin.animations[1].image_data.pop();
        let still = convert(&skin, Some(gltf)).unwrap();
        assert_eq!(count(&still, 18), 0);

        assert!(convert(&skin, None).is_none());
        assert!(convert(&skin, Some(&gltf[..gltf.len() - 1])).is_none());
    }

    #[test]
    fn geometry_that_players_made_up_is_rejected() {
        let convert_bones = |bones: Value| {
            let mut skin = classic();
            skin.geometry_data = json!({"minecraft:geometry": [
                {"description": {"identifier": "geometry.test"}, "bones": bones}
            ]})
            .to_string()
            .into();
            convert(&skin, None)
        };
        let cube = json!([{"origin": [0, 0, 0], "size": [1, 1, 1], "uv": [0, 0]}]);
        assert!(convert_bones(json!([{"name": "head", "cubes": cube}])).is_some());
        for bones in [
            json!([]),
            json!([{"name": "unattached", "cubes": cube}]),
            json!([{"name": "head", "parent": "missing", "cubes": cube}]),
            json!([
                {"name": "a", "parent": "b", "cubes": cube},
                {"name": "b", "parent": "a"},
                {"name": "head", "cubes": cube}
            ]),
            json!([{"name": "head", "cubes": [
                {"origin": [0, 0, 0], "size": [1, 1, 1], "uv": [i32::MAX, 0]}
            ]}]),
            json!([{"name": "head", "cubes": vec![cube[0].clone(); 256]}]),
        ] {
            assert!(convert_bones(bones.clone()).is_none(), "{bones}");
        }
        let mut skin = classic();
        skin.geometry_data = b"null\n".to_vec();
        assert!(convert(&skin, None).is_none());
    }
}
