//! Advancements and what players reached of them.

use std::sync::{MutexGuard, PoisonError};

use puffkin_core::entity::player::{Player, advancement::PlayerAdvancement};
use puffkin_data::{ADVANCEMENT_TREE, Advancement, advancement_data::FrameType};
use soulshale_abi::{
    Items, Str, Uuid,
    advancements::{
        AdvancementDisplay, AdvancementInfo, AdvancementRequirement, CriterionProgress,
        advancement_frame,
    },
    item_stack,
};
use soulshale_plugin_host::api::{self, Caller, Error, Result};

use crate::{convert, players, server::GameServer, world::WorldView};

pub fn known(name: &str) -> Result<&'static Advancement> {
    Advancement::from_minecraft_name(&convert::qualified(name))
        .ok_or_else(|| Error::not_found("no such advancement"))
}

pub fn of(player: &Player) -> MutexGuard<'_, PlayerAdvancement> {
    player
        .advancements
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

const NO_DISPLAY: AdvancementDisplay = AdvancementDisplay {
    title: Str::new(""),
    description: Str::new(""),
    icon: item_stack::EMPTY,
    background: Str::new(""),
    frame: advancement_frame::TASK,
    show_toast: 0,
    announce_to_chat: 0,
    hidden: 0,
    x: 0.0,
    y: 0.0,
};

fn names(names: &[&'static str]) -> Vec<Str> {
    names.iter().copied().map(Str::new).collect()
}

impl api::AdvancementsGlobal for GameServer {
    fn list(&self, _: &Caller<'_>, out: &mut dyn FnMut(&Str)) -> Result<()> {
        for advancement in Advancement::get_advancements_list() {
            out(&Str::new(&advancement.id.to_string()));
        }
        Ok(())
    }

    fn info(&self, _: &Caller<'_>, key: &str, out: &mut dyn FnMut(&AdvancementInfo)) -> Result<()> {
        let advancement = known(key)?;
        let node = ADVANCEMENT_TREE
            .get_node_from_id(&advancement.id)
            .ok_or_else(|| Error::not_found("no such advancement"))?;
        let id = advancement.id.to_string();
        let parent = advancement.parent.as_ref().map(ToString::to_string);
        let root = node.root().to_string();
        let children: Vec<String> = node
            .children
            .iter()
            .filter_map(|child| ADVANCEMENT_TREE.get_node_from_idx(*child))
            .map(ToString::to_string)
            .collect();
        let children: Vec<Str> = children.iter().map(|id| Str::new(id)).collect();
        let requirements: Vec<Vec<Str>> = advancement
            .requirements
            .iter()
            .map(|any| names(any))
            .collect();
        let requirements: Vec<AdvancementRequirement> = requirements
            .iter()
            .map(|any| AdvancementRequirement {
                criteria: Items::new(any),
            })
            .collect();
        let criteria = names(advancement.criteria);
        let texts = advancement.display.map(|display| {
            (
                convert::json(&display.get_title()),
                convert::json(&display.get_description()),
            )
        });
        let display = advancement.display.zip(texts.as_ref()).map_or(
            NO_DISPLAY,
            |(display, (title, description))| AdvancementDisplay {
                title: Str::new(title),
                description: Str::new(description),
                icon: self.stacks.add(display.item_icon.clone()),
                background: Str::new(display.background_texture.unwrap_or_default()),
                frame: match display.frame_type {
                    FrameType::Task => advancement_frame::TASK,
                    FrameType::Challenge => advancement_frame::CHALLENGE,
                    FrameType::Goal => advancement_frame::GOAL,
                },
                show_toast: display.show_toast.into(),
                announce_to_chat: display.announce_to_chat.into(),
                hidden: display.hidden.into(),
                x: display.x,
                y: display.y,
            },
        );
        out(&AdvancementInfo {
            size: convert::size_of::<AdvancementInfo>(),
            key: Str::new(&id),
            parent: Str::new(parent.as_deref().unwrap_or_default()),
            root: Str::new(&root),
            children: Items::new(&children),
            criteria: Items::new(&criteria),
            requirements: Items::new(&requirements),
            name: Str::new(texts.as_ref().map_or(&id, |(title, _)| title)),
            has_display: texts.is_some().into(),
            display,
            reward_experience: advancement.reward.experience,
        });
        Ok(())
    }
}

impl api::AdvancementsRead for WorldView {
    fn progress(
        &self,
        player: Uuid,
        key: &str,
        out: &mut dyn FnMut(&CriterionProgress),
    ) -> Result<()> {
        let advancement = known(key)?;
        let player = self.player(player)?;
        let progress = of(&player)
            .progress
            .get_mut_or_start_progress(advancement)
            .clone();
        for (criterion, obtained) in &progress.criteria {
            out(&CriterionProgress {
                criterion: Str::new(criterion),
                done: obtained.is_done().into(),
                obtained: obtained.0.map_or(0, |time| players::millis(Ok(time))),
            });
        }
        Ok(())
    }
}
