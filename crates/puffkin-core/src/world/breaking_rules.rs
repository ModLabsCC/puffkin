//! How hard blocks are and which tools break them, where plugins say so.

use std::sync::{
    Arc, LazyLock, PoisonError, RwLock, RwLockWriteGuard,
    atomic::{AtomicBool, Ordering},
};

use puffkin_data::{
    Block, BlockId, BlockState, BlockStateId, custom_block, data_component_impl::ToolImpl,
    item_stack::ItemStack, tag,
};
use puffkin_inventory::slot_rules::is_listed;
use puffkin_nbt::tag::NbtTag;
use puffkin_util::math::position::BlockPos;
use rustc_hash::FxHashMap;

use super::World;
use crate::block::{DIVISOR_WITH_TOOL, DIVISOR_WITHOUT_TOOL};
use crate::custom_container::is_same_to_players;
use crate::entity::player::Player;
use crate::net::java::JavaClient;

/// Tools say here in their custom data what they are for blocks with a rule:
/// `{puffkin: {tool: {names: ["example:drill"], speed: 12.0, level: 4}}}`. Each of them can be
/// missing.
const TOOL_DATA: (&str, &str) = ("puffkin", "tool");

/// How something breaks.
#[derive(Clone, Debug, PartialEq)]
pub struct BreakingRule {
    /// The plugin that set it.
    pub owner: String,
    pub hardness: Hardness,
    /// Which tools are right. `None` for those that are right without a plugin.
    pub tool: Option<RightTool>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hardness {
    /// That of the block.
    OfBlock,
    /// 0 breaks at once, stone has 1.5 and obsidian 50.
    Value(f32),
    /// Only players in creative mode break it.
    Unbreakable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RightTool {
    /// Names of items and tools, and of item tags with a `#`. Empty if only the level counts.
    pub names: Box<[String]>,
    /// The lowest level that is enough, see [`level_of`].
    pub level: u8,
    pub without: WithoutTool,
}

/// What another tool does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WithoutTool {
    /// It takes longer.
    Slower,
    /// It takes longer, and nothing drops.
    NoDrops,
    Never,
}

/// What a tool says about itself in its custom data.
#[derive(Default)]
struct ToolData {
    names: Vec<String>,
    speed: Option<f32>,
    level: Option<u8>,
}

impl ToolData {
    fn read(stack: &ItemStack) -> Self {
        let (namespace, key) = TOOL_DATA;
        let data = stack.get_custom_data(namespace, key);
        let Some(data) = data.as_ref().and_then(NbtTag::extract_compound) else {
            return Self::default();
        };
        let names = data.get_list("names").into_iter().flatten();
        let speed = data.get_numeric_float("speed");
        let level = data.get_numeric_int("level");
        Self {
            names: names
                .filter_map(NbtTag::extract_string)
                .map(ToString::to_string)
                .collect(),
            speed: speed.filter(|speed| speed.is_finite() && *speed > 0.0),
            level: level.map(|level| level.clamp(0, u8::MAX.into()) as u8),
        }
    }
}

/// What a tool can break: 0 for wood and gold, 1 for stone and copper, 2 for iron, 3 for diamond
/// and netherite. Shears, swords and everything that is no tool have 0, unless their custom data
/// says something else.
fn level_of(stack: &ItemStack, data: &ToolData) -> u8 {
    const TIERS: [&tag::Tag; 3] = [
        &tag::Block::MINECRAFT_NEEDS_STONE_TOOL,
        &tag::Block::MINECRAFT_NEEDS_IRON_TOOL,
        &tag::Block::MINECRAFT_NEEDS_DIAMOND_TOOL,
    ];
    if let Some(level) = data.level {
        return level;
    }
    let Some(tool) = stack.get_data_component::<ToolImpl>() else {
        return 0;
    };
    let refused: Vec<_> = (tool.rules.iter())
        .filter(|rule| rule.correct_for_drops == Some(false))
        .collect();
    if refused.is_empty() {
        return 0;
    }
    let breaks = |tier: &&&tag::Tag| {
        let ids = tier.ids();
        let block = ids.first().and_then(|id| BlockId::from_raw(*id));
        let block = block.map(Block::from_id);
        block.is_some_and(|block| !refused.iter().any(|rule| rule.blocks.contains(block)))
    };
    TIERS.iter().take_while(breaks).count() as u8
}

/// How fast a tool is for the blocks it is made for.
fn best_speed(stack: &ItemStack) -> Option<f32> {
    let tool = stack.get_data_component::<ToolImpl>()?;
    (tool.rules.iter())
        .filter(|rule| rule.correct_for_drops == Some(true))
        .filter_map(|rule| rule.speed)
        .reduce(f32::max)
}

impl RightTool {
    fn fits(&self, stack: &ItemStack, data: &ToolData) -> bool {
        let is_named = self.names.is_empty()
            || is_listed(stack.get_item(), &self.names)
            || data.names.iter().any(|name| self.names.contains(name));
        is_named && level_of(stack, data) >= self.level
    }
}

impl BreakingRule {
    /// # Errors
    /// Nothing can break like this.
    fn check(&self) -> Result<(), String> {
        if let Hardness::Value(hardness) = self.hardness
            && !(hardness.is_finite() && hardness >= 0.0)
        {
            return Err(format!("a block can't have a hardness of {hardness}"));
        }
        Ok(())
    }

