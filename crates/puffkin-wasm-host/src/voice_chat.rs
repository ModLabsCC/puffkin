use std::sync::Arc;

use puffkin_core::{
    net::voice_chat::{Channel, ChannelRole, VoiceChat},
    plugin::events::player::{PlayerVoiceChatEvent, VoiceChatChange},
};
use wasmtime::component::Resource;

use crate::{
    puffkin::plugin::{
        player::Player as WitPlayer,
        uuid::Uuid as WitUuid,
        voice_chat::{
            ChannelMember, ChannelOptions, ChannelRole as WitRole, Host, VoiceChange, VoiceEvent,
        },
    },
    state::PluginHostState,
    uuid::UuidExt,
};

impl Host for PluginHostState {
    fn is_connected(&mut self, player: Resource<WitPlayer>) -> wasmtime::Result<bool> {
        let id = self.get(&player)?.gameprofile.id;
        Ok(self
            .voice_chat()
            .is_some_and(|voice| voice.is_connected(id)))
    }

    fn is_speaking(&mut self, player: Resource<WitPlayer>) -> wasmtime::Result<bool> {
        let id = self.get(&player)?.gameprofile.id;
        Ok(self.voice_chat().is_some_and(|voice| voice.is_speaking(id)))
    }

    fn set_muted(&mut self, player: Resource<WitPlayer>, muted: bool) -> wasmtime::Result<()> {
        let id = self.get(&player)?.gameprofile.id;
        if let Some(voice_chat) = self.voice_chat() {
            voice_chat.set_muted(self.owner()?, id, muted);
        }
        Ok(())
    }

    fn is_muted(&mut self, player: Resource<WitPlayer>) -> wasmtime::Result<bool> {
        let id = self.get(&player)?.gameprofile.id;
        Ok(self.voice_chat().is_some_and(|voice| voice.is_muted(id)))
    }

    fn join_channel(
        &mut self,
        player: Resource<WitPlayer>,
        channel: String,
        role: WitRole,
    ) -> wasmtime::Result<()> {
        let options = ChannelOptions {
            is_shared: false,
            shown_as: None,
        };
        self.join_channel_with(player, channel, role, options)
    }

    fn join_channel_with(
        &mut self,
        player: Resource<WitPlayer>,
        channel: String,
        role: WitRole,
        options: ChannelOptions,
    ) -> wasmtime::Result<()> {
        let id = self.get(&player)?.gameprofile.id;
        let role = ChannelRole {
            speaks: role.speaks,
            listens: role.listens,
            is_private: role.is_private,
            is_shared: options.is_shared,
            shown_as: options.shown_as,
        };
        if let Some(voice_chat) = self.voice_chat() {
            voice_chat.join_channel(&self.channel(channel)?, id, role);
        }
        Ok(())
    }

    fn leave_channel(
        &mut self,
        player: Resource<WitPlayer>,
        channel: String,
    ) -> wasmtime::Result<bool> {
        let id = self.get(&player)?.gameprofile.id;
        let channel = self.channel(channel)?;
        Ok((self.voice_chat()).is_some_and(|voice| voice.leave_channel(&channel, id)))
    }

    fn get_channel_members(
        &mut self,
        channel: String,
    ) -> wasmtime::Result<Vec<Resource<WitPlayer>>> {
        let channel = self.channel(channel)?;
        let members = self
            .voice_chat()
            .map(|voice| voice.channel_members(&channel));
        let members = members.into_iter().flatten();
        members.map(|player| self.add(player)).collect()
    }

    fn get_all_channel_members(
        &mut self,
        channel: String,
        is_shared: bool,
    ) -> wasmtime::Result<Vec<ChannelMember>> {
        let channel = self.channel(channel)?;
        let members = self
            .voice_chat()
            .map(|voice| voice.all_channel_members(&channel, is_shared));
        let members = members.into_iter().flatten();
        members
            .map(|member| {
                Ok(ChannelMember {
                    id: WitUuid::to_wit(&member.id),
                    name: member.name,
                    speaks: member.speaks,
                    listens: member.listens,
                    is_speaking: member.is_speaking,
                    player: member.player.map(|player| self.add(player)).transpose()?,
                })
            })
            .collect()
    }

    fn register_handler(&mut self, handler_id: u32, change: VoiceChange) -> wasmtime::Result<()> {
        let wanted = match change {
            VoiceChange::Connected => VoiceChatChange::Connected,
            VoiceChange::Disconnected => VoiceChatChange::Disconnected,
            VoiceChange::StartedSpeaking => VoiceChatChange::StartedSpeaking,
            VoiceChange::StoppedSpeaking => VoiceChatChange::StoppedSpeaking,
        };
        self.register_filtered(handler_id, move |event: &PlayerVoiceChatEvent| {
            event.change == wanted
        })
    }
}

impl PluginHostState {
    fn voice_chat(&self) -> Option<&VoiceChat> {
        self.server.as_ref()?.voice_chat.get().map(Arc::as_ref)
    }

    fn channel(&self, name: String) -> wasmtime::Result<Channel> {
        let owner = self.owner()?.to_owned();
        Ok(Channel { owner, name })
    }

    pub(crate) fn add_voice_event(
        &mut self,
        event: PlayerVoiceChatEvent,
    ) -> wasmtime::Result<VoiceEvent> {
        Ok(VoiceEvent {
            player: self.add(event.player)?,
            change: match event.change {
                VoiceChatChange::Connected => VoiceChange::Connected,
                VoiceChatChange::Disconnected => VoiceChange::Disconnected,
                VoiceChatChange::StartedSpeaking => VoiceChange::StartedSpeaking,
                VoiceChatChange::StoppedSpeaking => VoiceChange::StoppedSpeaking,
            },
        })
    }
}
