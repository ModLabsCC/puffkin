use puffkin_core::{
    placeholder,
    plugin::{EventPriority, Payload, placeholders::PlaceholderRequest},
};
use wasmtime::component::{Accessor, HasSelf, Resource};

use crate::{
    AccessorExt, in_active_context,
    puffkin::plugin::{
        placeholders::{Host, HostWithStore, PlaceholderRequest as WitPlaceholderRequest},
        player::Player as WitPlayer,
        text::TextComponent as WitTextComponent,
    },
    state::PluginHostState,
};

impl Host for PluginHostState {
    fn register(&mut self, handler_id: u32, name: String) -> wasmtime::Result<Result<(), String>> {
        let Some(context) = self.active_context() else {
            return Ok(Ok(()));
        };
        let event = PlaceholderRequest::get_name_static();
        let priority = EventPriority::Normal;
        let handler = self.event_handler(&context, handler_id, event, priority, true)?;
        Ok(context.register_placeholder_dyn(&name, handler))
    }
}

impl HostWithStore<PluginHostState> for HasSelf<PluginHostState> {
    async fn fill(
        accessor: &Accessor<PluginHostState, Self>,
        player: Option<Resource<WitPlayer>>,
        text: Resource<WitTextComponent>,
    ) -> wasmtime::Result<Resource<WitTextComponent>> {
        let player = player.map(|player| accessor.get_res(&player)).transpose()?;
        let text = accessor.get_res(&text)?;
        let server = accessor.server()?;
        let filled = placeholder::fill(&server, player.as_ref(), text);
        // The value can come from this plugin, which has to go on meanwhile.
        let filled = in_active_context(accessor, filled).await?;
        accessor.add_res(filled)
    }
}

impl PluginHostState {
    pub(crate) fn add_placeholder_request(
        &mut self,
        request: PlaceholderRequest,
    ) -> wasmtime::Result<WitPlaceholderRequest> {
        Ok(WitPlaceholderRequest {
            player: request.player.map(|player| self.add(player)).transpose()?,
            argument: request.argument,
        })
    }
}
