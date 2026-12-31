use puffkin_command::{snbt::SnbtParser, string_reader::StringReader};
use puffkin_data::{data_component::DataComponent, data_component_impl::read_data};
use puffkin_nbt::tag::NbtTag;
use puffkin_protocol::codec::data_component::{deserialize, serialize};
use serde::Deserialize;
use std::collections::BTreeMap;

/// A component that the original game read, and what it made of it.
#[derive(Deserialize)]
struct Example {
    written: String,
    saved: String,
    hash: i32,
}

fn snbt(text: &str) -> NbtTag {
    SnbtParser::parse_for_commands(&mut StringReader::new(text)).expect(text)
}

/// Clients send a hash of each component, and the item again and again if it is another one.
#[test]
fn components_are_saved_and_hashed_like_in_the_original_game() {
    let examples: BTreeMap<String, Vec<Example>> = serde_json::from_str(include_str!(
        "../../../../../assets/item_component_hashes.json"
    ))
    .unwrap();

    let mut wrong = Vec::new();
    for (name, examples) in &examples {
        let id = DataComponent::try_from_name(name).expect(name);
        for Example {
            written,
            saved,
            hash,
        } in examples
        {
            let component = read_data(id, &snbt(written)).unwrap_or_else(|| panic!("{written}"));
            if component.write_data() != snbt(saved) || component.get_hash() != *hash {
                wrong.push(format!(
                    "{name}: {written} is saved as {}, not as {saved}",
                    component.write_data()
                ));
            }
            // The client hashes what the network brings it
            let mut sent = Vec::new();
            serialize(id, component.as_ref(), &mut sent).unwrap();
            let received = deserialize(id, &mut sent.as_slice()).unwrap();
            if received.get_hash() != *hash {
                wrong.push(format!(
                    "{name}: {written} arrives as {}, not as {saved}",
                    received.write_data()
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));

    let forgotten: Vec<_> = (0..=u8::MAX)
        .filter_map(DataComponent::try_from_id)
        .filter(|id| id.is_persistent() && !examples.contains_key(id.to_name()))
        .map(DataComponent::to_name)
        .collect();
    assert!(forgotten.is_empty(), "without an example: {forgotten:?}");
}
