#[allow(clippy::wildcard_imports)]
use super::*;
use puffkin_util::version::JavaMinecraftVersion;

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
        if transferred {
            // The packs change from here on, so the cookie only counts once
            self.send_packet_now(&CConfigStoreCookie::new(&PACK_COOKIE.to_owned(), &[]))
                .await;
        }

        if server.advanced_config.server_links.enabled {
            let mut links: Vec<Link> = Vec::new();

            let bug_report = &server.advanced_config.server_links.bug_report;
            if !bug_report.is_empty() {
                links.push(Link::new(Label::BuiltIn(LinkType::BugReport), bug_report));
            }

            let support = &server.advanced_config.server_links.support;
            if !support.is_empty() {
                links.push(Link::new(Label::BuiltIn(LinkType::Support), support));
            }

            let status = &server.advanced_config.server_links.status;
            if !status.is_empty() {
                links.push(Link::new(Label::BuiltIn(LinkType::Status), status));
            }

            let feedback = &server.advanced_config.server_links.feedback;
            if !feedback.is_empty() {
                links.push(Link::new(Label::BuiltIn(LinkType::Feedback), feedback));
            }

            let community = &server.advanced_config.server_links.community;
            if !community.is_empty() {
                links.push(Link::new(Label::BuiltIn(LinkType::Community), community));
            }

            let website = &server.advanced_config.server_links.website;
            if !website.is_empty() {
                links.push(Link::new(Label::BuiltIn(LinkType::Website), website));
            }

            let forums = &server.advanced_config.server_links.forums;
            if !forums.is_empty() {
                links.push(Link::new(Label::BuiltIn(LinkType::Forums), forums));
            }

            let news = &server.advanced_config.server_links.news;
            if !news.is_empty() {
                links.push(Link::new(Label::BuiltIn(LinkType::News), news));
            }

            let announcements = &server.advanced_config.server_links.announcements;
            if !announcements.is_empty() {
                links.push(Link::new(
                    Label::BuiltIn(LinkType::Announcements),
                    announcements,
                ));
            }

            for (key, value) in &server.advanced_config.server_links.custom {
                links.push(Link::new(
                    Label::TextComponent(TextComponent::text(key.clone()).into()),
                    value,
                ));
            }

            self.send_packet_now(&CConfigServerLinks::new(&links)).await;
        }

        let offered = server
            .java_resource_packs(self.version.load(), &self.server_address, self.server_port)
            .await;
        let PackChanges { push, pop } =
            PackChanges::apply(&mut self.resource_packs, &offered.packs, |pack, offered| {
                pack.has_loaded(&offered.sha1)
            });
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
