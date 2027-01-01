use std::sync::Arc;

use puffkin_core::plugin::{Payload, item_looks::ItemLookRequest};
use puffkin_data::item_look::ItemLook;
use puffkin_util::{
    identifier::Identifier,
    text::color::{Color, RGBColor},
};
use tokio::sync::Mutex;
use wasmtime::component::Resource;

use crate::{
    context::from_wit_priority,
    item_stack::from_wit_data_component,
    puffkin::plugin::{
        event::{
            EventPriority, ItemLook as WitItemLook, ItemLookRequest as WitItemLookRequest,
            ItemNameColor,
        },
        item_looks::Host,
        player::Player as WitPlayer,
    },
    state::PluginHostState,
    text::map_named_color,
};

impl Host for PluginHostState {
    fn register(
        &mut self,
        handler_id: u32,
        priority: EventPriority,
        wants_buttons: bool,
    ) -> wasmtime::Result<()> {
        if let Some(context) = self.active_context() {
            let event = ItemLookRequest::get_name_static();
            let priority = from_wit_priority(priority);
            let handler = self.event_handler(&context, handler_id, event, priority, true)?;
            context.register_item_look_dyn(handler, wants_buttons);
        }
        Ok(())
    }

    fn refresh(&mut self, player: Resource<WitPlayer>) -> wasmtime::Result<()> {
        self.get(&player)?.refresh_item_looks();
        Ok(())
    }
}

impl PluginHostState {
    pub(crate) fn add_item_look_request(
        &mut self,
        request: ItemLookRequest,
    ) -> wasmtime::Result<WitItemLookRequest> {
        Ok(WitItemLookRequest {
            player: self.add(request.player)?,
            item: self.add(Arc::new(Mutex::new(request.item)))?,
            is_button: request.is_button,
        })
    }

    pub(crate) fn take_item_look(
        &mut self,
        look: WitItemLook,
    ) -> wasmtime::Result<Result<ItemLook, String>> {
        let name = look.name.map(|name| self.take(name)).transpose()?;
        let lore = look.lore.into_iter().map(|line| self.take(line));
        let lore = lore.collect::<wasmtime::Result<_>>()?;
        let tooltip_style = look.tooltip_style.as_deref().map(Identifier::parse);
        // The client can't read the packet with such a style.
        let tooltip_style = match tooltip_style.transpose() {
            Ok(style) => style.map(|style| style.to_string()),
            Err(error) => return Ok(Err(format!("bad tooltip style: {error}"))),
        };
        Ok(Ok(ItemLook {
            name,
            name_color: look.name_color.map(|color| match color {
                ItemNameColor::Named(color) => Color::Named(map_named_color(color)),
                ItemNameColor::Rgb(color) => Color::Rgb(RGBColor::new(color.r, color.g, color.b)),
            }),
            lore,
            replaces_lore: look.replaces_lore,
            hidden: look
                .hidden
                .into_iter()
                .map(from_wit_data_component)
                .collect(),
            tooltip_style,
        }))
    }
}
