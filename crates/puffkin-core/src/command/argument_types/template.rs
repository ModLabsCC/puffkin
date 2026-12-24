use puffkin_command::argument_types::FromStringReader;
use puffkin_command::argument_types::argument_type::{ArgumentType, JavaClientArgumentType};
use puffkin_command::context::command_context::CommandContext;
use puffkin_command::errors::command_syntax_error::CommandSyntaxError;
use puffkin_command::source::CommandSource;
use puffkin_command::string_reader::StringReader;
use puffkin_command::suggestion::suggestions::{Suggestions, SuggestionsBuilder};
use puffkin_protocol::java::client::play::SuggestionProviders;
use puffkin_util::identifier::Identifier;

pub struct TemplateNameArgumentType;

impl<S: CommandSource> ArgumentType<S> for TemplateNameArgumentType {
    type Item = String;

    fn parse(&self, reader: &mut StringReader) -> Result<Self::Item, CommandSyntaxError> {
        let identifier = Identifier::from_reader(reader)?;
        Ok(identifier.to_string())
    }

    fn list_suggestions(
        &self,
        _context: &CommandContext<S>,
        builder: SuggestionsBuilder,
    ) -> Suggestions {
        let names = puffkin_world::generation::structure::template::all_template_names();
        builder
            .filter_and_suggest_iter(names.iter().copied())
            .build()
    }

    fn client_side_parser(&'_ self) -> JavaClientArgumentType {
        JavaClientArgumentType::ResourceLocation
    }

    fn override_suggestion_providers(&self) -> Option<SuggestionProviders> {
        Some(SuggestionProviders::AskServer)
    }

    fn examples(&self) -> Vec<String> {
        vec!["igloo/top".to_string()]
    }
}