    /// How hard the block is, or `None` if it never breaks.
    #[must_use]
    pub fn hardness_of(&self, block: &Block) -> Option<f32> {
        match self.hardness {
            Hardness::OfBlock => Some(block.hardness).filter(|hardness| *hardness >= 0.0),
            Hardness::Value(hardness) => Some(hardness),
            Hardness::Unbreakable => None,
        }
    }

    /// Whether the block needs no other tool than this one.
    #[must_use]
    pub fn is_right_tool(
        &self,
        held: &ItemStack,
        state: &BlockState,
        block: &'static Block,
    ) -> bool {
        self.tool.as_ref().map_or_else(
            || !state.tool_required() || held.is_correct_for_drops(block),
            |tool| tool.fits(held, &ToolData::read(held)),
        )
    }

    /// Whether the block drops something for who breaks it with this tool.
    #[must_use]
    pub fn has_drops(&self, held: &ItemStack, state: &BlockState, block: &'static Block) -> bool {
        let needs_none = |tool: &RightTool| tool.without == WithoutTool::Slower;
        self.tool.as_ref().is_some_and(needs_none) || self.is_right_tool(held, state, block)
    }

    /// The part of the block that the player breaks in a tick, vanilla
    /// `BlockBehaviour.getDestroyProgress`.
    pub(crate) fn progress(
        &self,
        player: &Player,
        state: &BlockState,
        block: &'static Block,
    ) -> f32 {
        let held = player.inventory().held_item();
        let is_right = self.is_right_tool(&held, state, block);
        let Some(hardness) = self.hardness_of(block) else {
            return 0.0;
        };
        if !is_right && (self.tool.as_ref()).is_some_and(|tool| tool.without == WithoutTool::Never)
        {
            return 0.0;
        }
        if hardness == 0.0 {
            return 1.0;
        }
        let mut speed = held.get_speed(block);
        if is_right && self.tool.is_some() {
            let own = ToolData::read(&held).speed;
            // The tool may not know this block, such as a pickaxe with a barrier
            let best = || best_speed(&held).filter(|_| speed <= 1.0);
            speed = own.or_else(best).unwrap_or(speed);
        }
        let divisor = if is_right {
            DIVISOR_WITH_TOOL
        } else {
            DIVISOR_WITHOUT_TOOL
        };
        player.mining_speed_from(speed) / hardness / divisor
    }
}

/// The rules in a world. They are never saved.
#[derive(Default)]
pub struct BreakingRules {
    /// Hardly any world has one, and the others don't look for them.
    is_used: AtomicBool,
    rules: RwLock<Rules>,
}

#[derive(Default)]
struct Rules {
    positions: FxHashMap<BlockPos, Arc<BreakingRule>>,
    blocks: FxHashMap<u16, Arc<BreakingRule>>,
}

/// The rule of blocks that Java clients don't know: they break as if the client knew them.
static ADDED_BLOCK: LazyLock<Arc<BreakingRule>> = LazyLock::new(|| {
    Arc::new(BreakingRule {
        owner: String::new(),
        hardness: Hardness::OfBlock,
        tool: None,
    })
});

impl BreakingRules {
    /// Whether any block can have a rule.
    #[must_use]
    pub fn are_used(&self) -> bool {
        self.is_used.load(Ordering::Relaxed) || custom_block::exist()
    }

