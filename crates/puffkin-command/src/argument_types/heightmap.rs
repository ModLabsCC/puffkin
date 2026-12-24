use puffkin_util::HeightMap;

use crate::argument_types::argument_type::{ArgumentType, JavaClientArgumentType};
use crate::argument_types::string_representable::parse_name;
use crate::context::command_context::CommandContext;
use crate::errors::command_syntax_error::CommandSyntaxError;
use crate::source::CommandSource;
use crate::string_reader::StringReader;
use crate::suggestion::suggestions::{Suggestions, SuggestionsBuilder};

/// The heightmaps that outlive world generation, `HeightmapTypeArgument.keptTypes`.
const KEPT_TYPES: [(&str, HeightMap); 4] = [
    ("world_surface", HeightMap::WorldSurface),
    ("ocean_floor", HeightMap::OceanFloor),
    ("motion_blocking", HeightMap::MotionBlocking),
    (
        "motion_blocking_no_leaves",
        HeightMap::MotionBlockingNoLeaves,
    ),
];

pub struct HeightmapArgumentType;

impl<S: CommandSource> ArgumentType<S> for HeightmapArgumentType {
    type Item = HeightMap;

    fn parse(&self, reader: &mut StringReader) -> Result<Self::Item, CommandSyntaxError> {
        parse_name(reader, &KEPT_TYPES)
    }

    fn client_side_parser(&self) -> JavaClientArgumentType {
        JavaClientArgumentType::Heightmap
    }

    fn list_suggestions(
        &self,
        _context: &CommandContext<S>,
        builder: SuggestionsBuilder,
    ) -> Suggestions {
        builder
            .filter_and_suggest(&KEPT_TYPES.map(|(name, _)| name))
            .build()
    }

    fn examples(&self) -> Vec<String> {
        examples!("world_surface", "ocean_floor")
    }
}

impl HeightmapArgumentType {
    pub fn get<S: CommandSource>(
        context: &CommandContext<S>,
        name: &str,
    ) -> Result<HeightMap, CommandSyntaxError> {
        context.get_argument::<HeightMap>(name).copied()
    }
}
