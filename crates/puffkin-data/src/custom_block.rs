//! Blocks that data packs add.
//!
//! They have the ids after those of the built-in ones, in the order in which they came, so they
//! are saved by name. Chunks keep the ids of their states, so they stay until the server stops.
//!
//! Java clients only know the blocks of the game. They get [`BlockStateId::for_java`] instead,
//! and the world shows them the block with a display. Bedrock clients can learn of blocks when they
//! join. They get [`BlockStateId::on_bedrock`] if the block has pictures for them.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ptr;
use std::sync::atomic::{AtomicPtr, AtomicU16, AtomicUsize, Ordering};
use std::sync::{LazyLock, OnceLock, PoisonError, RwLock};

use crate::block_properties::SOUND_TYPES;
use crate::block_state::with_changes;
use crate::item::Item;
use crate::map_color::MapColor;
use crate::tag;
use crate::{Block, BlockId, BlockState, BlockStateId, Property, PropertyKey};
use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

/// How many states packs can add. The highest id stands for no state in some places.
const MAX_STATES: usize = (u16::MAX - BlockStateId::COUNT) as usize;

/// The added states by their id, without a lock, because the world looks them up all the time.
static STATES: [AtomicPtr<BlockState>; MAX_STATES] =
    [const { AtomicPtr::new(ptr::null_mut()) }; MAX_STATES];
/// The ids of the blocks that they belong to.
static BLOCKS_OF_STATES: [AtomicU16; MAX_STATES] = [const { AtomicU16::new(0) }; MAX_STATES];
/// The added blocks by their id. Each has at least one state.
static BLOCKS: [AtomicPtr<Block>; MAX_STATES] =
    [const { AtomicPtr::new(ptr::null_mut()) }; MAX_STATES];

/// How many blocks there are, with those that are missing.
static BLOCK_COUNT: AtomicUsize = AtomicUsize::new(0);

#[derive(Default)]
struct Names {
    defined: HashMap<&'static str, &'static Block>,
    missing: HashMap<SavedState, BlockStateId>,
    missing_names: HashSet<&'static str>,
    state_count: usize,
}

static NAMES: LazyLock<RwLock<Names>> = LazyLock::new(RwLock::default);

/// The name and the properties of a state, as a world saves them.
type SavedState = (Box<str>, Box<[(Box<str>, Box<str>)]>);

/// What sets an added block apart from those of the game.
#[derive(Debug)]
pub struct CustomBlock {
    /// The block of the game that it works like, with the same states.
    pub base: &'static Block,
    /// What Java clients get for each state.
    on_java: Box<[BlockStateId]>,
    /// Whether Java clients see it as a display.
    pub has_display: bool,
    /// Whether Java clients can break it by themselves, because what they get is as hard.
    pub breaks_by_itself: bool,
    /// The ids of its states for Bedrock clients, once one could learn of it.
    pub on_bedrock: OnceLock<Box<[u32]>>,
    /// The properties that were saved with a block that nothing defines any more.
    missing: Option<Box<[(Box<str>, Box<str>)]>>,
    definition: Definition,
}

impl CustomBlock {
    /// What Bedrock clients see. Without any it is the base for them.
    #[must_use]
    pub const fn pictures(&self) -> Option<&Pictures> {
        self.definition.pictures.as_ref()
    }

    #[must_use]
    pub const fn definition(&self) -> &Definition {
        &self.definition
    }
}

/// The pictures of a block for Bedrock clients, which don't get the resource pack of Java.
#[derive(Clone, Debug, PartialEq)]
pub struct Pictures {
    /// The PNG files by their names.
    pub files: BTreeMap<Box<str>, Box<[u8]>>,
    /// The sides of a block that faces north and stands upright. Each has a picture.
    pub sides: Sides,
    /// What is different in the states with these properties. Later ones win.
    pub variants: Vec<(Vec<Property>, Sides)>,
}

/// The names of pictures in the order of [`BlockDirection`].
pub type Sides = [Option<Box<str>>; 6];

