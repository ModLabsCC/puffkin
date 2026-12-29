//! Placeholders like `%player_name%` in texts.
//!
//! Data packs, plugins and the server itself have some. If more than one has the same name, the
//! first in this order counts.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

use futures::future::join_all;
use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_util::text::TextComponent;
use tokio::time::timeout;
use tracing::debug;

use crate::{
    command::{CommandSender, resolve_component::resolve_component},
    entity::{EntityBase, player::Player},
    plugin::{PluginManager, placeholders::PluginPlaceholder},
    server::Server,
};

/// How long a plugin may take for a value, before the placeholder counts as one without.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(1);

type ValueOf<T> = fn(&T) -> String;

const PLAYER_VALUES: [(&str, ValueOf<Player>); 10] = [
    ("player_name", |player| player.gameprofile.name.clone()),
    ("player_uuid", |player| player.gameprofile.id.to_string()),
    ("player_ping", |player| {
        player.ping.load(Ordering::Relaxed).to_string()
    }),
    ("player_world", |player| {
        player.world().get_world_name().to_owned()
    }),
    ("player_x", |player| block_coordinate(player.position().x)),
    ("player_y", |player| block_coordinate(player.position().y)),
    ("player_z", |player| block_coordinate(player.position().z)),
    ("player_health", |player| {
        player.living_entity.health.load().ceil().to_string()
    }),
    ("player_level", |player| {
        player.get_experience_level().to_string()
    }),
    ("player_gamemode", |player| {
        player.gamemode.load().name().to_owned()
    }),
];

/// A text of its own, unlike the others.
const PLAYER_DISPLAY_NAME: &str = "player_displayname";

const SERVER_VALUES: [(&str, ValueOf<Server>); 4] = [
    ("server_online", |server| {
        server.get_player_count().to_string()
    }),
    ("server_max_players", |server| {
        server.max_players().to_string()
    }),
    ("server_tps", |server| {
        format!("{:.1}", server.profiler.tps(&server.tick_rate_manager))
    }),
    ("server_version", |_| CURRENT_MC_VERSION.to_string()),
];

fn block_coordinate(coordinate: f64) -> String {
    coordinate.floor().to_string()
}

/// Fills in the placeholders of a text for `player`, or for nobody in particular.
///
/// What has no value then stays as it is written. Placeholders in the values stay as well,
/// because players may have written them.
pub async fn fill(
    server: &Arc<Server>,
    player: Option<&Arc<Player>>,
    mut text: TextComponent,
) -> TextComponent {
    let values = values(server, player, &names_in(&mut text)).await;
    text.fill_placeholders(&mut |name| values.get(name).cloned());
    text
}

/// Like [`fill`], but blocks this thread while plugins work out their values.
pub fn fill_blocking(
    server: &Arc<Server>,
    player: Option<&Arc<Player>>,
    mut text: TextComponent,
) -> TextComponent {
    let mut found = Found::by_name(server, player, &names_in(&mut text));
    if !found.plugins.is_empty() {
        PluginManager::stand_still_for(server, found.ask_plugins(server, player));
    }
    let values = found.into_values(server, player);
    text.fill_placeholders(&mut |name| values.get(name).cloned());
    text
}

/// What the placeholders with these names stand for, without those that have no value.
pub(crate) async fn values(
    server: &Arc<Server>,
    player: Option<&Arc<Player>>,
    names: &HashSet<String>,
) -> HashMap<String, TextComponent> {
    let mut found = Found::by_name(server, player, names);
    found.ask_plugins(server, player).await;
    found.into_values(server, player)
}

/// The names of the placeholders in a text, whether they exist or not.
fn names_in(text: &mut TextComponent) -> HashSet<String> {
    let mut names = HashSet::new();
    text.fill_placeholders(&mut |name| {
        names.insert(name.to_owned());
        None
    });
    names
}

/// The names of all placeholders, without the `%`.
#[must_use]
pub fn names(server: &Server) -> BTreeSet<String> {
    let players = PLAYER_VALUES.iter().map(|(name, _)| *name);
    let servers = SERVER_VALUES.iter().map(|(name, _)| *name);
    let mut names: BTreeSet<_> = players
        .chain([PLAYER_DISPLAY_NAME])
        .chain(servers)
        .map(str::to_owned)
        .collect();
    names.extend(server.datapack_manager.placeholder_names());
    names.extend(server.plugin_manager.placeholder_names());
    names
}

