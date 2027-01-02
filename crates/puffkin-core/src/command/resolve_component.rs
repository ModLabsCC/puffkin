//! Fills in the parts of text components only the server knows, like vanilla's
//! `ComponentUtils.resolve`.

use std::borrow::Cow;

use puffkin_nbt::compound::NbtCompound;
use puffkin_nbt::tag::NbtTag;
use puffkin_protocol::NumberFormat;
use puffkin_util::identifier::Identifier;
use puffkin_util::math::position::BlockPos;
use puffkin_util::text::color::NamedColor;
use puffkin_util::text::hover::HoverEvent;
use puffkin_util::text::{
    NbtSource, ScoreReference, TextComponent, TextComponentBase, TextContent,
};

use crate::command::argument_types::argument_type::ArgumentType;
use crate::command::argument_types::component::{ComponentArgumentType, ERROR_INVALID_JSON};
use crate::command::argument_types::coordinates::block_pos::BlockPosArgumentType;
use crate::command::argument_types::entity::NOT_SINGLE_ENTITY_ERROR_TYPE;
use crate::command::argument_types::entity_selector::parser::EntitySelectorParser;
use crate::command::argument_types::entity_selector::{EntitySelector, comparable_nbt};
use crate::command::argument_types::nbt_path::NbtPathArgumentType;
use crate::command::context::command_context::CommandContext;
use crate::command::context::command_source::CommandSource;
use crate::command::data_accessor::snbt_colorful_display;
use crate::command::errors::command_syntax_error::CommandSyntaxError;
use crate::command::string_reader::StringReader;
use crate::entity::EntityBase;

/// Components nested deeper than this stay unresolved.
const DEPTH_LIMIT: usize = 100;

/// How many NBT contents are looked up for one component.
const NBT_CONTENT_LIMIT: usize = 65536;

/// How long the JSON of everything found for one component may get. Each separator inside of a
/// separator multiplies it, and clients can't read a longer component anyway.
const FOUND_LENGTH_LIMIT: usize = 2_097_152;

/// The score holder name that stands for whoever reads the component.
const WILDCARD: &str = "*";

/// The component argument `name`, resolved for the command's source.
pub fn get_resolved_component(
    context: &CommandContext,
    name: &str,
) -> Result<TextComponent, CommandSyntaxError> {
    let component = ComponentArgumentType::get(context, name)?;
    resolve_component(
        &context.source,
        &component,
        context.source.entity.as_deref(),
    )
}

/// Replaces the selectors, scores and NBT values in `component` with what `source` finds for them.
/// `reader` is the entity whose scores a `*` stands for.
pub fn resolve_component(
    source: &CommandSource,
    component: &TextComponent,
    reader: Option<&dyn EntityBase>,
) -> Result<TextComponent, CommandSyntaxError> {
    Resolver {
        source,
        reader: reader.map(EntityBase::get_scoreboard_name),
        nbt_contents: 0,
        found_length: 0,
    }
    .resolve(&component.0, 0)
    .map(TextComponent)
}

struct Resolver<'a> {
    source: &'a CommandSource,
    reader: Option<String>,
    nbt_contents: usize,
    found_length: usize,
}