impl Pictures {
    /// The names of the pictures for the sides of a state.
    #[must_use]
    pub fn of(&self, state: BlockStateId) -> [&str; 6] {
        let properties: Vec<_> = state.to_block().property_values(state).collect();
        let fits = |wanted: &[Property]| wanted.iter().all(|one| properties.contains(one));
        let variants = self.variants.iter().filter(|(wanted, _)| fits(wanted));
        let sides = variants.fold(self.sides.each_ref(), |sides, (_, other)| {
            std::array::from_fn(|side| other[side].as_ref().map_or(sides[side], |_| &other[side]))
        });
        sides.map(|name| name.as_deref().unwrap_or_default())
    }
}

/// What a pack says about a block. Everything that is `None` is as in the base.
#[derive(Clone, Debug, PartialEq)]
pub struct Definition {
    pub base: &'static Block,
    /// -1 for a block that only creative players break.
    pub hardness: Option<f32>,
    pub blast_resistance: Option<f32>,
    /// From 0 to 15.
    pub light: Option<u8>,
    pub requires_tool: Option<bool>,
    /// The index of [`SOUND_TYPES`].
    pub sound: Option<u8>,
    pub map_color: Option<u8>,
    /// The block that Java clients get, with the properties that it always has.
    pub on_java: Option<(&'static Block, Vec<Property>)>,
    pub has_display: bool,
    pub pictures: Option<Pictures>,
}

impl Definition {
    #[must_use]
    pub const fn of(base: &'static Block) -> Self {
        Self {
            base,
            hardness: None,
            blast_resistance: None,
            light: None,
            requires_tool: None,
            sound: None,
            map_color: None,
            on_java: None,
            has_display: true,
            pictures: None,
        }
    }

    /// What Java clients get for a state of the base.
    fn stand_in(&self, state: &BlockState) -> BlockStateId {
        let Some((block, fixed)) = &self.on_java else {
            return if self.has_display {
                stand_in(self.base, state)
            } else {
                state.id
            };
        };
        let id = block.with_properties_of(self.base, state.id);
        block.apply_properties(id, fixed)
    }
}

/// The index of a sound type in [`SOUND_TYPES`], by its full name.
#[must_use]
pub fn sound_type(name: &str) -> Option<u8> {
    let index = SOUND_TYPES.iter().position(|sound| sound.name == name)?;
    u8::try_from(index).ok()
}

/// The id of a color on maps, such as `color_red`.
#[must_use]
pub fn map_color(name: &str) -> Option<u8> {
    MapColor::from_name(name).map(|color| color.id)
}

/// The block that Java clients collide with and that they don't see, if there is one. Anything
/// else has to be the base, and the display covers it.
fn stand_in(base: &'static Block, state: &BlockState) -> BlockStateId {
    let is_slippery = base.slipperiness != Block::STONE.slipperiness;
    let invisible = if is_slippery || base.moves_players_differently() {
        None
    } else if state.is_full_cube() {
        Some(&Block::BARRIER)
    } else if state.collision_shapes.is_empty() {
        Some(&Block::STRUCTURE_VOID)
    } else {
        None
    };
    let is_wet = Property::Waterlogged(true);
    invisible
        .map(|block| block.default_state.id)
        .and_then(|id| {
            if state.is_waterlogged() {
                id.to_block().with_property(id, is_wet)
            } else {
                Some(id)
            }
        })
        .unwrap_or(state.id)
}

impl Names {
    fn add(
        &mut self,
        name: &'static str,
        item_id: u16,
        definition: Definition,
        missing: Option<Box<[(Box<str>, Box<str>)]>>,
    ) -> Result<&'static Block, String> {
        let base = definition.base;
        let count = if missing.is_some() {
            1
        } else {
            base.states.len()
        };
        let first = self.state_count;
        if first + count > MAX_STATES {
            return Err("there are too many states of blocks".to_owned());
        }
        let index = BLOCK_COUNT.load(Ordering::Relaxed);
        let id = BlockId::added(BlockId::COUNT + index as u16);
        let states: Vec<BlockState> = base.states[..count]
            .iter()
            .enumerate()
            .map(|(offset, state)| {
                let id = BlockStateId::added(BlockStateId::COUNT + (first + offset) as u16);
                with_changes(state, id, &definition)
            })
            .collect();
        let states: &'static [BlockState] = Box::leak(states.into());
        let default = base.default_state.id.as_u16() - base.states[0].id.as_u16();
        let on_java: Box<[_]> = base.states[..count]
            .iter()
            .map(|state| definition.stand_in(state))
            .collect();
        let same_hardness = |hardness| hardness == base.hardness;
        let breaks_by_itself = definition.hardness.is_none_or(same_hardness)
            && definition.requires_tool.is_none()
            && on_java.iter().all(|state| state.to_block() == base);
        let loot_table = match name.split_once(':') {
            Some((namespace, path)) if missing.is_none() => {
                Some(&*format!("{namespace}:blocks/{path}").leak())
            }
            _ => None,
        };
        let block = Block {
            id,
            name,
            item_id,
            states,
            default_state: states.get(usize::from(default)).unwrap_or(&states[0]),
            hardness: definition.hardness.unwrap_or(base.hardness),
            blast_resistance: definition.blast_resistance.unwrap_or(base.blast_resistance),
            map_color: definition.map_color.unwrap_or(base.map_color),
            loot_table,
            custom: Some(Box::leak(Box::new(CustomBlock {
                base,
                on_java,
                has_display: definition.has_display,
                breaks_by_itself,
                on_bedrock: OnceLock::new(),
                missing,
                definition,
            }))),
            ..base.clone()
        };
        let block: &'static Block = Box::leak(Box::new(block));
        for (offset, state) in states.iter().enumerate() {
            let slot = first + offset;
            BLOCKS_OF_STATES[slot].store(id.as_u16(), Ordering::Relaxed);
            STATES[slot].store(ptr::from_ref(state).cast_mut(), Ordering::Release);
        }
        BLOCKS[index].store(ptr::from_ref(block).cast_mut(), Ordering::Release);
        BLOCK_COUNT.store(index + 1, Ordering::Release);
        self.state_count += count;
        Ok(block)
    }
}

