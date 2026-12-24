use puffkin_command::argument_types::FromStringReader;
use puffkin_command::argument_types::argument_type::{ArgumentType, JavaClientArgumentType};
use puffkin_command::argument_types::string_representable::parse_name;
use puffkin_command::context::command_context::CommandContext;
use puffkin_command::errors::command_syntax_error::CommandSyntaxError;
use puffkin_command::source::CommandSource;
use puffkin_command::string_reader::StringReader;
use puffkin_command::suggestion::suggestions::{Suggestions, SuggestionsBuilder};
use puffkin_data::{Mirror, Rotation};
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

const ROTATIONS: [(&str, Rotation); 4] = [
    ("none", Rotation::None),
    ("clockwise_90", Rotation::Clockwise90),
    ("180", Rotation::Rotate180),
    ("counterclockwise_90", Rotation::CounterClockwise90),
];

const MIRRORS: [(&str, Mirror); 3] = [
    ("none", Mirror::None),
    ("left_right", Mirror::LeftRight),
    ("front_back", Mirror::FrontBack),
];

pub struct TemplateRotationArgumentType;

impl<S: CommandSource> ArgumentType<S> for TemplateRotationArgumentType {
    type Item = Rotation;

    fn parse(&self, reader: &mut StringReader) -> Result<Self::Item, CommandSyntaxError> {
        parse_name(reader, &ROTATIONS)
    }

    fn client_side_parser(&self) -> JavaClientArgumentType {
        JavaClientArgumentType::TemplateRotation
    }

    fn list_suggestions(
        &self,
        _context: &CommandContext<S>,
        builder: SuggestionsBuilder,
    ) -> Suggestions {
        builder
            .filter_and_suggest(&ROTATIONS.map(|(name, _)| name))
            .build()
    }

    fn examples(&self) -> Vec<String> {
        examples!("none", "clockwise_90")
    }
}

impl TemplateRotationArgumentType {
    pub fn get<S: CommandSource>(
        context: &CommandContext<S>,
        name: &str,
    ) -> Result<Rotation, CommandSyntaxError> {
        context.get_argument::<Rotation>(name).copied()
    }
}

pub struct TemplateMirrorArgumentType;

impl<S: CommandSource> ArgumentType<S> for TemplateMirrorArgumentType {
    type Item = Mirror;

    fn parse(&self, reader: &mut StringReader) -> Result<Self::Item, CommandSyntaxError> {
        parse_name(reader, &MIRRORS)
    }

    fn client_side_parser(&self) -> JavaClientArgumentType {
        JavaClientArgumentType::TemplateMirror
    }

    fn list_suggestions(
        &self,
        _context: &CommandContext<S>,
        builder: SuggestionsBuilder,
    ) -> Suggestions {
        builder
            .filter_and_suggest(&MIRRORS.map(|(name, _)| name))
            .build()
    }

    fn examples(&self) -> Vec<String> {
        examples!("none", "left_right")
    }
}

impl TemplateMirrorArgumentType {
    pub fn get<S: CommandSource>(
        context: &CommandContext<S>,
        name: &str,
    ) -> Result<Mirror, CommandSyntaxError> {
        context.get_argument::<Mirror>(name).copied()
    }
}
