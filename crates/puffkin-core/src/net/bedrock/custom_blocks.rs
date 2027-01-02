//! The blocks that packs add, as blocks of their own for Bedrock players, see
//! [`puffkin_data::custom_block`].
//!
//! A client learns of them when it joins, and gets their pictures in
//! [`BuiltInPack`](super::built_in_pack::BuiltInPack). It doesn't know the states of Java. Those
//! that look the same to it are one variant of the block, and the block has as many states there
//! as it has variants.

use std::{collections::BTreeMap, io::Cursor, sync::LazyLock};

use puffkin_data::{
    Block, BlockId, BlockState, BlockStateId, Property,
    custom_block::Pictures,
    item::Item,
    tag::{self, Taggable},
};
use puffkin_nbt::{compound::NbtCompound, nbt_compress::read_gzip_compound_tag, tag::NbtTag};
use puffkin_protocol::{
    bedrock::client::{item_registry::ItemData, start_game::BlockProperty},
    codec::var_int::VarInt,
};
use puffkin_util::{math::boundingbox::BoundingBox, translation::Locale};
use serde_json::{Value, json};
use xxhash_rust::xxh64::xxh64;

use super::custom_items::icon;
use crate::world::block_displays::{quarter_turns, shapes};

/// The id of the first added block, as for the add-ons of the original server.
const FIRST_ID: i32 = 10_000;
/// The blocks whose items don't have their id. An item has this minus the id of its block.
const ITEMS_OF_BLOCKS: i32 = 255;
/// `ItemVersion` of items without components.
const NO_COMPONENTS: i32 = 2;
/// The version of the expressions in the conditions, that of the original server.
const MOLANG_VERSION: i32 = 13;
/// How many values a property of a block can have.
const MAX_VALUES: usize = 16;
/// The properties with the number of the variant, the lowest digit first. Their names are in the
/// order in which the id needs them.
const DIGITS: [&str; 3] = [
    "puffkin:variant",
    "puffkin:variant_16",
    "puffkin:variant_256",
];
/// How many pixels a block is wide.
const PIXELS: f32 = 16.0;
/// How many units of a [`Cuboid`] a pixel has.
const UNITS: f32 = 16.0;
/// Clients refuse boxes that reach higher over their block. Those of fences do.
const MAX_HEIGHT: i16 = 24 * UNITS as i16;
const WHOLE: Cuboid = [0, 0, 0, 256, 256, 256];
/// Lower blocks without a collision lie on the floor, such as rails.
const MIN_PLANT_HEIGHT: i16 = 5 * UNITS as i16;
/// The names of the sides for clients, in the order of
/// [`BlockDirection`](puffkin_data::BlockDirection).
const SIDES: [&str; 6] = ["down", "up", "north", "south", "west", "east"];
/// Dimmed sides and variations of pictures, as the blocks of the game have them.
const MATERIAL_FLAGS: i8 = 0b101;

/// The blocks of the game that clients don't know either.
pub static BLOCKS_OF_THE_GAME: LazyLock<Vec<BlockProperty>> = LazyLock::new(|| {
    let data = include_bytes!("../../../../../assets/bedrock/data_driven_blocks.nbt");
    let blocks = read_gzip_compound_tag(Cursor::new(data));
    let mut blocks: Vec<_> = (blocks.into_iter().flatten())
        .filter_map(|(name, tag)| match tag {
            NbtTag::Compound(properties) => Some(BlockProperty::new(name, properties)),
            _ => None,
        })
        .collect();
    blocks.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    blocks
});

/// A box in its block: the lowest x, y and z, and the highest. In sixteenths of a pixel, so that
/// boxes are equal or not.
type Cuboid = [i16; 6];

/// Which added blocks a client can show. For those that a reload adds after it joined, it gets
/// their base.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KnownBlocks {
    /// The id after that of their last state.
    end: u16,
}

impl KnownBlocks {
    /// Those in `blocks`, which are [`puffkin_data::custom_block::all`]. Gives them their ids.
    #[must_use]
    pub fn new(blocks: &[&'static Block]) -> Self {
        for block in blocks {
            if let Some(custom) = block.custom
                && let Some(pictures) = custom.pictures()
            {
                custom.on_bedrock.get_or_init(|| {
                    let Variants { list, of_states } = Variants::of(block, pictures);
                    let ids: Vec<_> = (0..list.len())
                        .map(|variant| network_id(block.name, &digits(variant, list.len())))
                        .collect();
                    of_states.iter().map(|variant| ids[*variant]).collect()
                });
            }
        }
        let states = blocks.last().and_then(|block| block.states.last());
        Self {
            end: states.map_or(0, |state| state.id.as_u16() + 1),
        }
    }

    fn own_id(self, state: BlockStateId) -> Option<u32> {
        (state.is_custom() && state.as_u16() < self.end)
            .then(|| state.on_bedrock())
            .flatten()
    }

    /// Whether the client shows an added block as itself and not as its base. It has none of the
    /// block actors and screens of the base then.
    #[must_use]
    pub fn shows(self, state: BlockStateId) -> bool {
        self.own_id(state).is_some()
    }

    /// The id of a state for the client.
    #[must_use]
    pub fn network_id(self, state: BlockStateId) -> u32 {
        self.own_id(state)
            .unwrap_or_else(|| BlockState::to_be_network_id(state))
    }

    /// The id of the item that stands for a state, also of blocks without an item on Java.
    #[must_use]
    pub fn item_id(self, state: BlockStateId) -> i16 {
        let own = self.shows(state).then(|| item_id(state.to_block()));
        own.flatten()
            .unwrap_or_else(|| BlockState::to_bedrock_item_id(state))
    }

    /// The ids of an item that is a block for the client, and of the state in it.
    pub(super) fn item(self, item: &Item) -> Option<(i16, u32)> {
        item.custom?;
        let block = Block::from_item(item)?;
        Some((item_id(block)?, self.own_id(block.default_state.id)?))
    }
}

/// Whether a block that works like `base` can be one of its own. Clients need the real one to
/// climb it, to edit its text and for some screens.
#[must_use]
pub fn can_have_pictures(base: &Block) -> bool {
    !base.moves_players_differently()
        && !base.has_tag(&tag::Block::MINECRAFT_ALL_SIGNS)
        && !matches!(
            base.id,
            BlockId::BEACON | BlockId::LECTERN | BlockId::PISTON | BlockId::STICKY_PISTON
        )
}

fn block_id(block: &Block) -> i32 {
    FIRST_ID + i32::from(block.id.as_u16() - BlockId::COUNT)
}

fn item_id(block: &Block) -> Option<i16> {
    i16::try_from(ITEMS_OF_BLOCKS - block_id(block)).ok()
}

/// The item that a client means with the id of a block.
pub(super) fn item_from_client(id: i16) -> Option<&'static Item> {
    let index = ITEMS_OF_BLOCKS - i32::from(id) - FIRST_ID;
    let index = u16::try_from(index).ok()?;
    let block = BlockId::from_raw(BlockId::COUNT.checked_add(index)?)?;
    Item::from_id(Block::from_id(block).item_id)
}