/// Adds the block `name`, whose item is `item`, for as long as the server runs. Adding the same
/// one again changes nothing.
///
/// # Errors
/// The block is there already and differs, or there is no room for it.
pub fn add(
    name: &str,
    item: &'static Item,
    definition: Definition,
) -> Result<&'static Block, String> {
    let mut names = NAMES.write().unwrap_or_else(PoisonError::into_inner);
    if let Some(block) = names.defined.get(name).copied() {
        let same = block.item_id == item.id
            && (block.custom).is_some_and(|custom| custom.definition == definition);
        let changed = "it changed, which takes a restart of the server";
        return same.then_some(block).ok_or_else(|| changed.to_owned());
    }
    let name: &'static str = Box::leak(name.into());
    let block = names.add(name, item.id, definition, None)?;
    names.defined.insert(name, block);
    Ok(block)
}

/// What stands for a saved state whose block nothing defines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Missing {
    pub state: BlockStateId,
    /// Nobody asked for a state of this block before.
    pub is_new_name: bool,
}

/// The state that stands for a saved one whose block nothing defines. The world keeps its name and
/// its properties, so that the block is back with its pack.
///
/// # Errors
/// There is no room for it.
pub fn missing(name: &str, properties: &[(&str, &str)]) -> Result<Missing, String> {
    let properties: Box<[_]> = properties
        .iter()
        .map(|(key, value)| (Box::from(*key), Box::from(*value)))
        .collect();
    let saved = (Box::from(name), properties);
    let known = |names: &Names| {
        names.missing.get(&saved).map(|state| Missing {
            state: *state,
            is_new_name: false,
        })
    };
    if let Some(missing) = known(&NAMES.read().unwrap_or_else(PoisonError::into_inner)) {
        return Ok(missing);
    }
    let mut names = NAMES.write().unwrap_or_else(PoisonError::into_inner);
    if let Some(missing) = known(&names) {
        return Ok(missing);
    }
    // Nobody breaks it by mistake, and everybody sees that something is there.
    let definition = Definition {
        on_java: Some((&Block::BEDROCK, Vec::new())),
        has_display: false,
        ..Definition::of(&Block::BEDROCK)
    };
    let name: &'static str = Box::leak(name.into());
    let block = names.add(name, Item::AIR.id, definition, Some(saved.1.clone()))?;
    let state = block.default_state.id;
    names.missing.insert(saved, state);
    Ok(Missing {
        state,
        is_new_name: names.missing_names.insert(name),
    })
}

