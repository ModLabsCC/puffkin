//! Axiom's permissions and what a player may do.

use std::sync::Arc;

use puffkin_core::{entity::player::Player, server::Server};
use puffkin_protocol::{
    VarInt,
    ser::{NetworkWriteExt, WritingError},
};
use puffkin_util::{
    PermissionLvl,
    permission::{Permission as Node, PermissionDefault, PermissionManager},
};
use tracing::warn;

use crate::protocol::Protocol;

macro_rules! permissions {
    ($($name:ident $(< $parent:ident)? = $node:literal,)*) => {
        /// The plugin's `AxiomPermission`, with the same nodes and order.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Permission {
            $($name,)*
        }

        impl Permission {
            pub const EVERY: &[Self] = &[$(Self::$name,)*];

            const fn parent(self) -> Option<Self> {
                match self {
                    $(Self::$name => permissions!(@parent $($parent)?),)*
                }
            }

            pub const fn node(self) -> &'static str {
                match self {
                    $(Self::$name => $node,)*
                }
            }
        }
    };
    (@parent) => { None };
    (@parent $parent:ident) => { Some(Self::$parent) };
}

permissions! {
    All = "axiom.all",
    Entity = "axiom.entity.*",
    EntitySpawn < Entity = "axiom.entity.spawn",
    EntityManipulate < Entity = "axiom.entity.manipulate",
    EntityDelete < Entity = "axiom.entity.delete",
    EntityRequestData < Entity = "axiom.entity.request_data",
    Blueprint = "axiom.blueprint.*",
    BlueprintUpload < Blueprint = "axiom.blueprint.upload",
    BlueprintRequest < Blueprint = "axiom.blueprint.request",
    BlueprintManifest < Blueprint = "axiom.blueprint.manifest",
    Annotation = "axiom.annotation.*",
    AnnotationCreate < Annotation = "axiom.annotation.create",
    AnnotationClearAll < Annotation = "axiom.annotation.clear_all",
    BuildDangerous = "axiom.build_dangerous.*",
    BuildDangerousTick = "axiom.build_dangerous.tick",
    Default = "axiom.default",
    Use < Default = "axiom.use",
    AllowCopyingOtherPlots < Default = "axiom.allow_copying_other_plots",
    CanImportBlocks < Default = "axiom.can_import_blocks",
    CanExportBlocks < Default = "axiom.can_export_blocks",
    Chunk < Default = "axiom.chunk.*",
    ChunkRequest < Chunk = "axiom.chunk.request",
    ChunkRequestBlockEntity < Chunk = "axiom.chunk.request_block_entity",
    Build < Default = "axiom.build.*",
    BuildPlace < Build = "axiom.build.place",
    BuildSection < Build = "axiom.build.section",
    BuildNbt < Build = "axiom.build.nbt",
    Editor < Default = "axiom.editor.*",
    EditorUse < Editor = "axiom.editor.use",
    EditorViews < Editor = "axiom.editor.views",
    Player < Default = "axiom.player.*",
    PlayerBypassMovementRestrictions < Player = "axiom.player.bypass_movement_restrictions",
    PlayerSpeed < Player = "axiom.player.speed",
    PlayerTeleport < Player = "axiom.player.teleport",
    PlayerGamemode < Player = "axiom.player.gamemode.*",
    PlayerGamemodeSurvival < PlayerGamemode = "axiom.player.gamemode.survival",
    PlayerGamemodeCreative < PlayerGamemode = "axiom.player.gamemode.creative",
    PlayerGamemodeSpectator < PlayerGamemode = "axiom.player.gamemode.spectator",
    PlayerGamemodeAdventure < PlayerGamemode = "axiom.player.gamemode.adventure",
    PlayerHotbar < Player = "axiom.player.hotbar",
    PlayerSetNoPhysicalTrigger < Player = "axiom.player.set_no_physical_trigger",
    World < Default = "axiom.world.*",
    WorldTime < World = "axiom.world.time",
    WorldProperty < World = "axiom.world.property",
    Capability < Default = "axiom.capability.*",
    CapabilityBulldozer < Capability = "axiom.capability.bulldozer",
    CapabilityReplaceMode < Capability = "axiom.capability.replace_mode",
    CapabilityForcePlace < Capability = "axiom.capability.force_place",
    CapabilityNoUpdates < Capability = "axiom.capability.no_updates",
    CapabilityTinker < Capability = "axiom.capability.tinker",
    CapabilityInfiniteReach < Capability = "axiom.capability.infinite_reach",
    CapabilityFastPlace < Capability = "axiom.capability.fast_place",
    CapabilityAngelPlacement < Capability = "axiom.capability.angel_placement",
    CapabilityNoClip < Capability = "axiom.capability.no_clip",
    CapabilityPhantom < Capability = "axiom.capability.phantom",
    Tool < Default = "axiom.tool.*",
    ToolMagicSelect < Tool = "axiom.tool.magic_select",
    ToolBoxSelect < Tool = "axiom.tool.box_select",
    ToolFreehandSelect < Tool = "axiom.tool.freehand_select",
    ToolLassoSelect < Tool = "axiom.tool.lasso_select",
    ToolRuler < Tool = "axiom.tool.ruler",
    ToolAnnotation < Tool = "axiom.tool.annotation",
    ToolPainter < Tool = "axiom.tool.painter",
    ToolNoisePainter < Tool = "axiom.tool.noise_painter",
    ToolBiomePainter < Tool = "axiom.tool.biome_painter",
    ToolGradientPainter < Tool = "axiom.tool.gradient_painter",
    ToolScriptBrush < Tool = "axiom.tool.script_brush",
    ToolFreehandDraw < Tool = "axiom.tool.freehand_draw",
    ToolSculptDraw < Tool = "axiom.tool.sculpt_draw",
    ToolRock < Tool = "axiom.tool.rock",
    ToolWeld < Tool = "axiom.tool.weld",
    ToolMelt < Tool = "axiom.tool.melt",
    ToolStamp < Tool = "axiom.tool.stamp",
    ToolText < Tool = "axiom.tool.text",
    ToolShape < Tool = "axiom.tool.shape",
    ToolPath < Tool = "axiom.tool.path",
    ToolModelling < Tool = "axiom.tool.modelling",
    ToolFloodfill < Tool = "axiom.tool.floodfill",
    ToolFluidball < Tool = "axiom.tool.fluidball",
    ToolElevation < Tool = "axiom.tool.elevation",
    ToolSlope < Tool = "axiom.tool.slope",
    ToolSmooth < Tool = "axiom.tool.smooth",
    ToolDistort < Tool = "axiom.tool.distort",
    ToolRoughen < Tool = "axiom.tool.roughen",
    ToolShatter < Tool = "axiom.tool.shatter",
    ToolExtrude < Tool = "axiom.tool.extrude",
    ToolModify < Tool = "axiom.tool.modify",
    BuilderTool < Default = "axiom.builder_tool.*",
    BuilderToolMove < BuilderTool = "axiom.builder_tool.move",
    BuilderToolClone < BuilderTool = "axiom.builder_tool.clone",
    BuilderToolStack < BuilderTool = "axiom.builder_tool.stack",
    BuilderToolSmear < BuilderTool = "axiom.builder_tool.smear",
    BuilderToolExtrude < BuilderTool = "axiom.builder_tool.extrude",
    BuilderToolErase < BuilderTool = "axiom.builder_tool.erase",
    BuilderToolSetupSymmetry < BuilderTool = "axiom.builder_tool.setup_symmetry",
}