impl Resolver<'_> {
    fn resolve(
        &mut self,
        component: &TextComponentBase,
        depth: usize,
    ) -> Result<TextComponentBase, CommandSyntaxError> {
        if depth > DEPTH_LIMIT {
            return Ok(component.clone());
        }
        let mut result = self.resolve_content(&component.content, depth + 1)?;
        for sibling in &component.extra {
            result.extra.push(self.resolve(sibling, depth + 1)?);
        }

        let mut style = (*component.style).clone();
        if let Some(HoverEvent::ShowText { value }) = &mut style.hover_event {
            *value = self.resolve_all(value, depth + 1)?;
        }
        *result.style = style.apply_to(&result.style);
        Ok(result)
    }

    fn resolve_all(
        &mut self,
        components: &[TextComponentBase],
        depth: usize,
    ) -> Result<Vec<TextComponentBase>, CommandSyntaxError> {
        components
            .iter()
            .map(|component| self.resolve(component, depth))
            .collect()
    }

    fn resolve_content(
        &mut self,
        content: &TextContent,
        depth: usize,
    ) -> Result<TextComponentBase, CommandSyntaxError> {
        let content = match content {
            TextContent::Translate {
                translate,
                bedrock_translate,
                fallback,
                with,
            } => TextContent::Translate {
                translate: translate.clone(),
                bedrock_translate: bedrock_translate.clone(),
                fallback: fallback.clone(),
                with: self.resolve_all(with, depth)?,
            },
            TextContent::EntityNames {
                selector,
                separator,
            } => return self.resolve_names(selector, separator.as_deref(), depth),
            TextContent::Score { score } => return self.resolve_score(score),
            TextContent::Nbt {
                nbt,
                interpret,
                plain,
                separator,
                source,
            } => {
                if self.nbt_contents > NBT_CONTENT_LIMIT || self.found_length > FOUND_LENGTH_LIMIT {
                    return Ok(TextComponent::empty().0);
                }
                self.nbt_contents += 1;
                let values = self.find_nbt(nbt, source)?;
                let separator = match separator {
                    Some(separator) => self.resolve(separator, depth)?,
                    None => TextComponent::text(", ").0,
                };
                let values = if *interpret {
                    self.interpret_values(&values, depth)
                } else {
                    values
                        .iter()
                        .map(|value| display_value(value, *plain))
                        .collect()
                };
                return Ok(if self.has_room_for(&values, &separator) {
                    append_all(values, &separator)
                } else {
                    TextComponent::empty().0
                });
            }
            TextContent::AtlasSprite {
                sprite,
                atlas,
                fallback: Some(fallback),
            } => TextContent::AtlasSprite {
                sprite: sprite.clone(),
                atlas: atlas.clone(),
                fallback: Some(Box::new(self.resolve(fallback, depth)?)),
            },
            content => content.clone(),
        };
        Ok(TextComponentBase {
            content: Box::new(content),
            style: Box::default(),
            extra: Vec::new(),
        })
    }

    fn resolve_names(
        &mut self,
        selector: &str,
        separator: Option<&TextComponentBase>,
        depth: usize,
    ) -> Result<TextComponentBase, CommandSyntaxError> {
        if self.found_length > FOUND_LENGTH_LIMIT {
            return Ok(TextComponent::empty().0);
        }
        let separator = match separator {
            Some(separator) => self.resolve(separator, depth)?,
            None => TextComponent::text(", ").color_named(NamedColor::Gray).0,
        };
        let entities = parse_selector(selector)?.find_entities(self.source)?;
        let mut names: Vec<_> = entities
            .iter()
            .map(|entity| entity.get_display_name().0)
            .collect();
        if !self.has_room_for(&names, &separator) {
            return Ok(TextComponent::empty().0);
        }
        if names.len() == 1 {
            return Ok(names.remove(0));
        }
        let names = names.into_iter().map(TextComponent).collect();
        Ok(TextComponent::join(names, &TextComponent(separator)).0)
    }

    /// Counts `values` with `separator` in between towards [`FOUND_LENGTH_LIMIT`].
    fn has_room_for(
        &mut self,
        values: &[TextComponentBase],
        separator: &TextComponentBase,
    ) -> bool {
        let length = |component| serde_json::to_string(component).map_or(0, |json| json.len());
        let separators = length(separator).saturating_mul(values.len().saturating_sub(1));
        self.found_length = values
            .iter()
            .map(length)
            .fold(self.found_length, usize::saturating_add)
            .saturating_add(separators);
        self.found_length <= FOUND_LENGTH_LIMIT
    }

    fn resolve_score(
        &self,
        score: &ScoreReference,
    ) -> Result<TextComponentBase, CommandSyntaxError> {
        let holder = self.score_holder(&score.name)?;
        let scoreboard = self
            .source
            .world()
            .scoreboard
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (Some(objective), Some(score)) = (
            scoreboard.get_objective(&score.objective),
            scoreboard.get_score(&holder, &score.objective),
        ) else {
            return Ok(TextComponent::empty().0);
        };
        let format = score
            .number_format
            .as_ref()
            .or(objective.number_format.as_ref());
        Ok(format_score(score.value.0, format).0)
    }

    fn score_holder<'n>(&self, name: &'n str) -> Result<Cow<'n, str>, CommandSyntaxError> {
        if name == WILDCARD {
            return Ok(self.reader.clone().map_or(Cow::Borrowed(name), Cow::Owned));
        }
        let Ok(selector) = parse_selector(name) else {
            return Ok(Cow::Borrowed(name));
        };
        match selector.find_entities(self.source)?.as_slice() {
            [] => Ok(Cow::Borrowed(name)),
            [entity] => Ok(Cow::Owned(entity.get_scoreboard_name())),
            _ => Err(NOT_SINGLE_ENTITY_ERROR_TYPE.create_without_context()),
        }
    }

    fn find_nbt(&self, path: &str, source: &NbtSource) -> Result<Vec<NbtTag>, CommandSyntaxError> {
        let path = parse_whole(path, |reader| {
            ArgumentType::<CommandSource>::parse(&NbtPathArgumentType, reader)
        })?;
        let roots: Vec<NbtCompound> = match source {
            NbtSource::Entity(selector) => parse_selector(selector)?
                .find_entities(self.source)?
                .iter()
                .map(|entity| comparable_nbt(entity.as_ref()))
                .collect(),
            NbtSource::Block(position) => {
                let position = parse_whole(position, |reader| {
                    ArgumentType::<CommandSource>::parse(&BlockPosArgumentType, reader)
                })?;
                let position = BlockPos::floored_v(position.resolve(self.source));
                let world = self.source.world();
                world
                    .is_loaded(&position)
                    .then(|| world.get_block_entity_nbt(&position))
                    .flatten()
                    .into_iter()
                    .collect()
            }
            NbtSource::Storage(identifier) => {
                let identifier = Identifier::parse(identifier)
                    .map_err(|error| invalid_component(&error.to_string()))?;
                let storage = self
                    .source
                    .server()
                    .command_storage
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                vec![
                    storage
                        .get(&identifier.to_string())
                        .cloned()
                        .unwrap_or_default(),
                ]
            }
        };
        Ok(roots
            .into_iter()
            .filter_map(|root| path.get(&NbtTag::Compound(root)).ok())
            .flatten()
            .collect())
    }

    /// Reads the values as components, leaving out those that are none.
    fn interpret_values(&mut self, values: &[NbtTag], depth: usize) -> Vec<TextComponentBase> {
        let mut components = Vec::new();
        for value in values {
            if self.found_length > FOUND_LENGTH_LIMIT {
                break;
            }
            let component = TextComponent::parse_nbt(value)
                .map_err(|error| error.to_string())
                .and_then(|component| {
                    self.resolve(&component.0, depth)
                        .map_err(|error| error.message.get_text())
                });
            match component {
                Ok(component) => components.push(component),
                Err(error) => tracing::warn!("Failed to parse component: {error}"),
            }
        }
        components
    }
}

