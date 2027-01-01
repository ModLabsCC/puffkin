//! How long blocks take to break, and which tools are right
//!
//! ```rust,ignore
//! // A machine that takes three seconds with an iron pickaxe, and stays with anything else
//! BreakingRule::hardness(12.0)
//!     .tools(["#minecraft:pickaxes"])
//!     .level(level::IRON)
//!     .without_tool(WithoutTool::Never)
//!     .set_at(&world, position)?;
//!
//! // Stone is harder in this world
//! BreakingRule::hardness(5.0).set_for(&world, "stone")?;
//! ```
//!
//! A rule for a position goes before one for the type of the block, and all other blocks stay as they
//! are. The server times the breaking, shows the cracks to everyone and breaks the block. Tools,
//! Efficiency, Haste, water and the attributes of the player count as always. Players in creative mode
//! break everything at once
//!
//! # How long it takes
//!
//! With the right tool, a block takes 1.5 times its hardness in seconds, divided by the speed of the
//! tool. Without it, that is 5 times its hardness. An empty hand has a speed of 1, and pickaxes, axes,
//! shovels and hoes have 2 for wood, 4 for stone, 5 for copper, 6 for iron, 8 for diamond, 9 for
//! netherite and 12 for gold
//!
//! # Your own tools
//!
//! A [`BreakingTool`] says how fast and how strong an item is for these blocks. It can have a name,
//! so that a rule only takes this one:
//!
//! ```rust,ignore
//! let drill = Item::of("iron_hoe")
//!     .name("Drill")
//!     .breaking_tool(BreakingTool::new().name("example:drill").speed(12.0).level(4))
//!     .build();
//! BreakingRule::hardness(40.0).tools(["example:drill"]).set_for(&world, "obsidian")?;
//! ```
//!
//! It is in the custom data, so that commands and data packs can give it to an item too:
//! `custom_data={puffkin:{tool:{names:["example:drill"],speed:12.0,level:4}}}`
//!
//! # When it ends
//!
//! A rule for a position ends when another block is there, so place the block first. All rules end when
//! the plugin unloads, so set them in [`on_load`](crate::Plugin::on_load) again
//!
//! # What players see
//!
//! - Barriers have no cracks and no particles, because they are invisible. Where that matters, hide
//!   another block in the model
//! - A block that the game breaks at once without the rule, such as grass, is gone for a moment before
//!   it comes back
//! - Games before 1.20.5 break a block by themselves as soon as they can without the rule, and get it
//!   back until the time is over

use crate::{
    Result, World,
    block::IntoBlockKey,
    common::{BlockPos, NbtTree},
    host::block_breaking::{self as host, RightTool},
    item::Item,
};

pub use host::{Hardness, WithoutTool};

/// What tools of the game can break
pub mod level {
    /// Gold has the same
    pub const WOOD: u8 = 0;
    /// Copper has the same
    pub const STONE: u8 = 1;
    pub const IRON: u8 = 2;
    /// Netherite has the same
    pub const DIAMOND: u8 = 3;
}

/// How a block breaks, see the [module docs](self)
///
/// It is a description. Changes have an effect once it is set again
#[derive(Clone, Debug)]
#[must_use = "a rule has to be set"]
pub struct BreakingRule(host::BreakingRule);

impl BreakingRule {
    const fn new(hardness: Hardness) -> Self {
        let tool = None;
        Self(host::BreakingRule { hardness, tool })
    }

    /// A block breaks at once with 0. Stone has 1.5 and obsidian 50, see
    /// [How long it takes](self#how-long-it-takes)
    pub const fn hardness(hardness: f32) -> Self {
        Self::new(Hardness::Value(hardness))
    }

    /// The block is as hard as always, such as to change only the [`tools`](Self::tools)
    pub const fn own_hardness() -> Self {
        Self::new(Hardness::OfBlock)
    }

    /// Only players in creative mode break the block
    pub const fn unbreakable() -> Self {
        Self::new(Hardness::Unbreakable)
    }

