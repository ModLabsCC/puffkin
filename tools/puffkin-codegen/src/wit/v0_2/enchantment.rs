use std::collections::BTreeMap;
use std::fs;

pub fn build() -> String {
    let dir = std::path::Path::new("../../assets/datapack/data/minecraft/enchantment");
    let mut enchantment_vec: Vec<String> = fs::read_dir(dir)
        .expect("Missing enchantment directory")
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|ext| ext == "json"))
        .map(|e| e.path().file_stem().unwrap().to_string_lossy().into_owned())
        .collect();
    enchantment_vec.sort();

    let mut cases = String::new();
    for raw_name in enchantment_vec {
        let name = raw_name.replace('_', "-");
        cases.push_str(&format!("    {name},\n"));
    }

    let package = super::package_name();
    format!(
        r##"package {package};

@since(version = 0.1.0)
interface enchantments {{
  use text.{{text-component}};

  /// Equipment slot where an enchantment is active.
  enum attribute-modifier-slot {{
    any,
    main-hand,
    off-hand,
    hand,
    feet,
    legs,
    chest,
    head,
    armor,
    body,
    saddle,
  }}

  /// Vanilla enchantments enum.
  enum enchantment {{
{cases}  }}

  /// Represents a custom enchantment definition.
  record custom-enchantment {{
    /// Unique identifier for the enchantment (e.g. "my_plugin:lifesteal").
    id: string,
    /// Description or display name of the enchantment.
    description: text-component,
    /// Maximum level of the enchantment (e.g. 1..=10).
    max-level: u32,
    /// Base anvil repair/combination cost multiplier.
    anvil-cost: u32,
    /// An item tag (e.g. "#minecraft:enchantable/weapon"), or items separated by commas.
    supported-items: string,
    /// Weight / rarity of the enchantment (1..=1024, higher = more common).
    weight: u32,
    /// Equipment slots where this enchantment is active.
    slots: list<attribute-modifier-slot>,
    /// List of exclusive/conflicting enchantment IDs. They have to be registered before this one.
    exclusive-set: list<string>,
  }}

  /// Global manager for registering and querying custom enchantments.
  resource enchantment-manager {{
    /// Registers a new custom enchantment with the server. This only works while the server
    /// starts, before a player joins. The enchantment has no effects of its own and is not in
    /// enchanting tables; put it into the data pack of the plugin for that.
    register-enchantment: async func(enchantment: custom-enchantment) -> result<_, string>;

    /// Gets an enchantment definition by its ID.
    get-enchantment: async func(id: string) -> option<custom-enchantment>;

    /// Checks if an enchantment ID is registered.
    has-enchantment: async func(id: string) -> bool;

    /// Returns the IDs of all enchantments, the ones of the game and the custom ones.
    get-all-enchantment-ids: async func() -> list<string>;
  }}
}}
"##
    )
}