/// The items that are a block for clients. Displays hold them too, so a block whose item has a
/// picture also has one. Its name is like that of `minecraft:item.cake`, next to the cake.
#[must_use]
pub fn items(blocks: &[&'static Block]) -> Vec<ItemData> {
    let with_pictures = blocks.iter().filter(|block| pictures(block).is_some());
    with_pictures
        .filter_map(|block| {
            let item = Item::from_id(block.item_id).and_then(|item| item.custom);
            let is_other_item = item.is_some_and(|item| item.picture.is_some());
            let item_name = if is_other_item {
                block.name.replacen(':', ":item.", 1)
            } else {
                block.name.into()
            };
            Some(ItemData {
                item_name,
                item_id: item_id(block)?,
                is_component_based: false,
                item_version: VarInt(NO_COMPONENTS),
                component_data: puffkin_nbt::Nbt::default().write_bedrock().into(),
            })
        })
        .collect()
}

fn pictures(block: &'static Block) -> Option<&'static Pictures> {
    block.custom?.pictures()
}

/// Quarter turns around the three axes, only one of which there can be. Seen from the end of the
/// axis they go to the left.
type Turn = [u8; 3];

/// How a model that faces north and stands upright turns for a state.
fn turn(state: BlockStateId) -> Turn {
    let [x, y] = quarter_turns(state);
    let turns = |turns: i8| turns.rem_euclid(4).cast_unsigned();
    if x != 0 && y != 0 {
        // The order of two turns is not known. This one also brings the top to the east.
        [0, 0, turns(-1)]
    } else {
        [turns(x), turns(y), 0]
    }
}

/// What a box in the world is in a model that turns like this.
fn before(turn: Turn, cuboid: Cuboid) -> Cuboid {
    const MIDDLE: i16 = WHOLE[3] / 2;
    let back = turn.map(|turns| (4 - turns) % 4);
    let turned = |corner: [i16; 3]| {
        let [mut x, mut y, mut z] = corner.map(|value| value - MIDDLE);
        for _ in 0..back[0] {
            (y, z) = (-z, y);
        }
        for _ in 0..back[1] {
            (x, z) = (z, -x);
        }
        for _ in 0..back[2] {
            (x, y) = (-y, x);
        }
        [x, y, z].map(|value| value + MIDDLE)
    };
    let [x, y, z, to_x, to_y, to_z] = cuboid;
    let (one, other) = (turned([x, y, z]), turned([to_x, to_y, to_z]));
    std::array::from_fn(|index| {
        let axis = index % 3;
        if index < 3 {
            one[axis].min(other[axis])
        } else {
            one[axis].max(other[axis])
        }
    })
}

fn cuboid(shape: BoundingBox) -> Cuboid {
    let BoundingBox { min, max } = shape;
    let units = f64::from(PIXELS * UNITS);
    [min.x, min.y, min.z, max.x, max.y, max.z].map(|value| (value * units).round() as i16)
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Model {
    Whole,
    /// Two crossed pictures, as plants have them.
    Cross,
    Boxes(Box<[Cuboid]>),
}

impl Model {
    fn of(state: &BlockState, outline: Vec<Cuboid>) -> Self {
        match *outline {
            [WHOLE] => Self::Whole,
            [[x, 0, z, to_x, to_y, to_z]]
                if state.collision_shapes.is_empty()
                    && to_y >= MIN_PLANT_HEIGHT
                    && x + to_x == WHOLE[3]
                    && z + to_z == WHOLE[5] =>
            {
                Self::Cross
            }
            _ => Self::Boxes(outline.into()),
        }
    }

    /// The name of the model. The first two are in every client.
    fn name(&self) -> String {
        match self {
            Self::Whole => "minecraft:geometry.full_block".to_owned(),
            Self::Cross => "minecraft:geometry.cross".to_owned(),
            Self::Boxes(boxes) => {
                let bytes: Vec<u8> = (boxes.iter().flatten())
                    .flat_map(|unit| unit.to_le_bytes())
                    .collect();
                format!("geometry.puffkin.{:016x}", xxh64(&bytes, 0))
            }
        }
    }
}

/// How a state looks and feels to clients.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Variant<'a> {
    model: Model,
    turn: Turn,
    /// The names of the pictures, as in [`SIDES`].
    sides: [&'a str; 6],
    outline: Cuboid,
    collision: Vec<Cuboid>,
    render_method: &'static str,
    light: u8,
    opacity: u8,
}

impl<'a> Variant<'a> {
    fn of(state: &BlockState, pictures: &'a Pictures) -> Self {
        let turn = turn(state.id);
        let in_model = |shape| before(turn, cuboid(shape));
        let mut outline: Vec<_> = shapes(state).into_iter().map(in_model).collect();
        // The same shape comes in another order for each direction
        outline.sort_unstable();
        let around = (outline.iter().copied()).reduce(|one, other| {
            std::array::from_fn(|index| {
                if index < 3 {
                    one[index].min(other[index])
                } else {
                    one[index].max(other[index])
                }
            })
        });
        let collision = state.get_block_collision_shapes().map(|shape| {
            let mut cuboid = cuboid(shape);
            cuboid[4] = cuboid[4].min(MAX_HEIGHT);
            before(turn, cuboid)
        });
        let mut collision: Vec<_> = collision.collect();
        collision.sort_unstable();
        // The water is a layer of its own, which clients make darker by themselves
        let dry = Property::Waterlogged(false);
        let dry = state.id.to_block().with_property(state.id, dry);
        Self {
            model: Model::of(state, outline),
            turn,
            sides: pictures.of(state.id),
            outline: around.unwrap_or(WHOLE),
            collision,
            render_method: render_method(state),
            light: state.luminance,
            opacity: dry.map_or(state, |dry| dry.to_state()).opacity,
        }
    }
}

/// How clients draw the pictures. The data of the game has no render types of Java.
fn render_method(state: &BlockState) -> &'static str {
    let base = state.id.to_block().base();
    let is_translucent = matches!(
        base.id,
        BlockId::TINTED_GLASS | BlockId::ICE | BlockId::FROSTED_ICE
    ) || base.name.contains("_stained_glass");
    if is_translucent {
        "blend"
    } else if state.can_occlude() {
        "opaque"
    } else {
        "alpha_test_single_sided"
    }
}

struct Variants<'a> {
    /// That of the default state comes first, because clients show that one as the item.
    list: Vec<Variant<'a>>,
    /// The index of the variant for each state.
    of_states: Vec<usize>,
}

impl<'a> Variants<'a> {
    fn of(block: &Block, pictures: &'a Pictures) -> Self {
        let mut list = vec![Variant::of(block.default_state, pictures)];
        let of_states = block.states.iter().map(|state| {
            let variant = Variant::of(state, pictures);
            let known = list.iter().position(|other| *other == variant);
            known.unwrap_or_else(|| {
                list.push(variant);
                list.len() - 1
            })
        });
        let of_states = of_states.collect();
        Self { list, of_states }
    }
}

/// The properties of a variant out of `count`.
fn digits(variant: usize, count: usize) -> Vec<(&'static str, i32)> {
    let (mut rest, mut count) = (variant, count);
    let mut digits = Vec::new();
    for name in DIGITS {
        digits.push((name, (rest % MAX_VALUES) as i32));
        rest /= MAX_VALUES;
        count = count.div_ceil(MAX_VALUES);
        if count <= 1 {
            break;
        }
    }
    digits
}

/// The id of a state, which clients work out from its name and properties: FNV-1a of their NBT
/// with little-endian numbers.
fn network_id(name: &str, properties: &[(&str, i32)]) -> u32 {
    const INT: u8 = 3;
    const STRING: u8 = 8;
    const COMPOUND: u8 = 10;
    const END: u8 = 0;

    let text = |text: &str| [&(text.len() as u16).to_le_bytes(), text.as_bytes()].concat();
    let mut nbt = [&[COMPOUND][..], &text("")].concat();
    nbt.extend([&[STRING][..], &text("name"), &text(name)].concat());
    nbt.extend([&[COMPOUND][..], &text("states")].concat());
    for (name, value) in properties {
        nbt.extend([&[INT][..], &text(name), &value.to_le_bytes()].concat());
    }
    nbt.extend([END, END]);
    nbt.iter().fold(0x811c_9dc5, |hash: u32, byte| {
        (hash ^ u32::from(*byte)).wrapping_mul(0x0100_0193)
    })
}

/// What clients have to know about the blocks, but for their names.
pub(super) fn definitions(blocks: &[&'static Block]) -> Vec<BlockProperty> {
    let with_pictures = (blocks.iter()).filter_map(|block| Some((*block, pictures(block)?)));
    with_pictures
        .map(|(block, pictures)| BlockProperty::new(block.name, define(block, pictures)))
        .collect()
}

/// The definitions with the names in this language.
pub fn in_language(
    definitions: &[BlockProperty],
    locale: Locale,
) -> impl Iterator<Item = BlockProperty> {
    definitions.iter().cloned().map(move |mut definition| {
        let item = Item::from_registry_key(&definition.name);
        if let Some(NbtTag::Compound(components)) =
            (definition.properties.child_tags).get_mut("components")
            && let Some(item) = item
        {
            let name = item.translated_name().0.to_bedrock_legacy(locale);
            let name = nested([("value", string(name))]);
            components.put("minecraft:display_name", name);
        }
        definition
    })
}

fn compound<const N: usize>(entries: [(&str, NbtTag); N]) -> NbtCompound {
    let mut compound = NbtCompound::new();
    for (key, value) in entries {
        compound.put(key, value);
    }
    compound
}

fn nested<const N: usize>(entries: [(&str, NbtTag); N]) -> NbtTag {
    NbtTag::Compound(compound(entries))
}

fn string(text: String) -> NbtTag {
    NbtTag::String(text.into())
}

/// The parts are those of the original server for its own blocks, and for those that only add-ons
/// have, those of Geyser's `CustomBlockRegistryPopulator`.
fn define(block: &Block, pictures: &Pictures) -> NbtCompound {
    let Variants { list, .. } = Variants::of(block, pictures);
    let first = list[0].components();
    let all_digits: Vec<_> = (0..list.len())
        .map(|variant| digits(variant, list.len()))
        .collect();
    let permutations = (list.iter().zip(&all_digits))
        .skip(1)
        .map(|(variant, digits)| {
            let conditions: Vec<_> = (digits.iter())
                .map(|(name, value)| format!("query.block_state('{name}') == {value}"))
                .collect();
            let mut components = variant.components();
            (components.child_tags).retain(|name, component| first.get(name) != Some(component));
            nested([
                ("components", NbtTag::Compound(components)),
                ("condition", string(conditions.join(" && "))),
            ])
        });
    let permutations = permutations.collect();
    let mut components = first;
    for (name, component) in components_of_all(block) {
        components.put(name, component);
    }
    let mut values = BTreeMap::<_, i32>::new();
    for (name, value) in all_digits.iter().flatten() {
        let highest = values.entry(*name).or_default();
        *highest = (*highest).max(*value);
    }
    let properties = values.into_iter().map(|(name, highest)| {
        let values = (0..=highest).map(NbtTag::Int).collect();
        nested([("enum", NbtTag::List(values)), ("name", name.into())])
    });

    let tags = [
        ("pickaxe", &tag::Block::MINECRAFT_MINEABLE_PICKAXE),
        ("axe", &tag::Block::MINECRAFT_MINEABLE_AXE),
        ("shovel", &tag::Block::MINECRAFT_MINEABLE_SHOVEL),
        ("hoe", &tag::Block::MINECRAFT_MINEABLE_HOE),
    ]
    .into_iter()
    .filter(|(_, mineable)| block.has_tag(mineable))
    .map(|(tool, _)| string(format!("minecraft:is_{tool}_item_destructible")));

    let mut vanilla = compound([("block_id", block_id(block).into())]);
    if block.default_state.tool_required() {
        vanilla.put_bool("requires_correct_tool_for_drops", true);
    }
    // Clients crash without the menu
    let menu = nested([
        ("category", "construction".into()),
        ("group", "".into()),
        ("is_hidden_in_commands", false.into()),
    ]);
    compound([
        ("blockTags", NbtTag::List(tags.collect())),
        ("components", NbtTag::Compound(components)),
        ("menu_category", menu),
        ("molangVersion", MOLANG_VERSION.into()),
        ("permutations", NbtTag::List(permutations)),
        ("properties", NbtTag::List(properties.collect())),
        ("vanilla_block_data", NbtTag::Compound(vanilla)),
    ])
}

/// The components that are the same for all states of a block.
fn components_of_all(block: &Block) -> Vec<(&'static str, NbtTag)> {
    /// What the sides of stone have, which the client takes if a block says nothing.
    const SLIPPERINESS: f32 = 0.6;

    let value = |value: NbtTag| nested([("value", value)]);
    let mut components = vec![
        (
            "minecraft:destructible_by_mining",
            value(block.hardness.into()),
        ),
        // Without an event the client places the block by itself, and the server once more
        (
            "minecraft:on_player_placing",
            nested([("triggerType", "puffkin:place".into())]),
        ),
    ];
    if block.slipperiness != SLIPPERINESS {
        let friction = value((1.0 - block.slipperiness).into());
        components.push(("minecraft:friction", friction));
    }
    if (block.states.iter()).any(BlockState::is_waterlogged) {
        let rule = nested([
            ("canContainLiquid", true.into()),
            ("liquidType", "water".into()),
            ("onLiquidTouches", "blocking".into()),
            ("stopsLiquidFromDirection", false.into()),
            ("use_liquid_clipping", false.into()),
        ]);
        let rules = nested([("detectionRules", NbtTag::List(vec![rule]))]);
        components.push(("minecraft:liquid_detection", rules));
    }
    if block.default_state.replaceable() {
        components.push(("minecraft:replaceable", nested([])));
    }
    components
}

fn pixels(units: i16) -> f32 {
    f32::from(units) / UNITS
}

fn transformation(turn: Turn) -> NbtTag {
    let [turn_x, turn_y, turn_z] = turn.map(|turns| NbtTag::Int(turns.into()));
    let (none, one) = (NbtTag::Float(0.0), NbtTag::Float(1.0));
    nested([
        ("RX", turn_x),
        ("RXP", none.clone()),
        ("RY", turn_y),
        ("RYP", none.clone()),
        ("RZ", turn_z),
        ("RZP", none.clone()),
        ("SX", one.clone()),
        ("SXP", none.clone()),
        ("SY", one.clone()),
        ("SYP", none.clone()),
        ("SZ", one),
        ("SZP", none.clone()),
        ("TX", none.clone()),
        ("TY", none.clone()),
        ("TZ", none),
        ("hasJsonVersionBeforeValidation", false.into()),
    ])
}

impl Variant<'_> {
    fn components(&self) -> NbtCompound {
        let is_plant = self.model == Model::Cross;
        let material = |picture: &str| {
            nested([
                (
                    "ambient_occlusion",
                    NbtTag::Float(if is_plant { 0.0 } else { 1.0 }),
                ),
                ("packed_bools", NbtTag::Byte(MATERIAL_FLAGS)),
                ("render_method", self.render_method.into()),
                ("texture", string(icon(picture))),
                ("tint_method", "none".into()),
            ])
        };
        let mut materials = compound([("*", material(self.sides[2]))]);
        if self.sides.iter().any(|picture| *picture != self.sides[2]) {
            for (side, picture) in SIDES.into_iter().zip(self.sides) {
                materials.put(side, material(picture));
            }
        }

        let [x, y, z, to_x, to_y, to_z] = self.outline;
        let floats = |values: [i16; 3]| {
            NbtTag::List(values.map(|value| NbtTag::Float(pixels(value))).to_vec())
        };
        let middle = WHOLE[3] / 2;
        let boxes = self.collision.iter().map(|[x, y, z, to_x, to_y, to_z]| {
            // Mirrored since 26.60, unlike the box around the outline
            let (x, to_x) = (WHOLE[3] - to_x, WHOLE[3] - x);
            nested([
                ("maxX", pixels(to_x).into()),
                ("maxY", pixels(*to_y).into()),
                ("maxZ", pixels(*to_z).into()),
                ("minX", pixels(x).into()),
                ("minY", pixels(*y).into()),
                ("minZ", pixels(*z).into()),
            ])
        });
        compound([
            (
                "minecraft:geometry",
                nested([
                    ("bone_visibility", nested([])),
                    ("culling", "".into()),
                    ("culling_layer", "minecraft:culling_layer.undefined".into()),
                    ("culling_shape", "".into()),
                    ("identifier", string(self.model.name())),
                    ("ignoreGeometryForIsSolid", false.into()),
                    ("isV1Fullblock", false.into()),
                    ("needsLegacyTopRotation", false.into()),
                    ("useBlockTypeLightAbsorption", false.into()),
                    ("uv_lock", false.into()),
                ]),
            ),
            (
                "minecraft:material_instances",
                nested([
                    ("mappings", nested([])),
                    ("materials", NbtTag::Compound(materials)),
                ]),
            ),
            (
                "minecraft:selection_box",
                nested([
                    ("enabled", true.into()),
                    ("origin", floats([x - middle, y, z - middle])),
                    ("size", floats([to_x - x, to_y - y, to_z - z])),
                ]),
            ),
            (
                "minecraft:collision_box",
                nested([
                    ("boxes", NbtTag::List(boxes.collect())),
                    ("enabled", (!self.collision.is_empty()).into()),
                    ("shape", "".into()),
                    ("useVoxelShapes", false.into()),
                ]),
            ),
            (
                "minecraft:light_emission",
                nested([("emission", NbtTag::Byte(self.light.cast_signed()))]),
            ),
            (
                "minecraft:light_dampening",
                nested([("lightLevel", NbtTag::Byte(self.opacity.cast_signed()))]),
            ),
            ("minecraft:transformation", transformation(self.turn)),
        ])
    }
}

/// The files for the blocks in the resource pack, with their paths.
pub(super) fn pack_files(blocks: &[&'static Block]) -> Vec<(String, Vec<u8>)> {
    let mut files = BTreeMap::new();
    let mut textures = serde_json::Map::new();
    let mut sounds = serde_json::Map::from_iter([("format_version".into(), json!("1.21.40"))]);
    let mut models = BTreeMap::new();
    for block in blocks {
        let Some(pictures) = pictures(block) else {
            continue;
        };
        for (name, picture) in &pictures.files {
            let icon = icon(name);
            let path = format!("textures/blocks/{icon}");
            files.insert(format!("{path}.png"), picture.to_vec());
            textures.insert(icon, json!({ "textures": path }));
        }
        let sound = bedrock_sound(block.default_state.get_sound_type().name);
        sounds.insert(block.name.into(), json!({ "sound": sound }));
        for variant in Variants::of(block, pictures).list {
            if let Model::Boxes(boxes) = &variant.model {
                let name = variant.model.name();
                models
                    .entry(name)
                    .or_insert_with_key(|name| model(name, boxes));
            }
        }
    }
    if textures.is_empty() {
        return Vec::new();
    }
    let textures = json!({
        "resource_pack_name": "puffkin",
        "texture_name": "atlas.terrain",
        "padding": 8,
        "num_mip_levels": 4,
        "texture_data": textures,
    });
    let models = json!({
        "format_version": "1.12.0",
        "minecraft:geometry": models.into_values().collect::<Vec<_>>(),
    });
    files.extend(
        [
            ("textures/terrain_texture.json", textures),
            ("blocks.json", sounds.into()),
            ("models/blocks/puffkin.geo.json", models),
        ]
        .map(|(path, json)| (path.to_owned(), json.to_string().into_bytes())),
    );
    files.into_iter().collect()
}

/// A model of boxes that show the part of the pictures at their place, as models of Java do. The
/// x axis of models goes to the west.
fn model(name: &str, boxes: &[Cuboid]) -> Value {
    let cubes = boxes.iter().map(|cuboid| {
        let [x, y, z, to_x, to_y, to_z] = cuboid.map(pixels);
        // The left and the upper edge, and the size. Pictures on top and below are upside down.
        let side = |left: f32, top: f32, width: f32, height: f32| ([left, top], [width, height]);
        let uv = [
            side(to_x, PIXELS - z, x - to_x, z - to_z),
            side(to_x, to_z, x - to_x, z - to_z),
            side(PIXELS - to_x, PIXELS - to_y, to_x - x, to_y - y),
            side(x, PIXELS - to_y, to_x - x, to_y - y),
            side(z, PIXELS - to_y, to_z - z, to_y - y),
            side(PIXELS - to_z, PIXELS - to_y, to_z - z, to_y - y),
        ];
        let uv: serde_json::Map<_, _> = (SIDES.into_iter().zip(uv))
            .map(|(side, (uv, size))| {
                let uv = json!({ "uv": uv, "uv_size": size, "material_instance": side });
                (side.to_owned(), uv)
            })
            .collect();
        json!({
            "origin": [PIXELS / 2.0 - to_x, y, z - PIXELS / 2.0],
            "size": [to_x - x, to_y - y, to_z - z],
            "uv": uv,
        })
    });
    json!({
        "description": {
            "identifier": name,
            "texture_width": PIXELS,
            "texture_height": PIXELS,
            "visible_bounds_width": 2,
            "visible_bounds_height": 2,
            "visible_bounds_offset": [0.0, 0.5, 0.0],
        },
        "bones": [{ "name": "block", "pivot": [0, 0, 0], "cubes": cubes.collect::<Vec<_>>() }],
    })
}

/// What clients call the sounds of a block, such as those of its steps.
fn bedrock_sound(java: &str) -> &str {
    match java.strip_prefix("minecraft:").unwrap_or(java) {
        "cherry_sapling" | "crop" | "lily_pad" | "wet_grass" => "grass",
        "cobweb" => "web",
        "coral_block" => "coral",
        "decorated_pot_cracked" => "decorated_pot",
        "deepslate_tiles" => "deepslate_bricks",
        "flowering_azalea" => "azalea",
        "frogspawn" => "frog_spawn",
        "gilded_blackstone" | "nether_ore" => "nether_gold_ore",
        "hard_crop" => "wood",
        "moss" => "moss_block",
        "nether_bricks" => "nether_brick",
        "netherite_block" => "netherite",
        "polished_deepslate" => "deepslate",
        "resin_bricks" => "resin_brick",
        "rooted_dirt" => "dirt_with_roots",
        "slime_block" => "slime",
        "small_dripleaf" => "big_dripleaf",
        "spawner" => "mob_spawner",
        "vine" => "vines",
        "wart_block" => "nether_wart",
        "wool" => "cloth",
        same => same,
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, num::NonZero, sync::Arc};

    use puffkin_data::{
        chunk_status::ChunkStatus,
        custom_block::{self, Definition, Sides},
        custom_item,
        dimension::Dimension,
        item_stack::ItemStack,
    };
    use puffkin_protocol::{
        Packet,
        bedrock::{
            client::{CBlockActorData, CLevelEvent, CUpdateBlock, LevelEvent},
            network_item::NetworkItemDescriptor,
        },
        codec::var_uint::VarUInt,
        serial::{PacketRead, PacketWrite},
    };
    use puffkin_util::math::{position::BlockPos, vector2::Vector2};
    use puffkin_world::{
        chunk::ChunkData, cylindrical_chunk_iterator::Cylindrical, world::BlockFlags,
    };

    use super::*;
    use crate::{
        block::entities::barrel::BarrelBlockEntity,
        entity::player::Player,
        net::{
            ClientPlatform, GameProfile, PlayerConfig,
            bedrock::{
                BedrockClient,
                built_in_pack::built_in_pack,
                custom_items::{KnownItems, stack_from_client},
                level_chunk::CLevelChunk,
            },
        },
        test_support::{self, bedrock_client, bedrock_packets},
    };

    fn all(picture: &str) -> Sides {
        std::array::from_fn(|_| Some(picture.into()))
    }

    fn add(name: &str, base: &'static Block, pictures: Option<Pictures>) -> &'static Block {
        let definition = Definition {
            pictures,
            ..Definition::of(base)
        };
        custom_block::add(name, &Item::PAPER, definition).unwrap()
    }

    fn with_picture(name: &str, base: &'static Block) -> &'static Block {
        let pictures = Pictures {
            files: BTreeMap::from([(name.into(), b"png"[..].into())]),
            sides: all(name),
            variants: Vec::new(),
        };
        add(name, base, Some(pictures))
    }

    fn variants(block: &'static Block) -> Variants<'static> {
        Variants::of(block, pictures(block).unwrap())
    }

    fn of_the_game(name: &str) -> &'static NbtCompound {
        let block = BLOCKS_OF_THE_GAME.iter().find(|block| block.name == name);
        &block.unwrap().properties
    }

    #[test]
    fn states_have_the_ids_that_clients_work_out() {
        let stone = Block::STONE.default_state.id;
        assert_eq!(
            network_id("minecraft:stone", &[]),
            BlockState::to_be_network_id(stone)
        );
        for moisture in 0..=7u8 {
            let property = Block::FARMLAND.parse_property("moisture", &moisture.to_string());
            let state = Block::FARMLAND.default_state.id;
            let state = Block::FARMLAND.with_property(state, property.unwrap());
            assert_eq!(
                network_id(
                    "minecraft:farmland",
                    &[("moisturized_amount", moisture.into())]
                ),
                BlockState::to_be_network_id(state.unwrap())
            );
        }
    }

    /// What the original server says about its own blocks, which every client shows correctly.
    #[test]
    fn definitions_are_like_those_of_the_game() {
        for (name, base) in [
            ("minecraft:snow_bricks", &Block::SNOW_BRICKS),
            ("minecraft:red_shrub", &Block::RED_SHRUB),
        ] {
            let block = with_picture(&name.replace("minecraft", "like_the_game"), base);
            let [own] = <[_; 1]>::try_from(definitions(&[block])).ok().unwrap();
            let own = own.properties.get_compound("components").unwrap();
            let game = of_the_game(name).get_compound("components").unwrap();
            for (component, value) in &game.child_tags {
                let mut value = value.clone();
                if &**component == "minecraft:material_instances"
                    && let NbtTag::Compound(materials) = &mut value
                    && let Some(NbtTag::Compound(materials)) =
                        materials.child_tags.get_mut("materials")
                    && let Some(NbtTag::Compound(material)) = materials.child_tags.get_mut("*")
                {
                    material.put("texture", string(icon(block.name)));
                }
                // Java has another value, or nobody sees it
                let is_extra = [
                    "minecraft:destructible_by_mining",
                    "minecraft:connection_rule",
                    "minecraft:destruction_particles",
                    "minecraft:liquid_detection",
                    "minecraft:precipitation_interactions",
                    "minecraft:redstone_conductivity",
                ]
                .contains(&&**component);
                // The bush of the game is as wide as its block, that of Java isn't
                let is_wider = name.ends_with("shrub") && component.ends_with("selection_box");
                if !is_extra && !is_wider {
                    assert_eq!(own.get(component), Some(&value), "{component} of {name}");
                }
            }
        }
    }

    #[test]
    fn a_block_turns_as_those_of_the_game() {
        let furnace = with_picture("turns:machine", &Block::FURNACE);
        let Variants { list, of_states } = variants(furnace);
        // It looks the same when it is on, but for the light.
        assert_eq!(list.len(), 8);
        let game = of_the_game("minecraft:shelf_mushroom");
        let game = game.get_list("permutations").unwrap();
        for facing in ["south", "west", "east"] {
            let condition = format!("'minecraft:cardinal_direction') == '{facing}'");
            let turn = game.iter().find_map(|permutation| {
                let permutation = permutation.extract_compound()?;
                let fits = permutation.get_string("condition")?.contains(&condition);
                let components = permutation.get_compound("components").filter(|_| fits)?;
                components.get("minecraft:transformation")
            });
            let property = furnace.parse_property("facing", facing).unwrap();
            let state = furnace.default_state.id;
            let state = furnace.with_property(state, property).unwrap();
            let offset = state.as_u16() - furnace.states[0].id.as_u16();
            let variant = &list[of_states[usize::from(offset)]];
            assert_eq!(
                variant.components().get("minecraft:transformation"),
                turn,
                "{facing}"
            );
        }
    }

    #[test]
    fn a_model_is_the_same_for_all_directions() {
        let stairs = with_picture("same_model:stairs", &Block::OAK_STAIRS);
        let Variants { list, of_states } = variants(stairs);
        let straight: Vec<_> = (stairs.states.iter().zip(of_states))
            .filter(|(state, _)| {
                let mut properties = stairs.property_values(state.id);
                properties.any(|property| property.value_str() == "straight")
            })
            .map(|(_, variant)| &list[variant])
            .collect();
        let models: BTreeSet<_> = straight.iter().map(|stairs| stairs.model.name()).collect();
        let turns: BTreeSet<_> = straight.iter().map(|stairs| stairs.turn).collect();
        // On the floor and below the ceiling
        assert_eq!((models.len(), turns.len()), (2, 4));
        assert_eq!(list[0].collision.len(), 2);

        let log = with_picture("same_model:log", &Block::OAK_LOG);
        let turns: Vec<_> = (variants(log).list.iter()).map(|log| log.turn).collect();
        assert_eq!(turns, [[0, 0, 0], [0, 0, 3], [3, 0, 0]]);
    }

    #[test]
    fn boxes_turn_back_into_their_model() {
        // At the south, the west and the floor
        let in_model = [0, 0, 128, 64, 32, 256];
        for (turn, in_world) in [
            ([0, 0, 0], in_model),
            // To the west, so its back is in the east and its left side in the south
            ([0, 1, 0], [128, 0, 192, 256, 32, 256]),
            ([0, 2, 0], [192, 0, 0, 256, 32, 128]),
            ([0, 3, 0], [0, 0, 0, 128, 32, 64]),
            // Up, so its back is on the floor and its lower side in the north
            ([1, 0, 0], [0, 0, 0, 64, 128, 32]),
            // To the east, so its lower side is in the west and its left side on top
            ([0, 0, 3], [0, 192, 128, 32, 256, 256]),
        ] {
            assert_eq!(before(turn, in_world), in_model, "{turn:?}");
        }
    }

    #[test]
    fn states_have_their_pictures() {
        let lit = Block::REDSTONE_LAMP.parse_property("lit", "true").unwrap();
        let mut on_top: Sides = [const { None }; 6];
        on_top[1] = Some("pictures:top".into());
        let name = "pictures:lamp";
        let pictures = Pictures {
            files: [name, "pictures:on", "pictures:top"]
                .map(|name| (name.into(), name.as_bytes().into()))
                .into(),
            sides: all(name),
            variants: vec![(Vec::new(), on_top), (vec![lit], all("pictures:on"))],
        };
        let lamp = add(name, &Block::REDSTONE_LAMP, Some(pictures));
        let [definition] = <[_; 1]>::try_from(definitions(&[lamp])).ok().unwrap();
        let textures = |components: &NbtCompound| {
            let materials = components.get_compound("minecraft:material_instances")?;
            let materials = materials.get_compound("materials")?;
            let texture = |side: &str| materials.get_compound(side)?.get_string("texture");
            Some(["*", "up", "down"].map(|side| texture(side).map(str::to_owned)))
        };
        let expect = |names: [Option<&str>; 3]| Some(names.map(|name| name.map(str::to_owned)));
        let properties = &definition.properties;
        assert_eq!(
            textures(properties.get_compound("components").unwrap()),
            expect([
                Some("pictures.lamp"),
                Some("pictures.top"),
                Some("pictures.lamp")
            ])
        );
        let permutations = properties.get_list("permutations").unwrap();
        let [on] = permutations else {
            panic!("{permutations:?}");
        };
        let on = on.extract_compound().unwrap();
        assert_eq!(
            on.get_string("condition"),
            Some("query.block_state('puffkin:variant') == 1")
        );
        let on = on.get_compound("components").unwrap();
        assert_eq!(textures(on), expect([Some("pictures.on"), None, None]));
        // It says nothing else that the lamp that is off says too
        let names: BTreeSet<_> = on.child_tags.keys().map(|name| &**name).collect();
        let changed = ["minecraft:light_emission", "minecraft:material_instances"];
        assert_eq!(names, changed.into());

        let files: BTreeMap<_, _> = pack_files(&[lamp]).into_iter().collect();
        assert_eq!(files["textures/blocks/pictures.on.png"], b"pictures:on");
        let list: Value = serde_json::from_slice(&files["textures/terrain_texture.json"]).unwrap();
        let path = &list["texture_data"]["pictures.top"]["textures"];
        assert_eq!(path, "textures/blocks/pictures.top");
        let sounds: Value = serde_json::from_slice(&files["blocks.json"]).unwrap();
        assert_eq!(sounds[name]["sound"], "glass");
    }

    #[test]
    fn many_variants_need_more_digits() {
        assert_eq!(digits(0, 1), [("puffkin:variant", 0)]);
        assert_eq!(digits(15, 16), [("puffkin:variant", 15)]);
        assert_eq!(
            digits(40, 41),
            [("puffkin:variant", 8), ("puffkin:variant_16", 2)]
        );
        assert_eq!(digits(300, 301).len(), 3);
        let wall = with_picture("digits:wall", &Block::COBBLESTONE_WALL);
        let count = variants(wall).list.len();
        assert!(count > 16);
        let ids: BTreeSet<_> = (0..count)
            .map(|variant| network_id(wall.name, &digits(variant, count)))
            .collect();
        assert_eq!(ids.len(), count);
    }

    #[test]
    fn a_client_sees_the_blocks_it_joined_with() {
        let plain = add("known:plain", &Block::STONE, None);
        let ore = with_picture("known:ore", &Block::IRON_ORE);
        let known = KnownBlocks::new(&[plain, ore]);
        let later = with_picture("known:later", &Block::IRON_ORE);
        let _ = KnownBlocks::new(&[plain, ore, later]);

        let of_base = |block: &Block| BlockState::to_be_network_id(block.default_state.id.base());
        for block in [plain, later] {
            let state = block.default_state.id;
            assert!(!known.shows(state));
            assert_eq!(known.network_id(state), of_base(block));
        }
        let state = ore.default_state.id;
        assert!(known.shows(state) && !KnownBlocks::default().shows(state));
        assert_eq!(KnownBlocks::default().network_id(state), of_base(ore));
        assert_eq!(
            known.network_id(state),
            network_id("known:ore", &[("puffkin:variant", 0)])
        );
    }

    #[test]
    fn the_item_of_a_block_shows_the_block() {
        let add = |name: &str, picture| {
            let item = custom_item::add(name, &Item::PAPER, Vec::new(), picture).unwrap();
            let definition = Definition {
                pictures: pictures(with_picture("item_of:model", &Block::IRON_ORE)).cloned(),
                ..Definition::of(&Block::IRON_ORE)
            };
            (item, custom_block::add(name, item, definition).unwrap())
        };
        let (item, ore) = add("item_of:ore", None);
        let (drawn, with_item) = add("item_of:drawn", Some(b"png"[..].into()));
        let blocks = custom_block::all();
        let known = KnownBlocks::new(&blocks);
        let items = KnownItems::new(&custom_item::all(), known, None, Locale::EnUs);

        let id = known.item_id(ore.default_state.id);
        let shown = items.stack(&ItemStack::new(3, item));
        let state = known.network_id(ore.default_state.id);
        assert_eq!((shown.id, shown.stack_size), (id, 3));
        assert_eq!((shown.aux_value.0, shown.block_runtime_id.0), (0, state));
        let wrapped = items.wrapped_stack(&ItemStack::new(3, item));
        assert_eq!(
            (wrapped.id, wrapped.block_runtime_id.0),
            (id, state.cast_signed())
        );
        let sent = NetworkItemDescriptor {
            id: VarInt(id.into()),
            stack_size: 2,
            ..Default::default()
        };
        let read = stack_from_client(&sent).unwrap();
        assert_eq!((read.item, read.item_count), (item, 2));

        // A picture of the item wins, but displays of the block hold the block
        let shown = items.stack(&ItemStack::new(1, drawn));
        assert!(shown.id > 0 && shown.block_runtime_id.0 == 0);
        let list = super::items(&blocks);
        let held = known.item_id(with_item.default_state.id);
        let held = list.iter().find(|item| item.item_id == held).unwrap();
        assert_eq!(held.item_name, "item_of:item.drawn");
    }

    /// Those of the packets for a client that are of this kind.
    async fn sent<P: Packet + PacketRead>(client: &BedrockClient) -> Vec<P> {
        let packets = bedrock_packets(client).await;
        let read = packets.iter().filter_map(|packet| {
            let mut payload = packet.as_ref();
            let id = VarUInt::read(&mut payload).ok()?.0 as i32;
            (id == P::PACKET_ID).then(|| P::read(&mut payload).ok())?
        });
        read.collect()
    }

    /// The world only tells those of a block who knew it when they joined.
    #[tokio::test]
    async fn players_see_a_block_or_its_base() -> Result<(), Box<dyn std::error::Error>> {
        const POSITION: BlockPos = BlockPos::new(0, 64, 0);

        let folder = tempfile::tempdir()?;
        let server = test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let mut chunk = ChunkData::empty_sync(0, 0);
        Arc::get_mut(&mut chunk).ok_or("the chunk is used")?.status = ChunkStatus::Full;
        world.level.loaded_chunks.insert(Vector2::new(0, 0), chunk);

        let crate_block = with_picture("world:crate", &Block::BARREL);
        let state = crate_block.default_state.id;
        let base = BlockState::to_be_network_id(Block::BARREL.default_state.id);
        let knows_it = bedrock_client(&server).await?;
        knows_it.built_in_pack.store(built_in_pack());
        let was_there_before = bedrock_client(&server).await?;
        let own = knows_it.known_blocks().network_id(state);
        assert_ne!(own, base);
        for client in [&knows_it, &was_there_before] {
            let profile = GameProfile {
                id: uuid::Uuid::new_v4(),
                name: "Viewer".into(),
                properties: arc_swap::ArcSwap::default(),
                profile_actions: None,
            };
            let player = Arc::new(Player::new(
                Arc::new(ClientPlatform::Bedrock(client.clone())),
                profile,
                PlayerConfig::default(),
                &world,
                puffkin_util::GameMode::Survival,
            ));
            let view = Cylindrical::new(Vector2::new(0, 0), NonZero::new(2).unwrap());
            player.watched_section.store(view);
            assert!(server.admit_player(&world, &player));
        }

        let shown = async |client: &BedrockClient| {
            let updates = sent::<CUpdateBlock>(client).await;
            // The other layer has the water
            let updates = updates.iter().filter(|update| update.layer.0 == 0);
            let ids = updates.map(|update| update.block_runtime_id.0);
            ids.collect::<Vec<_>>()
        };

        world.set_block_state(&POSITION, state, BlockFlags::NOTIFY_ALL);
        world.flush_block_updates();
        assert_eq!(shown(&knows_it).await, [own]);
        assert_eq!(shown(&was_there_before).await, [base]);
        // Several changes in a section go another way
        world.queue_block_updates(&[(POSITION, state), (POSITION.up(), state)]);
        world.flush_block_updates();
        assert_eq!(shown(&knows_it).await, [own; 2]);
        assert_eq!(shown(&was_there_before).await, [base; 2]);

        // The barrel of the game needs its block actor, and the own block has none
        world.add_block_entity(Arc::new(BarrelBlockEntity::new(POSITION)));
        assert!(sent::<CBlockActorData>(&knows_it).await.is_empty());
        assert_eq!(sent::<CBlockActorData>(&was_there_before).await.len(), 1);
        let chunk = world.level.loaded_chunks.get(&Vector2::new(0, 0));
        let chunk = chunk.ok_or("the chunk is gone")?.value().clone();
        for (client, count) in [(&knows_it, 0), (&was_there_before, 1)] {
            let known_blocks = client.known_blocks();
            let actors = world.bedrock_chunk_block_actors(&chunk, known_blocks);
            assert_eq!(actors.len(), count);
            let (encoded, _) = CLevelChunk::encode_chunk(&chunk, 0, false, known_blocks, &actors)?;
            for (id, is_there) in [(own, count == 0), (base, count == 1)] {
                let mut bytes = Vec::new();
                VarInt(id.cast_signed()).write(&mut bytes)?;
                let mut parts = encoded.windows(bytes.len());
                assert_eq!(parts.any(|part| part == bytes), is_there);
            }
        }

        world.break_block(&POSITION, None, BlockFlags::NOTIFY_ALL);
        for (client, id) in [(&knows_it, own), (&was_there_before, base)] {
            let events = sent::<CLevelEvent>(client).await;
            let particles = LevelEvent::ParticlesDestroyBlock as i32;
            let of_block = events.iter().find(|event| event.event_id.0 == particles);
            let of_block = of_block.ok_or("no particles")?;
            assert_eq!(of_block.data.0, id.cast_signed());
        }
        server.shutdown().await;
        Ok(())
    }

    #[test]
    fn some_blocks_have_to_be_those_of_the_game() {
        for base in [&Block::STONE, &Block::CHEST, &Block::PACKED_ICE] {
            assert!(can_have_pictures(base), "{}", base.name);
        }
        for base in [
            &Block::LADDER,
            &Block::SLIME_BLOCK,
            &Block::COBWEB,
            &Block::OAK_SIGN,
            &Block::LECTERN,
            &Block::PISTON,
        ] {
            assert!(!can_have_pictures(base), "{}", base.name);
        }
    }
}
