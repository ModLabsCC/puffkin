//! Lines on the right of the screen

use std::sync::Arc;

use crate::{Player, TextComponent, host::scoreboard::Sidebar as ServerSidebar};

/// Lines on the right of the screen, for Java and Bedrock players
///
/// Every player can see the same one, also with lines of their own. The server only sends the
/// lines that change, so nothing flickers. It is independent of the scoreboard and of the sidebars
/// of other plugins: the one that was shown last is visible, and the others come back after it
///
/// Clients show 15 lines. Bedrock and Java before 1.20.3 also show a number behind each of them
///
/// ```rust,ignore
/// use puffkin_plugin_api::{Player, sidebar::Sidebar};
///
/// fn welcome(player: &Player) -> Sidebar {
///     let sidebar = Sidebar::new("<gold>SkyRealm");
///     sidebar.set_lines(["Coins: 100", "", "play.example.com"]);
///     sidebar.show(player);
///     sidebar
/// }
///
/// fn pay(sidebar: &Sidebar, player: &Player, coins: u32) {
///     // The others still see the line for everyone
///     sidebar.set_line_for(player, 0, format!("Coins: {coins}"));
/// }
/// ```
///
/// It stays on the screens when the last clone of it is dropped. A player who joins again does not
/// have it any more, and it goes away with the plugin
#[derive(Clone)]
pub struct Sidebar(Arc<ServerSidebar>);

impl Sidebar {
    /// Creates one without lines that nobody sees yet
    pub fn new(title: impl Into<TextComponent>) -> Self {
        Self(Arc::new(ServerSidebar::new(title.into())))
    }

    /// Changes the title for everyone
    pub fn set_title(&self, title: impl Into<TextComponent>) {
        self.0.set_title(title.into());
    }

    /// Changes all lines for everyone, the first one is on top
    pub fn set_lines<L: Into<TextComponent>>(&self, lines: impl IntoIterator<Item = L>) {
        self.0.set_lines(texts(lines));
    }

    /// Changes one line for everyone. If there are not that many, those before it are empty
    pub fn set_line(&self, index: u32, line: impl Into<TextComponent>) {
        self.0.set_line(index, line.into());
    }

    /// Changes the first lines for one player, who sees these instead of those for everyone
    pub fn set_lines_for<L: Into<TextComponent>>(
        &self,
        player: &Player,
        lines: impl IntoIterator<Item = L>,
    ) {
        player.set_sidebar_lines(&self.0, texts(lines));
    }

    /// Changes one line for one player
    pub fn set_line_for(&self, player: &Player, index: u32, line: impl Into<TextComponent>) {
        player.set_sidebar_line(&self.0, index, Some(line.into()));
    }

    /// Shows a player the line for everyone again
    pub fn reset_line_for(&self, player: &Player, index: u32) {
        player.set_sidebar_line(&self.0, index, None);
    }

    /// Shows it to a player, over every other one
    pub fn show(&self, player: &Player) {
        player.show_sidebar(&self.0);
    }

    /// Hides it from a player, who sees the one before it again
    pub fn hide(&self, player: &Player) {
        player.hide_sidebar(&self.0);
    }

    /// Hides it from everyone
    pub fn hide_from_all(&self) {
        self.0.hide_from_all();
    }
}

fn texts<L: Into<TextComponent>>(lines: impl IntoIterator<Item = L>) -> Vec<TextComponent> {
    lines.into_iter().map(Into::into).collect()
}