/// Turns the names of added blocks in an entry of a registry into those of blocks that clients
/// know, and tells if there were any. A client can't read the entry otherwise.
pub fn show_blocks(nbt: &mut NbtCompound) -> bool {
    let mut changed = false;
    for (key, value) in &mut nbt.child_tags {
        // Of a state, a single block, and a set of them.
        let names = matches!(&**key, "Name" | "block" | "blocks" | "immune_blocks");
        changed |= show_blocks_in(value, names);
    }
    changed
}

fn show_blocks_in(value: &mut NbtTag, names: bool) -> bool {
    match value {
        NbtTag::String(name) if names => {
            let added = by_name(name).and_then(|block| block.custom);
            if let Some(custom) = added {
                *name = custom.base.full_name().into();
            }
            added.is_some()
        }
        NbtTag::Compound(inside) => show_blocks(inside),
        NbtTag::List(values) => values.iter_mut().fold(false, |changed, value| {
            changed | show_blocks_in(value, names)
        }),
        _ => false,
    }
}

fn raw(id: i32, get: impl Fn(BlockStateId) -> BlockStateId) -> i32 {
    if id < i32::from(BlockStateId::COUNT) {
        return id;
    }
    let state = u16::try_from(id).ok().and_then(BlockStateId::from_raw);
    state.map_or(id, |state| get(state).as_u16().into())
}

/// [`BlockStateId::for_java`] for a number in a packet.
#[must_use]
pub fn raw_for_java(id: i32) -> i32 {
    raw(id, BlockStateId::for_java)
}

/// [`BlockStateId::seen_on_java`] for a number in a packet.
#[must_use]
pub fn raw_seen_on_java(id: i32) -> i32 {
    raw(id, BlockStateId::seen_on_java)
}

/// Whether there are any, or a world has some that are missing.
#[inline]
#[must_use]
pub fn exist() -> bool {
    BLOCK_COUNT.load(Ordering::Relaxed) > 0
}

/// The blocks that packs define so far, in the order of their ids.
#[must_use]
pub fn all() -> Vec<&'static Block> {
    (0..BLOCK_COUNT.load(Ordering::Acquire))
        .filter_map(by_index)
        .filter(|block| block.custom.is_some_and(|custom| custom.missing.is_none()))
        .collect()
}

/// The first ids that no block and no state has, neither of the game nor added.
#[must_use]
pub fn end_of_ids() -> (u16, u16) {
    let last = BLOCK_COUNT.load(Ordering::Acquire).checked_sub(1);
    let states = last
        .and_then(by_index)
        .and_then(|block| block.states.last());
    last.zip(states)
        .map_or((BlockId::COUNT, BlockStateId::COUNT), |(last, state)| {
            (BlockId::COUNT + last as u16 + 1, state.id.as_u16() + 1)
        })
}

pub(crate) fn by_name(name: &str) -> Option<&'static Block> {
    if !exist() || !name.contains(':') {
        return None;
    }
    let names = NAMES.read().unwrap_or_else(PoisonError::into_inner);
    names.defined.get(name).copied()
}

fn by_index(index: usize) -> Option<&'static Block> {
    let block = BLOCKS.get(index)?.load(Ordering::Acquire);
    // SAFETY: `Names::add` is the only one to store a pointer, always to a leaked block that
    // nobody changes.
    unsafe { block.as_ref() }
}

