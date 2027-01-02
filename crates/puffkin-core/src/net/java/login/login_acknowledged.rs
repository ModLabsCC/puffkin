#[allow(clippy::wildcard_imports)]
use super::*;
use puffkin_util::version::JavaMinecraftVersion;

/// The links in the pause menu of the client.
pub(crate) fn server_links(server: &Server) -> Vec<Link<'_>> {
    let config = &server.advanced_config.server_links;
    if !config.enabled {
        return Vec::new();
    }
    let built_in = [
        (LinkType::BugReport, &config.bug_report),
        (LinkType::Support, &config.support),
        (LinkType::Status, &config.status),
        (LinkType::Feedback, &config.feedback),
        (LinkType::Community, &config.community),
        (LinkType::Website, &config.website),
        (LinkType::Forums, &config.forums),
        (LinkType::News, &config.news),
        (LinkType::Announcements, &config.announcements),
    ]
    .into_iter()
    .filter(|(_, url)| !url.is_empty())
    .map(|(label, url)| Link::new(Label::BuiltIn(label), url));
    let custom = config.custom.iter().map(|(label, url)| {
        let label = TextComponent::text(label.clone());
        Link::new(Label::TextComponent(label.into()), url)
    });
    built_in.chain(custom).collect()
}

impl PendingConnection {
    pub async fn handle_login_acknowledged(
        &mut self,
        server: &Server,
    ) -> Option<PacketHandlerResult> {
        debug!("Handling login acknowledgement");
        // Only valid once `CLoginSuccess` went out. Without this the claimed
        // profile from `SLoginStart` reaches the config phase, and from there the
        // play phase, without ever being authenticated.
        if !self.login_success_sent {
            self.kick(TextComponent::text("Unexpected login acknowledgement"))
                .await;
            return Some(PacketHandlerResult::Stop);
        }
        if let Some(compression) = self.requested_compression.take() {
            self.set_compression(&compression);
        }
        let transferred = self.connection_state.load() == ConnectionState::Transfer;
        self.connection_state.store(ConnectionState::Config);
        self.send_packet_now(&server.get_branding()).await;
        self.look_for_block_mod().await;
        if transferred {
            // The packs change from here on, so the cookie only counts once
            self.send_packet_now(&CConfigStoreCookie::new(&PACK_COOKIE.to_owned(), &[]))
                .await;
        }

        let links = server_links(server);
        // Whoever comes from another server still has the links of that one
        if !links.is_empty() || self.session.is_some() {
            self.send_packet_now(&CConfigServerLinks::new(&links)).await;
        }

        let offered = server
            .java_resource_packs(self.version.load(), &self.server_address, self.server_port)
            .await;
        let PackChanges { push, pop } =
            PackChanges::apply(&mut self.resource_packs, &offered.packs, |pack, offered| {
                pack.has_loaded(&offered.sha1)
            });
        // Removes all packs, so it comes before those of this server
        if self.has_unknown_packs {
            self.send_packet_now(&CConfigRemoveResourcePack::new(None))
                .await;
        }
        for pack in push {
            self.send_packet_now(&CConfigAddResourcePack::new(
                &pack.id,
                &pack.url,
                &pack.sha1,
                pack.required,
                offered.prompt.clone(),
            ))
            .await;
            self.awaited_resource_packs.push(pack.id);
        }
        for id in pop {
            self.send_packet_now(&CConfigRemoveResourcePack::new(Some(&id)))
                .await;
        }
        if self.awaited_resource_packs.is_empty() {
            self.start_known_packs(server).await;
        }
        debug!("login acknowledged");
        None
    }

    /// Starts the known packs exchange. Clients before 1.20.5 have no known packs, so
    /// the registries follow right away.
    pub async fn start_known_packs(&mut self, server: &Server) {
        if std::mem::replace(&mut self.known_packs_started, true) {
            return;
        }
        if self.version.load() >= JavaMinecraftVersion::V_1_20_5 {
            self.send_known_packs(server).await;
        } else {
            let features = server.get_enabled_features();
            self.send_packet_now(&CFeatureFlags::new(&features)).await;
            self.handle_known_packs(server).await;
        }
    }

    pub async fn send_known_packs(&mut self, server: &Server) {
        let features = server.get_enabled_features();
        self.send_packet_now(&CFeatureFlags::new(&features)).await;
        let version_str = CURRENT_MC_VERSION.to_string();
        let loaded_packs = server.datapack_manager.get_loaded_packs();
        let known_packs = server.get_known_packs(&version_str, &loaded_packs);
        self.awaiting_known_packs = true;
        self.send_packet_now(&CKnownPacks::new(&known_packs)).await;
    }
}