/// Placeholders on the way to their values.
#[derive(Default)]
struct Found {
    /// Those that are texts with placeholders of plugins and the server.
    texts: HashMap<String, TextComponent>,
    plugins: HashMap<String, PluginPlaceholder>,
    values: HashMap<String, TextComponent>,
}

impl Found {
    fn by_name(server: &Server, player: Option<&Arc<Player>>, names: &HashSet<String>) -> Self {
        let mut found = Self::default();
        for name in names {
            let text = server.datapack_manager.get_placeholder(name).or_else(|| {
                // It has the prefix of the team.
                let player = player.filter(|_| name == PLAYER_DISPLAY_NAME)?;
                Some(player.get_display_name())
            });
            if let Some(text) = text {
                found.texts.insert(name.clone(), text);
            } else {
                found.add(server, player, name);
            }
        }
        // They can't have each other, so they never go around in circles.
        let mut texts = std::mem::take(&mut found.texts);
        for name in texts.values_mut().flat_map(names_in) {
            found.add(server, player, &name);
        }
        found.texts = texts;
        found
    }

    /// Adds a placeholder of a plugin or the server, if there is one with this name.
    fn add(&mut self, server: &Server, player: Option<&Arc<Player>>, name: &str) {
        if self.values.contains_key(name) || self.plugins.contains_key(name) {
            return;
        }
        if let Some(placeholder) = server.plugin_manager.find_placeholder(name) {
            self.plugins.insert(name.to_owned(), placeholder);
        } else if let Some(value) = built_in(server, player, name) {
            self.values
                .insert(name.to_owned(), TextComponent::text(value));
        }
    }

    async fn ask_plugins(&mut self, server: &Arc<Server>, player: Option<&Arc<Player>>) {
        let answers = self.plugins.drain().map(|(name, placeholder)| async move {
            let value = timeout(ANSWER_TIMEOUT, placeholder.value(server, player));
            value.await.ok().flatten().map(|value| (name, value))
        });
        let answers = join_all(answers).await;
        self.values.extend(answers.into_iter().flatten());
    }

    fn into_values(
        self,
        server: &Arc<Server>,
        player: Option<&Arc<Player>>,
    ) -> HashMap<String, TextComponent> {
        let Self { texts, values, .. } = self;
        let resolve = |(name, mut text): (String, TextComponent)| {
            text.fill_placeholders(&mut |name| values.get(name).cloned());
            let source = player.map_or_else(
                || CommandSender::Console.into_source(server),
                |player| player.get_command_source(server),
            );
            // Like in a function, players need no permission for what a data pack does.
            let source = source.with_output(CommandSender::Dummy);
            let reader = player.map(|player| player.as_ref() as &dyn EntityBase);
            match resolve_component(&source, &text, reader) {
                Ok(text) => Some((name, text)),
                Err(error) => {
                    debug!("Placeholder {name}: {}", error.message.get_text());
                    None
                }
            }
        };
        let texts: HashMap<_, _> = texts.into_iter().filter_map(resolve).collect();
        let mut values = values;
        values.extend(texts);
        values
    }
}

fn built_in(server: &Server, player: Option<&Arc<Player>>, name: &str) -> Option<String> {
    let of_server = || {
        let (_, value) = SERVER_VALUES.iter().find(|(known, _)| *known == name)?;
        Some(value(server))
    };
    let of_player = || {
        let (_, value) = PLAYER_VALUES.iter().find(|(known, _)| *known == name)?;
        player.map(|player| value(player))
    };
    of_server().or_else(of_player)
}

#[cfg(test)]
mod tests {
    use std::{error::Error, marker::PhantomData};

    use puffkin_data::dimension::Dimension;

    use super::*;
    use crate::{
        plugin::{
            BoxFuture, DynEventHandler, EventPriority, EventRwHandler, Payload,
            TypedEventRwHandler,
            placeholders::{PlaceholderHandler, PlaceholderRequest},
        },
        server::recipe::RecipeManager,
        test_support,
    };