fn state_by_index(index: usize) -> Option<&'static BlockState> {
    let state = STATES.get(index)?.load(Ordering::Acquire);
    // SAFETY: as in `by_index`.
    unsafe { state.as_ref() }
}

/// The block with an id that is not built in.
#[cold]
pub(crate) fn block(id: BlockId) -> &'static Block {
    let index = usize::from(id.as_u16() - BlockId::COUNT);
    by_index(index).unwrap_or_else(|| Block::from_id(BlockId::AIR))
}

/// The state with an id that is not built in.
#[cold]
pub(crate) fn state(id: BlockStateId) -> &'static BlockState {
    let index = usize::from(id.as_u16() - BlockStateId::COUNT);
    state_by_index(index).unwrap_or_else(|| BlockState::from_id(BlockStateId::AIR))
}

/// The block of a state whose id is not built in.
#[cold]
pub(crate) fn block_of(id: BlockStateId) -> BlockId {
    let index = usize::from(id.as_u16() - BlockStateId::COUNT);
    BLOCKS_OF_STATES
        .get(index)
        .and_then(|block| BlockId::from_raw(block.load(Ordering::Relaxed)))
        .unwrap_or(BlockId::AIR)
}

impl BlockId {
    /// The block with this id, also an added one. [`Self::new`] only knows those of the game.
    #[must_use]
    pub fn from_raw(id: u16) -> Option<Self> {
        Self::new(id).or_else(|| {
            let index = id.checked_sub(Self::COUNT)?;
            by_index(index.into()).map(|block| block.id)
        })
    }

    #[inline]
    #[must_use]
    pub const fn is_custom(self) -> bool {
        self.as_u16() >= Self::COUNT
    }

    /// The block of the game that it works like, which is the block itself if it is one.
    #[inline]
    #[must_use]
    pub fn base(self) -> Self {
        if self.is_custom() {
            block(self).base_id()
        } else {
            self
        }
    }
}

impl BlockStateId {
    /// The state with this id, also an added one. [`Self::new`] only knows those of the game.
    #[must_use]
    pub fn from_raw(id: u16) -> Option<Self> {
        Self::new(id).or_else(|| {
            let index = id.checked_sub(Self::COUNT)?;
            state_by_index(index.into()).map(|state| state.id)
        })
    }

    /// Like [`Self::from_raw`], with air for an id without a state.
    #[must_use]
    pub fn from_raw_or_air(id: u16) -> Self {
        Self::from_raw(id).unwrap_or(Self::AIR)
    }

    #[inline]
    #[must_use]
    pub const fn is_custom(self) -> bool {
        self.as_u16() >= Self::COUNT
    }

    /// The state of the base, which is the state itself if the game has it.
    #[inline]
    #[must_use]
    pub fn base(self) -> Self {
        if self.is_custom() {
            self.with_custom(|custom, offset| custom.base.states[offset].id)
        } else {
            self
        }
    }

    /// What Java clients get for a block in the world. They may not see it, because a display
    /// does the rest.
    #[inline]
    #[must_use]
    pub fn for_java(self) -> Self {
        if self.is_custom() {
            self.with_custom(|custom, offset| custom.on_java[offset])
        } else {
            self
        }
    }

    /// What Java clients get for a block that is not in the world, such as one that falls, and for
    /// its particles. They always see it.
    #[must_use]
    pub fn seen_on_java(self) -> Self {
        if self.is_custom() {
            self.with_custom(|custom, offset| {
                if custom.has_display {
                    custom.base.states[offset].id
                } else {
                    custom.on_java[offset]
                }
            })
        } else {
            self
        }
    }

    /// What Bedrock clients get that know the block, if it is one of its own for them.
    #[must_use]
    pub fn on_bedrock(self) -> Option<u32> {
        let block = self.to_block();
        let ids = block.custom?.on_bedrock.get()?;
        let offset = self.as_u16().checked_sub(block.states[0].id.as_u16())?;
        ids.get(usize::from(offset)).copied()
    }