impl Permission {
    /// The name clients know it by.
    const fn client_name(self) -> &'static str {
        match self {
            Self::Default => "axiom.*",
            _ => self.node(),
        }
    }

    /// Registers every node. Operators have them by default.
    pub fn register_all(manager: &PermissionManager) {
        for permission in Self::EVERY {
            let node = Node::new(
                permission.node(),
                "Allows using this part of the Axiom mod",
                PermissionDefault::Op(OPERATOR),
            );
            if let Err(error) = manager.register_permission(node) {
                warn!("Failed to register an Axiom permission: {error}");
            }
        }
    }

    /// Whether the player may do this now. Nothing is cached, so a change of permissions or
    /// worlds takes effect at once.
    pub fn is_granted(self, server: &Server, player: &Arc<Player>) -> bool {
        is_operator(player) || self.resolve(|permission| permission.explicit(server, player))
    }

    /// The closest explicit setting decides, and `axiom.all` includes everything.
    fn resolve(self, explicit: impl Fn(Self) -> Option<bool>) -> bool {
        if explicit(Self::All) == Some(true) {
            return true;
        }
        let mut current = Some(self);
        while let Some(permission) = current {
            if let Some(granted) = explicit(permission) {
                return granted;
            }
            current = permission.parent();
        }
        false
    }

    /// What the server or a plugin set. Only the default of a node depends on the level.
    pub fn explicit(self, server: &Server, player: &Arc<Player>) -> Option<bool> {
        let granted = |level| player.has_permission_at_level(server, self.node(), level);
        if granted(PermissionLvl::Zero) {
            Some(true)
        } else {
            (!granted(PermissionLvl::Four)).then_some(false)
        }
    }
}