/// Appends the values after the first to it, with `separator` in between.
fn append_all(values: Vec<TextComponentBase>, separator: &TextComponentBase) -> TextComponentBase {
    values
        .into_iter()
        .reduce(|mut first, next| {
            first.extra.push(separator.clone());
            first.extra.push(next);
            first
        })
        .unwrap_or_else(|| TextComponent::empty().0)
}

fn display_value(value: &NbtTag, plain: bool) -> TextComponentBase {
    let value = snbt_colorful_display(value, 0);
    if plain {
        TextComponent::text(value.get_text()).0
    } else {
        // The parent keeps the first value's color off the ones appended to it.
        TextComponent::empty().add_child(value).0
    }
}

fn format_score(value: i32, format: Option<&NumberFormat>) -> TextComponent {
    match format {
        Some(NumberFormat::Blank) => TextComponent::empty(),
        Some(NumberFormat::Fixed(text)) => text.clone(),
        Some(NumberFormat::Styled(style)) => {
            let mut text = TextComponent::text(value.to_string());
            *text.0.style = style.clone();
            text
        }
        None => TextComponent::text(value.to_string()),
    }
}

fn parse_selector(selector: &str) -> Result<EntitySelector, CommandSyntaxError> {
    parse_whole(selector, |reader| {
        EntitySelectorParser::new(reader, true).parse_and_consume()
    })
}

