use puffkin_data::{entity::EntityType, sound::Sound};
use puffkin_protocol::java::client::play::SuggestionProviders;

use crate::context::command_context::CommandContext;
use crate::source::{CommandSource, DummySource};
use crate::suggestion::suggestions::{Suggestions, SuggestionsBuilder};

/// The [`Suggestions`] given by a [`SuggestionProvider`].
pub type SuggestionProviderResult = Suggestions;

/// A trait allowing an object to provide suggestions using a
/// [`CommandContext`] and [`SuggestionsBuilder`].
pub trait SuggestionProvider<S: CommandSource = DummySource>: Send + Sync {
    /// Uses a [`CommandContext`] and [`SuggestionsBuilder`] to suggest.
    ///
    /// # Arguments
    /// - `context`: The context to use for building the suggestions.
    /// - `builder`: The builder to consume for the suggestions.
    ///
    /// # Returns
    /// The [`Suggestions`] representing the suggested items.
    fn suggest(
        &self,
        context: &CommandContext<S>,
        builder: SuggestionsBuilder,
    ) -> SuggestionProviderResult;

    /// Who suggests in the client's command tree. By default, clients ask the server, which calls
    /// [`Self::suggest`].
    fn client_side(&self) -> SuggestionProviders {
        SuggestionProviders::AskServer
    }
}

/// What clients suggest by themselves, because only they know what is in their resource packs.
#[derive(Clone, Copy, Debug)]
pub enum ClientSuggestions {
    AvailableSounds,
    PostEffects,
    SummonableEntities,
}

impl<S: CommandSource> SuggestionProvider<S> for ClientSuggestions {
    /// For clients that ask for everything, because they have no command tree.
    fn suggest(
        &self,
        _context: &CommandContext<S>,
        builder: SuggestionsBuilder,
    ) -> SuggestionProviderResult {
        let builder = match self {
            Self::AvailableSounds => builder.filter_and_suggest_resources("", Sound::NAMES),
            // Those clients have none
            Self::PostEffects => builder,
            Self::SummonableEntities => {
                let summonable = EntityType::ALL.iter().filter(|entity| entity.summonable);
                builder.filter_and_suggest_resources("", summonable.map(|e| e.resource_name))
            }
        };
        builder.build()
    }

    fn client_side(&self) -> SuggestionProviders {
        match self {
            Self::AvailableSounds => SuggestionProviders::AvailableSounds,
            Self::PostEffects => SuggestionProviders::PostEffects,
            Self::SummonableEntities => SuggestionProviders::SummonableEntities,
        }
    }
}