/// The level that commands of game masters need.
const OPERATOR: PermissionLvl = PermissionLvl::Two;

pub fn is_operator(player: &Player) -> bool {
    player.permission_lvl.load() >= OPERATOR
}

/// `Restrictions.ALLOW_*` of the plugin for protocol 8.
const CAPABILITIES: [(Permission, i32); 9] = [
    (Permission::CapabilityBulldozer, 1),
    (Permission::CapabilityReplaceMode, 1 << 1),
    (Permission::CapabilityForcePlace, 1 << 2),
    (Permission::CapabilityNoUpdates, 1 << 3),
    (Permission::CapabilityTinker, 1 << 4),
    (Permission::CapabilityInfiniteReach, 1 << 5),
    (Permission::CapabilityFastPlace, 1 << 6),
    (Permission::CapabilityAngelPlacement, 1 << 7),
    (Permission::CapabilityNoClip, 1 << 8),
];

/// What the client is told about its permissions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Restrictions {
    allowed: Vec<Permission>,
    denied: Vec<Permission>,
    infinite_reach_limit: i32,
    section_limit: u32,
}

impl Restrictions {
    /// Everything is allowed.
    pub fn none(infinite_reach_limit: i32, section_limit: u32) -> Self {
        Self {
            allowed: vec![Permission::All],
            denied: Vec::new(),
            infinite_reach_limit,
            section_limit,
        }
    }

    /// `explicit` has the setting of every permission, in the order of the enum.
    pub fn new(explicit: &[Option<bool>], infinite_reach_limit: i32, section_limit: u32) -> Self {
        let is = |permission: Permission, granted| {
            explicit.get(permission as usize) == Some(&Some(granted))
        };
        if is(Permission::All, true) {
            return Self::none(infinite_reach_limit, section_limit);
        }
        let with = |granted: bool| {
            Permission::EVERY
                .iter()
                .copied()
                .filter(|permission| is(*permission, granted))
                // Listing the parent is enough.
                .filter(|permission| {
                    permission
                        .parent()
                        .is_none_or(|parent| !is(parent, granted))
                })
                .collect()
        };
        Self {
            allowed: with(true),
            denied: with(false),
            infinite_reach_limit,
            section_limit,
        }
    }

    fn allows(&self, permission: Permission) -> bool {
        permission.resolve(|permission| {
            if self.allowed.contains(&permission) {
                Some(true)
            } else {
                self.denied.contains(&permission).then_some(false)
            }
        })
    }

    /// `annotations` is whether the server has them at all.
    pub fn write(
        &self,
        data: &mut Vec<u8>,
        protocol: Protocol,
        annotations: bool,
    ) -> Result<(), WritingError> {
        if protocol < Protocol::V9 {
            return self.write_older(data, protocol, annotations);
        }
        for list in [&self.allowed, &self.denied] {
            data.write_var_int(&VarInt(list.len() as i32))?;
            for permission in list {
                data.write_string(permission.client_name())?;
            }
        }
        data.write_i32_be(self.infinite_reach_limit)?;
        // Areas the player is limited to, which only plot plugins have.
        data.write_var_int(&VarInt(0))
    }