    #[cold]
    fn with_custom(self, get: impl FnOnce(&CustomBlock, usize) -> Self) -> Self {
        let block = self.to_block();
        let offset = self.as_u16() - block.states[0].id.as_u16();
        block
            .custom
            .map_or(Self::AIR, |custom| get(custom, offset.into()))
    }
}

impl Block {
    /// The block of the game that it works like. That is the block itself if it is one.
    #[must_use]
    pub const fn base(&self) -> &Self {
        match self.custom {
            Some(custom) => custom.base,
            None => self,
        }
    }

    /// The id of [`Self::base`]. The world asks for it all the time, so it only looks at the id of
    /// a block of the game.
    #[inline]
    #[must_use]
    pub const fn base_id(&self) -> BlockId {
        if self.id.is_custom() {
            self.base().id
        } else {
            self.id
        }
    }

    /// Whether players move on it or in it in another way than with stone, apart from how slippery
    /// it is. Clients move their player by themselves, so they have to know that from the block.
    #[must_use]
    pub fn moves_players_differently(&self) -> bool {
        let stone = &Self::STONE;
        let base = self.base();
        base.velocity_multiplier != stone.velocity_multiplier
            || base.jump_velocity_multiplier != stone.jump_velocity_multiplier
            || base.bounce_restitution != stone.bounce_restitution
            || tag::Block::MINECRAFT_CLIMBABLE
                .built_in_ids()
                .contains(&base.id.as_u16())
            // Vanilla `Entity.makeStuckInBlock`
            || matches!(
                base.id,
                BlockId::COBWEB | BlockId::POWDER_SNOW | BlockId::SWEET_BERRY_BUSH
            )
    }

    /// Whether packs can add blocks that work like it. Every block has to have an item. The code
    /// of some names parts of them that an added block doesn't have, such as the stem of a plant,
    /// and clients open the screens of others by themselves.
    #[must_use]
    pub fn can_be_base(&self) -> bool {
        self.custom.is_none()
            && self.item_id != Item::AIR.id
            && !matches!(
                self.id,
                BlockId::BAMBOO
                    | BlockId::BIG_DRIPLEAF
                    | BlockId::CAVE_VINES
                    | BlockId::CHAIN_COMMAND_BLOCK
                    | BlockId::CHORUS_FLOWER
                    | BlockId::COMMAND_BLOCK
                    | BlockId::CREAKING_HEART
                    | BlockId::FLOWER_POT
                    | BlockId::JIGSAW
                    | BlockId::KELP
                    | BlockId::PALE_MOSS_CARPET
                    | BlockId::REDSTONE_WIRE
                    | BlockId::REPEATING_COMMAND_BLOCK
                    | BlockId::STRUCTURE_BLOCK
                    | BlockId::TEST_BLOCK
                    | BlockId::TEST_INSTANCE_BLOCK
                    | BlockId::TRIPWIRE
                    | BlockId::TRIPWIRE_HOOK
                    | BlockId::TWISTING_VINES
                    | BlockId::WEEPING_VINES
            )
    }

    /// Whether it behaves like the block `vanilla`.
    #[inline]
    #[must_use]
    pub fn works_like(&self, vanilla: &Self) -> bool {
        self.base_id() == vanilla.id
    }

    /// The state of this block for one of its base. Any other state stays as it is. Code for the
    /// base can name it instead of the block that it works for.
    #[inline]
    #[must_use]
    pub fn own_state(&self, id: BlockStateId) -> BlockStateId {
        if !self.id.is_custom() {
            return id;
        }
        let offset = self
            .custom
            .and_then(|custom| id.as_u16().checked_sub(custom.base.states[0].id.as_u16()));
        offset
            .and_then(|offset| self.states.get(usize::from(offset)))
            .map_or(id, |state| state.id)
    }