    fn tool(&mut self) -> &mut RightTool {
        self.0.tool.get_or_insert_with(|| RightTool {
            names: Vec::new(),
            level: level::WOOD,
            without: WithoutTool::NoDrops,
        })
    }

    /// Only these are the right tools: items, item tags with a `#`, and names of a [`BreakingTool`]
    pub fn tools(mut self, names: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.tool().names.extend(names.into_iter().map(Into::into));
        self
    }

    /// The right tool also needs at least this [`level`]
    pub fn level(mut self, level: u8) -> Self {
        self.tool().level = level;
        self
    }

    /// What players do with another tool. Unless this says something else, they take longer and get
    /// nothing
    pub fn without_tool(mut self, without: WithoutTool) -> Self {
        self.tool().without = without;
        self
    }

    /// Sets it for the block at a position, until another block is there
    ///
    /// # Errors
    ///
    /// If there is no block, or the hardness is below 0
    pub fn set_at(&self, world: &World, position: impl Into<BlockPos>) -> Result<()> {
        host::set_rule_at(world, position.into(), &self.0)
    }

    /// Sets it for every block of a type in a world
    ///
    /// # Errors
    ///
    /// If there is no such block, or the hardness is below 0
    pub fn set_for(&self, world: &World, block: impl IntoBlockKey) -> Result<()> {
        host::set_rule_for(world, &block.into_block_key(), &self.0)
    }

    /// The rule for a position, which can be one of another plugin
    #[must_use]
    pub fn at(world: &World, position: impl Into<BlockPos>) -> Option<Self> {
        host::get_rule_at(world, position.into()).map(Self)
    }

    /// The rule for a type of block, which can be one of another plugin
    #[must_use]
    pub fn of(world: &World, block: impl IntoBlockKey) -> Option<Self> {
        host::get_rule_for(world, &block.into_block_key()).map(Self)
    }

    /// Returns whether this plugin had a rule for the position
    pub fn remove_at(world: &World, position: impl Into<BlockPos>) -> bool {
        host::remove_rule_at(world, position.into())
    }

    /// Returns whether this plugin had a rule for the type of block
    pub fn remove_for(world: &World, block: impl IntoBlockKey) -> bool {
        host::remove_rule_for(world, &block.into_block_key())
    }

    #[must_use]
    pub const fn get_hardness(&self) -> Hardness {
        self.0.hardness
    }
}

/// What an item is for blocks with a [`BreakingRule`], see [Your own tools](self#your-own-tools)
///
/// What it does not say is as without it
#[derive(Clone, Debug, Default)]
#[must_use = "an item has to get it"]
pub struct BreakingTool {
    names: Vec<String>,
    speed: Option<f32>,
    level: Option<u8>,
}

impl BreakingTool {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a name for the [`tools`](BreakingRule::tools) of a rule, such as `example:drill`
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.names.push(name.into());
        self
    }

    /// How fast it is where it is the right tool. Iron has 6
    pub const fn speed(mut self, speed: f32) -> Self {
        self.speed = Some(speed);
        self
    }

    /// The [`level`] that it has. It can be higher than that of the game's tools
    pub const fn level(mut self, level: u8) -> Self {
        self.level = Some(level);
        self
    }
}

impl From<BreakingTool> for NbtTree {
    fn from(tool: BreakingTool) -> Self {
        let names = tool.names.iter().map(|name| name.as_str().into());
        let names = Some(("names", Self::list(names)));
        let speed = tool.speed.map(|speed| ("speed", speed.into()));
        let level = tool.level.map(|level| ("level", i32::from(level).into()));
        Self::compound([names, speed, level].into_iter().flatten())
    }
}

impl Item {
    /// Makes it a tool for blocks with a [`BreakingRule`]
    pub fn breaking_tool(self, tool: BreakingTool) -> Self {
        self.data("puffkin", "tool", tool)
    }
}