    fn write_older(
        &self,
        data: &mut Vec<u8>,
        protocol: Protocol,
        annotations: bool,
    ) -> Result<(), WritingError> {
        data.write_bool(self.allows(Permission::CanImportBlocks))?;
        data.write_bool(self.allows(Permission::EditorUse))?;
        data.write_bool(self.allows(Permission::EntityManipulate))?;
        if protocol == Protocol::V8 {
            data.write_bool(annotations && self.allows(Permission::AnnotationCreate))?;
            let denied: i32 = CAPABILITIES
                .iter()
                .filter(|(permission, _)| !self.allows(*permission))
                .map(|(_, flag)| flag)
                .sum();
            data.write_i32_be(!denied)?;
            data.write_i32_be(self.infinite_reach_limit)?;
        }
        // Clients count on their own, so they get a bit less, like in the plugin. 0 is unlimited.
        let section_limit = (u64::from(self.section_limit) * 8 / 10).max(1);
        data.write_var_int(&VarInt(section_limit as i32))?;
        data.write_var_int(&VarInt(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn granted(permission: Permission, nodes: &[(&str, bool)]) -> bool {
        permission.resolve(|permission| explicit(permission, nodes))
    }

    fn explicit(permission: Permission, nodes: &[(&str, bool)]) -> Option<bool> {
        nodes
            .iter()
            .find(|(node, _)| *node == permission.node())
            .map(|(_, granted)| *granted)
    }

    #[test]
    fn the_closest_setting_decides() {
        let nodes = [
            ("axiom.default", true),
            ("axiom.player.*", false),
            ("axiom.player.gamemode.creative", true),
        ];
        assert!(granted(Permission::BuildSection, &nodes));
        assert!(!granted(Permission::PlayerSpeed, &nodes));
        assert!(!granted(Permission::PlayerGamemodeSurvival, &nodes));
        assert!(granted(Permission::PlayerGamemodeCreative, &nodes));
        // Entities are not part of the default permissions.
        assert!(!granted(Permission::EntitySpawn, &nodes));
        assert!(granted(
            Permission::EntitySpawn,
            &[("axiom.all", true), ("axiom.entity.*", false)]
        ));
        assert!(!granted(Permission::Use, &[]));
    }

    #[test]
    fn restrictions_only_list_the_topmost_nodes() {
        let nodes = [
            ("axiom.default", true),
            ("axiom.use", true),
            ("axiom.tool.*", false),
            ("axiom.tool.rock", false),
            ("axiom.entity.spawn", true),
        ];
        let settings: Vec<_> = Permission::EVERY
            .iter()
            .map(|permission| explicit(*permission, &nodes))
            .collect();
        let restrictions = Restrictions::new(&settings, 256, 1024);
        let allowed = [Permission::EntitySpawn, Permission::Default];
        assert_eq!(restrictions.allowed, allowed);
        assert_eq!(restrictions.denied, [Permission::Tool]);
        let mut data = Vec::new();
        restrictions.write(&mut data, Protocol::V10, true).unwrap();
        let mut expected = vec![2, 18];
        expected.extend_from_slice(b"axiom.entity.spawn");
        expected.push(7);
        expected.extend_from_slice(b"axiom.*");
        expected.extend_from_slice(&[1, 12]);
        expected.extend_from_slice(b"axiom.tool.*");
        expected.extend_from_slice(&[0, 0, 1, 0, 0]);
        assert_eq!(data, expected);
    }

    /// The bytes of `Restrictions.send` before permissions were sent by name.
    #[test]
    fn older_clients_get_flags() {
        let written = |restrictions: &Restrictions, protocol, annotations| {
            let mut data = Vec::new();
            restrictions
                .write(&mut data, protocol, annotations)
                .unwrap();
            data
        };
        let operator = Restrictions::none(-1, 1000);
        let limit = [0xA0, 0x06, 0]; // 800 sections and no areas
        assert_eq!(
            written(&operator, Protocol::V7, true),
            [&[1, 1, 1], &limit[..]].concat()
        );
        let everything = [&[1, 1, 1, 0], &[0xFF; 8][..], &limit].concat();
        assert_eq!(written(&operator, Protocol::V8, false), everything);

        let nodes = [
            ("axiom.default", true),
            ("axiom.annotation.create", true),
            ("axiom.editor.use", false),
            ("axiom.capability.tinker", false),
            ("axiom.capability.no_clip", false),
        ];
        let settings: Vec<_> = Permission::EVERY
            .iter()
            .map(|permission| explicit(*permission, &nodes))
            .collect();
        let restrictions = Restrictions::new(&settings, 256, 1);
        assert_eq!(
            written(&restrictions, Protocol::V8, true),
            [1, 0, 0, 1, 0xFF, 0xFF, 0xFE, 0xEF, 0, 0, 1, 0, 1, 0]
        );
    }
}
