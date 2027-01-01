use puffkin_core::world::breaking_rules::{
    BreakingRule, Hardness, RightTool, WithoutTool as Without,
};
use puffkin_data::Block;
use wasmtime::component::Resource;

use crate::{
    events::from_wasm_block_position,
    puffkin::plugin::{
        block_breaking::{
            BreakingRule as WitRule, Hardness as WitHardness, Host, RightTool as WitTool,
            WithoutTool,
        },
        common::BlockPos,
        world::World as WitWorld,
    },
    state::PluginHostState,
};

fn from_wit(owner: &str, rule: WitRule) -> BreakingRule {
    BreakingRule {
        owner: owner.to_owned(),
        hardness: match rule.hardness {
            WitHardness::OfBlock => Hardness::OfBlock,
            WitHardness::Value(hardness) => Hardness::Value(hardness),
            WitHardness::Unbreakable => Hardness::Unbreakable,
        },
        tool: rule.tool.map(|tool| RightTool {
            names: tool.names.into(),
            level: tool.level,
            without: match tool.without {
                WithoutTool::Slower => Without::Slower,
                WithoutTool::NoDrops => Without::NoDrops,
                WithoutTool::Never => Without::Never,
            },
        }),
    }
}

fn to_wit(rule: &BreakingRule) -> WitRule {
    WitRule {
        hardness: match rule.hardness {
            Hardness::OfBlock => WitHardness::OfBlock,
            Hardness::Value(hardness) => WitHardness::Value(hardness),
            Hardness::Unbreakable => WitHardness::Unbreakable,
        },
        tool: rule.tool.as_ref().map(|tool| WitTool {
            names: tool.names.to_vec(),
            level: tool.level,
            without: match tool.without {
                Without::Slower => WithoutTool::Slower,
                Without::NoDrops => WithoutTool::NoDrops,
                Without::Never => WithoutTool::Never,
            },
        }),
    }
}

impl Host for PluginHostState {
    fn set_rule_at(
        &mut self,
        world: Resource<WitWorld>,
        position: BlockPos,
        rule: WitRule,
    ) -> wasmtime::Result<Result<(), String>> {
        let rule = from_wit(self.owner()?, rule);
        let position = from_wasm_block_position(position);
        Ok(self.get(&world)?.set_breaking_rule_at(position, rule))
    }

    fn get_rule_at(
        &mut self,
        world: Resource<WitWorld>,
        position: BlockPos,
    ) -> wasmtime::Result<Option<WitRule>> {
        let position = from_wasm_block_position(position);
        let rule = self.get(&world)?.breaking_rules.at(&position);
        Ok(rule.as_deref().map(to_wit))
    }

    fn remove_rule_at(
        &mut self,
        world: Resource<WitWorld>,
        position: BlockPos,
    ) -> wasmtime::Result<bool> {
        let rules = &self.get(&world)?.breaking_rules;
        Ok(rules.remove_at(self.owner()?, &from_wasm_block_position(position)))
    }

    fn set_rule_for(
        &mut self,
        world: Resource<WitWorld>,
        block: String,
        rule: WitRule,
    ) -> wasmtime::Result<Result<(), String>> {
        let rule = from_wit(self.owner()?, rule);
        let Some(block) = Block::from_name(&block) else {
            return Ok(Err(format!("there is no block \"{block}\"")));
        };
        Ok(self.get(&world)?.breaking_rules.set_for(block, rule))
    }

    fn get_rule_for(
        &mut self,
        world: Resource<WitWorld>,
        block: String,
    ) -> wasmtime::Result<Option<WitRule>> {
        let rules = &self.get(&world)?.breaking_rules;
        let rule = Block::from_name(&block).and_then(|block| rules.of(block));
        Ok(rule.as_deref().map(to_wit))
    }

    fn remove_rule_for(
        &mut self,
        world: Resource<WitWorld>,
        block: String,
    ) -> wasmtime::Result<bool> {
        let rules = &self.get(&world)?.breaking_rules;
        let owner = self.owner()?;
        Ok(Block::from_name(&block).is_some_and(|block| rules.remove_for(owner, block)))
    }
}