    /// How this block breaks at this position, if a plugin says so or the client of the player
    /// doesn't know it.
    #[must_use]
    pub fn get(
        &self,
        player: &Player,
        position: &BlockPos,
        block: &Block,
    ) -> Option<Arc<BreakingRule>> {
        self.at(position).or_else(|| self.of(block)).or_else(|| {
            let needs_rule = block.custom.is_some_and(|custom| !custom.breaks_by_itself)
                && !(player.client.java()).is_some_and(JavaClient::has_block_mod);
            needs_rule.then(|| ADDED_BLOCK.clone())
        })
    }

    /// The rule for one position.
    #[must_use]
    pub fn at(&self, position: &BlockPos) -> Option<Arc<BreakingRule>> {
        self.read(|rules| rules.positions.get(position).cloned())
    }

    /// The rule for every block of a type.
    #[must_use]
    pub fn of(&self, block: &Block) -> Option<Arc<BreakingRule>> {
        self.read(|rules| rules.blocks.get(&block.id.as_u16()).cloned())
    }

    fn read<T>(&self, read: impl FnOnce(&Rules) -> Option<T>) -> Option<T> {
        if !self.is_used.load(Ordering::Relaxed) {
            return None;
        }
        read(&self.rules.read().unwrap_or_else(PoisonError::into_inner))
    }

    fn write<T>(&self, write: impl FnOnce(&mut Rules) -> T) -> T {
        let mut rules: RwLockWriteGuard<_> =
            self.rules.write().unwrap_or_else(PoisonError::into_inner);
        let result = write(&mut rules);
        let is_used = !rules.positions.is_empty() || !rules.blocks.is_empty();
        self.is_used.store(is_used, Ordering::Relaxed);
        result
    }

    /// Sets how every block of a type breaks.
    ///
    /// # Errors
    /// Nothing can break like this.
    pub fn set_for(&self, block: &Block, rule: BreakingRule) -> Result<(), String> {
        rule.check()?;
        self.write(|rules| rules.blocks.insert(block.id.as_u16(), Arc::new(rule)));
        Ok(())
    }

    /// Removes the rule of a plugin for a position. Returns whether there was one.
    pub fn remove_at(&self, owner: &str, position: &BlockPos) -> bool {
        self.at(position).is_some_and(|rule| rule.owner == owner)
            && self.write(|rules| rules.positions.remove(position).is_some())
    }

    /// Removes the rule of a plugin for a type of block. Returns whether there was one.
    pub fn remove_for(&self, owner: &str, block: &Block) -> bool {
        self.of(block).is_some_and(|rule| rule.owner == owner)
            && self.write(|rules| rules.blocks.remove(&block.id.as_u16()).is_some())
    }

    /// Removes every rule of a plugin.
    pub(crate) fn remove_all_of(&self, owner: &str) {
        if self.is_used.load(Ordering::Relaxed) {
            self.write(|rules| {
                rules.positions.retain(|_, rule| rule.owner != owner);
                rules.blocks.retain(|_, rule| rule.owner != owner);
            });
        }
    }

    /// The rule for a position goes with the block that was there.
    pub(super) fn on_block_changed(
        &self,
        position: &BlockPos,
        old: BlockStateId,
        new: BlockStateId,
    ) {
        if self.at(position).is_some() && !is_same_to_players(old.to_block(), new.to_block()) {
            self.write(|rules| rules.positions.remove(position));
        }
    }
}

impl World {
    /// Sets how the block at a position breaks, until another one is there.
    ///
    /// # Errors
    /// There is no block, or nothing can break like this.
    pub fn set_breaking_rule_at(
        &self,
        position: BlockPos,
        rule: BreakingRule,
    ) -> Result<(), String> {
        rule.check()?;
        let state = self.get_block_state_if_loaded(&position);
        if !self.is_in_build_limit(position) || state.is_some_and(BlockState::is_air) {
            return Err(format!("there is no block at {position}"));
        }
        self.breaking_rules
            .write(|rules| rules.positions.insert(position, Arc::new(rule)));
        Ok(())
    }
}