    /// The blocks of the game and those that packs add.
    pub fn all() -> impl Iterator<Item = &'static Self> {
        (0..)
            .map_while(BlockId::new)
            .map(Self::from_id)
            .chain(all())
    }

    /// The name with its namespace.
    #[must_use]
    pub fn full_name(&self) -> Cow<'static, str> {
        if self.custom.is_some() {
            Cow::Borrowed(self.name)
        } else {
            Cow::Owned(format!("minecraft:{}", self.name))
        }
    }

    /// Whether this stands for a block that nothing defines.
    #[must_use]
    pub fn is_missing(&self) -> bool {
        self.custom.is_some_and(|custom| custom.missing.is_some())
    }

    /// The block that players place with an item.
    #[must_use]
    pub fn from_item(item: &Item) -> Option<&'static Self> {
        let added = (item.custom.is_some()).then(|| by_name(item.registry_key));
        added
            .flatten()
            .or_else(|| Self::from_item_id(item.base().id))
    }

    /// The names and the values of the properties of a state, as a world saves them.
    pub fn saved_properties(&self, id: BlockStateId) -> Vec<(&'static str, &'static str)> {
        if let Some(missing) = self.custom.and_then(|custom| custom.missing.as_deref()) {
            return missing
                .iter()
                .map(|(key, value)| (&**key, &**value))
                .collect();
        }
        self.property_values(id)
            .map(|property| (property.key_str(), property.value_str()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tag::Taggable;

    fn add_block(name: &str, definition: Definition) -> &'static Block {
        add(name, &Item::PAPER, definition).unwrap()
    }

    #[test]
    fn an_added_block_has_the_states_of_its_base() {
        let base = &Block::OAK_STAIRS;
        let block = add_block(
            "states:stairs",
            Definition {
                hardness: Some(7.0),
                light: Some(9),
                requires_tool: Some(true),
                sound: sound_type("minecraft:metal"),
                map_color: map_color("color_red"),
                ..Definition::of(base)
            },
        );
        assert_eq!(block.states.len(), base.states.len());
        assert_eq!(block.full_name(), "states:stairs");
        assert_eq!(block.loot_table, Some("states:blocks/stairs"));
        assert_eq!((block.hardness, base.hardness), (7.0, 2.0));
        assert!(block != base && block.works_like(base));
        for (state, of_base) in block.states.iter().zip(base.states) {
            let id = state.id;
            assert_eq!(BlockStateId::from_raw(id.as_u16()), Some(id));
            assert!(ptr::eq(id.to_state(), state) && ptr::eq(id.to_block(), block));
            assert_eq!(id.base(), of_base.id);
            assert_eq!((block.own_state(of_base.id), block.own_state(id)), (id, id));
            let values = |block: &Block, id| block.property_values(id).collect::<Vec<_>>();
            assert_eq!(values(block, id), values(base, of_base.id));
            let properties = block.properties(id).unwrap();
            assert_eq!(properties.to_props(), values(base, of_base.id));
            assert_eq!(properties.to_state_id(block), id);
            assert_eq!(
                block.from_properties(&values(block, id)).to_state_id(block),
                id
            );
            assert_eq!(state.luminance, 9);
            assert!(state.tool_required() && !of_base.tool_required());
            assert_eq!(state.get_sound_type().name, "minecraft:metal");
            assert!(ptr::eq(state.collision_shapes, of_base.collision_shapes));
            assert_eq!(
                BlockState::to_be_network_id(id),
                BlockState::to_be_network_id(of_base.id)
            );
        }
        assert!(block.has_tag(&tag::Block::MINECRAFT_STAIRS));
        assert_eq!(block.is_tagged_with("minecraft:wooden_stairs"), Some(true));
        assert_eq!(block.is_tagged_with("minecraft:slabs"), Some(false));
        assert_eq!(block.default_state.id.base(), base.default_state.id);
        let stone = Block::STONE.default_state.id;
        assert_eq!(block.own_state(stone), stone);
        assert!(ptr::eq(Block::from_name("states:stairs").unwrap(), block));
        assert!(Block::from_name("minecraft:stairs").is_none());
        assert!(all().contains(&block));
    }

    #[test]
    fn entries_of_registries_name_blocks_of_the_game() {
        add_block("entries:ore", Definition::of(&Block::IRON_ORE));
        let text = |text: &str| NbtTag::String(text.into());
        let mut state = NbtCompound::new();
        state.put("Name", text("entries:ore"));
        let mut entry = NbtCompound::new();
        entry.put(
            "blocks",
            NbtTag::List(vec![text("entries:ore"), text("minecraft:dirt")]),
        );
        entry.put("asset_id", text("entries:ore"));
        entry.put_list("states", vec![NbtTag::Compound(state.clone())]);
        assert!(show_blocks(&mut entry));
        let blocks = entry.get_list("blocks").unwrap();
        assert_eq!(blocks, [text("minecraft:iron_ore"), text("minecraft:dirt")]);
        assert_eq!(entry.get_string("asset_id"), Some("entries:ore"));
        state.put("Name", text("minecraft:iron_ore"));
        assert_eq!(entry.get_list("states").unwrap(), [NbtTag::Compound(state)]);
        assert!(!show_blocks(&mut entry));
    }

    #[test]
    fn java_gets_something_that_feels_the_same() {
        // Nothing invisible feels like the last ones. A double slab is a barrier again.
        for (base, on_java, breaks_by_itself) in [
            (&Block::IRON_ORE, &Block::BARRIER, false),
            (&Block::POPPY, &Block::STRUCTURE_VOID, false),
            (&Block::OAK_SLAB, &Block::OAK_SLAB, false),
            (&Block::PACKED_ICE, &Block::PACKED_ICE, true),
            (&Block::VINE, &Block::VINE, true),
            (&Block::COBWEB, &Block::COBWEB, true),
            (&Block::SLIME_BLOCK, &Block::SLIME_BLOCK, true),
        ] {
            let block = add_block(&format!("java:{}", base.name), Definition::of(base));
            let id = block.default_state.id;
            assert_eq!(id.for_java().to_block(), on_java);
            assert_eq!(id.seen_on_java(), base.default_state.id);
            let custom = block.custom.unwrap();
            assert_eq!(custom.breaks_by_itself, breaks_by_itself, "{}", base.name);
        }

        let slab = add_block("java:slab", Definition::of(&Block::OAK_SLAB));
        let double = slab
            .parse_property("type", "double")
            .ok()
            .and_then(|double| slab.with_property(slab.default_state.id, double))
            .unwrap();
        assert_eq!(double.for_java(), Block::BARRIER.default_state.id);

        let note = Block::NOTE_BLOCK.parse_property("note", "3").unwrap();
        let fixed = add_block(
            "java:fixed",
            Definition {
                on_java: Some((&Block::NOTE_BLOCK, vec![note])),
                has_display: false,
                ..Definition::of(&Block::STONE)
            },
        );
        let id = fixed.default_state.id;
        let values: Vec<_> = Block::NOTE_BLOCK.property_values(id.for_java()).collect();
        assert!(values.contains(&note));
        assert_eq!(id.seen_on_java(), id.for_java());
    }

    #[test]
    fn a_missing_block_keeps_what_was_saved() {
        let properties = [("facing", "north"), ("heat", "7")];
        let first = missing("gone:oven", &properties).unwrap();
        assert!(first.is_new_name);
        let id = first.state;
        for (properties, is_same) in [(&properties[..], true), (&[], false)] {
            let other = missing("gone:oven", properties).unwrap();
            assert_eq!((other.state == id, other.is_new_name), (is_same, false));
        }
        let block = id.to_block();
        assert!(block.is_missing());
        assert_eq!(block.full_name(), "gone:oven");
        assert_eq!(block.saved_properties(id), properties);
        assert_eq!(id.for_java(), Block::BEDROCK.default_state.id);
        assert!(Block::from_name("gone:oven").is_none());
        assert!(!all().contains(&block));
    }

    #[test]
    fn a_block_only_changes_with_a_restart() {
        let definition = Definition::of(&Block::STONE);
        let block = add_block("same:stone", definition.clone());
        assert!(ptr::eq(add_block("same:stone", definition.clone()), block));
        let harder = Definition {
            hardness: Some(2.0),
            ..definition
        };
        assert!(add("same:stone", &Item::PAPER, harder).is_err());
    }
}