    /// Answers with its own name and the argument, but knows nothing about `unknown`.
    struct Echo(&'static str);

    impl EventRwHandler<PlaceholderRequest> for Echo {
        fn handle<'a>(
            &'a self,
            _server: &'a Arc<Server>,
            request: &'a mut PlaceholderRequest,
        ) -> BoxFuture<'a, ()> {
            Box::pin(async move {
                let argument = request.argument.as_deref().unwrap_or("none");
                if argument != "unknown" {
                    request.value = Some(TextComponent::text(format!("{}:{argument}", self.0)));
                }
            })
        }
    }

    fn register(server: &Server, name: &str, echo: &'static str) -> Result<(), String> {
        let handler = TypedEventRwHandler {
            handler: Arc::new(Echo(echo)),
            priority: EventPriority::Normal,
            source: Some("Shop".to_owned()),
            _phantom: PhantomData,
        };
        let handler: Arc<dyn DynEventHandler> =
            Arc::new(PlaceholderHandler::new("Shop", name, handler)?);
        server
            .plugin_manager
            .register_dyn(PlaceholderRequest::get_name_static(), &handler);
        Ok(())
    }

    async fn filled(server: &Arc<Server>, player: Option<&Arc<Player>>, text: &str) -> String {
        let text = TextComponent::text(text.to_owned());
        fill(server, player, text).await.get_text()
    }

    #[tokio::test]
    async fn plugins_get_the_longest_name_and_the_rest_as_argument() -> Result<(), Box<dyn Error>> {
        let folder = tempfile::tempdir()?;
        let server = test_support::server(&folder).await?;
        assert!(register(&server, "", "x").is_err());
        assert!(register(&server, "a b", "x").is_err());
        register(&server, "top", "old")?;
        register(&server, "top", "top")?;
        register(&server, "top_gold", "gold")?;
        for (text, expected) in [
            ("%shop_top%", "top:none"),
            ("%shop_top_3%", "top:3"),
            ("%shop_top_gold%", "gold:none"),
            ("%shop_top_gold_2_a%", "gold:2_a"),
            ("%shop_topic%", "%shop_topic%"),
            ("%shop_top_unknown%", "%shop_top_unknown%"),
        ] {
            assert_eq!(filled(&server, None, text).await, expected);
        }

        server.plugin_manager.unregister_handlers("Shop");
        assert_eq!(filled(&server, None, "%shop_top%").await, "%shop_top%");
        server.stop();
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn data_packs_come_before_plugins_and_the_server() -> Result<(), Box<dyn Error>> {
        let folder = tempfile::tempdir()?;
        let pack = folder.path().join("datapacks/own");
        for (path, content) in [
            ("pack.mcmeta", r#"{"pack":{"description":""}}"#),
            ("data/shop/placeholder/top.json", r#""[%shop_top%]""#),
            ("data/shop/placeholder/lists/all.json", r#""%shop_top%""#),
            ("data/player/placeholder/name.json", r#""~%player_name%""#),
            ("data/shop/placeholder/wrong.json", r#"{"selector":"@"}"#),
            ("data/shop/placeholder/no_text.json", r#"{"a":1}"#),
        ] {
            let path = pack.join(path);
            std::fs::create_dir_all(path.parent().ok_or("a file has a folder")?)?;
            std::fs::write(path, content)?;
        }
        let server = test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Alex")?;
        register(&server, "top", "top")?;
        let load = |packs: &[String]| {
            let packs_of_server = &server.datapack_manager;
            packs_of_server.load_all(folder.path(), packs, &RecipeManager::new());
        };

        load(&["file/own".to_owned()]);
        for (text, expected) in [
            // A pack can use what it replaces, but not another pack.
            ("%shop_top%", "[top:none]"),
            ("%shop_lists/all%", "top:none"),
            ("%player_name%", "~Alex"),
            ("%shop_wrong%", "%shop_wrong%"),
            ("%shop_no_text%", "%shop_no_text%"),
        ] {
            assert_eq!(filled(&server, Some(&player), text).await, expected);
        }
        assert_eq!(
            filled(&server, None, "%player_name%").await,
            "~%player_name%"
        );
        assert!(names(&server).contains("shop_lists/all"));

        load(&[]);
        assert_eq!(
            filled(&server, Some(&player), "%shop_top%").await,
            "top:none"
        );
        assert_eq!(
            filled(&server, Some(&player), "%player_name%").await,
            "Alex"
        );
        server.stop();
        server.shutdown().await;
        Ok(())
    }
}