/// Parses `text` with `parse`, which has to read all of it.
fn parse_whole<T>(
    text: &str,
    parse: impl FnOnce(&mut StringReader) -> Result<T, CommandSyntaxError>,
) -> Result<T, CommandSyntaxError> {
    let mut reader = StringReader::new(text);
    let value = parse(&mut reader)?;
    if reader.can_read_char() {
        return Err(invalid_component(&format!(
            "Trailing data: {}",
            reader.remaining_part()
        )));
    }
    Ok(value)
}

fn invalid_component(reason: &str) -> CommandSyntaxError {
    ERROR_INVALID_JSON.create_without_context(TextComponent::text(reason.to_owned()))
}

#[cfg(test)]
mod tests {
    use puffkin_data::dimension::Dimension;
    use puffkin_data::entity::EntityType;
    use puffkin_util::math::vector2::Vector2;
    use puffkin_util::math::vector3::Vector3;
    use puffkin_util::text::color::Color;

    use super::*;
    use crate::command::CommandSender;
    use crate::entity::r#type::from_type;
    use crate::test_support;

    fn resolve(json: &str) -> TextComponent {
        let component = serde_json::from_str(json).unwrap();
        resolve_component(&CommandSource::dummy(), &component, None).unwrap()
    }

    #[test]
    fn components_without_server_values_stay_the_same() {
        let json = r#"{"translate":"a.b","with":["x",{"text":"y","bold":true}],"color":"red",
            "hover_event":{"action":"show_text","value":{"text":"tip"}},"extra":[{"keybind":"key.jump"}]}"#;
        assert_eq!(resolve(json), serde_json::from_str(json).unwrap());
    }

    #[test]
    fn deep_components_are_not_resolved_further() {
        let mut component = TextComponent::text("end");
        for _ in 0..DEPTH_LIMIT * 2 {
            component = TextComponent::text("").add_child(component);
        }
        let resolved = resolve_component(&CommandSource::dummy(), &component, None).unwrap();
        assert_eq!(resolved, component);
    }

    #[tokio::test]
    async fn separators_in_separators_end() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let position = Vector3::new(8.0, 100.0, 8.0);
        for _ in 0..3 {
            let kind = &EntityType::ARMOR_STAND;
            world.add_entity_silent(from_type(kind, position, &world, uuid::Uuid::new_v4()));
        }
        let source = CommandSource::new(
            CommandSender::Console,
            world,
            None,
            position,
            Vector2::new(0.0, 0.0),
            "Test".to_owned(),
            TextComponent::text("Test"),
            server.clone(),
        );
        let nested = |levels: usize| {
            let start = r#"{"selector":"@e","separator":"#.repeat(levels);
            let json = format!(r#"{start}"|"{}"#, "}".repeat(levels));
            let component = serde_json::from_str(&json).unwrap();
            resolve_component(&source, &component, None).unwrap()
        };
        assert_eq!(nested(2).get_text().matches('|').count(), 4);
        let long = serde_json::to_string(&nested(60))?.len();
        assert!(long <= FOUND_LENGTH_LIMIT, "{long}");
        server.stop();
        server.shutdown().await;
        Ok(())
    }

    #[test]
    fn values_are_appended_to_the_first() {
        let values = |count: i32| -> Vec<_> {
            (0..count)
                .map(|value| display_value(&NbtTag::Int(value), false))
                .collect()
        };
        let separator = TextComponent::text("|").0;
        let text = |count| TextComponent(append_all(values(count), &separator)).get_text();
        assert_eq!([text(0), text(1), text(3)], ["", "0", "0|1|2"]);
    }

    #[test]
    fn scores_follow_their_number_format() {
        let styled = NumberFormat::Styled(
            puffkin_util::text::style::Style::default().color(Color::Named(NamedColor::Red)),
        );
        assert_eq!(
            format_score(7, Some(&styled)),
            TextComponent::text("7").color_named(NamedColor::Red)
        );
        assert_eq!(
            format_score(7, Some(&NumberFormat::Fixed(TextComponent::text("x")))).get_text(),
            "x"
        );
        assert_eq!(format_score(7, Some(&NumberFormat::Blank)).get_text(), "");
        assert_eq!(format_score(7, None).get_text(), "7");
    }

    #[test]
    fn selectors_have_to_end_with_the_text() {
        assert!(parse_selector("@e[type=pig]").is_ok());
        assert!(parse_selector("@e[type=pig] x").is_err());
        assert!(parse_selector("@e[type=").is_err());
    }
}
