use crate::command::argument_types::entity::ENTITY_SELECTOR_PERMISSION;
use crate::command::argument_types::entity_selector::option::{
    EntitySelectorOption, INAPPLICABLE_OPTION_ERROR_TYPE, UNKNOWN_OPTION_ERROR_TYPE,
};
use crate::command::argument_types::entity_selector::{
    EntitySelector, EntitySelectorPredicate, Order, PositionFunction, RotationType,
};
use crate::command::context::command_context::CommandContext;
use crate::command::errors::command_syntax_error::CommandSyntaxError;
use crate::command::errors::error_types::CommandErrorType;
use crate::command::string_reader::StringReader;
use crate::command::suggestion::SuggestionText;
use crate::command::suggestion::suggestions::{Suggestions, SuggestionsBuilder};
use bitflags::bitflags;
use pumpkin_data::entity::EntityType;
use pumpkin_data::packet::CURRENT_MC_VERSION;
use pumpkin_data::tag::{RegistryKey, get_registry_key_tags};
use pumpkin_data::translation;
use pumpkin_util::GameMode;
use pumpkin_util::identifier::Identifier;
use pumpkin_util::math::boundingbox::BoundingBox;
use pumpkin_util::math::bounds::{DoubleBounds, FloatDegreeBounds, IntBounds};
use pumpkin_util::math::vector2::Vector2;
use pumpkin_util::math::vector3::Vector3;
use pumpkin_util::text::TextComponent;
use uuid::Uuid;

pub const INVALID_NAME_OR_UUID_ERROR_TYPE: CommandErrorType<0> = CommandErrorType::new(
    translation::java::ARGUMENT_ENTITY_INVALID,
    translation::java::ARGUMENT_ENTITY_INVALID,
);

pub const UNKNOWN_SELECTOR_TYPE_ERROR_TYPE: CommandErrorType<1> = CommandErrorType::new(
    translation::java::ARGUMENT_ENTITY_SELECTOR_UNKNOWN,
    translation::java::ARGUMENT_ENTITY_SELECTOR_UNKNOWN,
);

pub const SELECTORS_NOT_ALLOWED_ERROR_TYPE: CommandErrorType<0> = CommandErrorType::new(
    translation::java::ARGUMENT_ENTITY_SELECTOR_NOT_ALLOWED,
    translation::java::ARGUMENT_ENTITY_SELECTOR_NOT_ALLOWED,
);

pub const MISSING_SELECTOR_TYPE_ERROR_TYPE: CommandErrorType<0> = CommandErrorType::new(
    translation::java::ARGUMENT_ENTITY_SELECTOR_MISSING,
    translation::java::ARGUMENT_ENTITY_SELECTOR_MISSING,
);

pub const EXPECTED_END_OF_OPTIONS_ERROR_TYPE: CommandErrorType<0> = CommandErrorType::new(
    translation::java::ARGUMENT_ENTITY_OPTIONS_UNTERMINATED,
    translation::java::ARGUMENT_ENTITY_OPTIONS_UNTERMINATED,
);

pub const EXPECTED_OPTION_VALUE_ERROR_TYPE: CommandErrorType<1> = CommandErrorType::new(
    translation::java::ARGUMENT_ENTITY_OPTIONS_VALUELESS,
    translation::java::ARGUMENT_ENTITY_OPTIONS_VALUELESS,
);

bitflags! {
    /// A list of bit flags to set entity selector parser properties.
    /// These are supposed to be set by entity selector options.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct Flags: u32 {
        /// Whether the execution of the selector is limited to the current world (dimension).
        const WORLD_LIMITED = 1 << 0;
        /// Whether the `limit` option has been set.
        const LIMIT_SET = 1 << 1;
        /// Whether the `sort` option has been set.
        const SORT_SET = 1 << 2;
        /// Whether the `scores` option has been set.
        const SCORES_SET = 1 << 3;
        /// Whether the `advancements` option has been set.
        const ADVANCEMENTS_SET = 1 << 4;
    }
}

/// Which further values an option accepts that takes one value or several inverted ones.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum InvertableSetOptionState {
    #[default]
    None,
    Single,
    Multiple,
}

impl InvertableSetOptionState {
    pub const fn can_parse_any(self) -> bool {
        !matches!(self, Self::Single)
    }

    pub const fn can_parse_element(self, inverted: bool) -> bool {
        if inverted {
            self.can_parse_any()
        } else {
            matches!(self, Self::None)
        }
    }

    pub const fn mark_parsed_element(&mut self, inverted: bool) {
        *self = if inverted {
            Self::Multiple
        } else {
            Self::Single
        };
    }
}

/// A struct to parse an [`EntitySelector`].
///
/// * `'b` is the lifetime of the mutable reference to the [`StringReader`].
/// * `'a` is the lifetime of the [`StringReader`].
#[derive(Debug)]
pub struct EntitySelectorParser<'b, 'a> {
    pub reader: &'b mut StringReader<'a>,
    pub(crate) max_selected: i32,
    pub(crate) distance: Option<DoubleBounds>,
    pub(crate) experience_level: Option<IntBounds>,
    pub(crate) pos: Vector3<Option<f64>>,
    pub(crate) delta: Vector3<Option<f64>>,
    pub(crate) rotation: Vector2<Option<FloatDegreeBounds>>,
    predicates: Vec<EntitySelectorPredicate>,
    pub(crate) order: Order,
    player_name: Option<String>,
    entity_uuid: Option<Uuid>,
    pub(crate) entity_type: Option<&'static EntityType>,
    start_position: usize,

    allows_selector_variable: bool,
    uses_selector_variable: bool,
    includes_entities: bool,
    pub(crate) is_current_entity: bool,
    pub(crate) suggestions: EntitySelectorParserSuggestions,

    pub(crate) name_option: InvertableSetOptionState,
    pub(crate) gamemode_option: InvertableSetOptionState,
    pub(crate) team_option: InvertableSetOptionState,
    pub(crate) type_option: InvertableSetOptionState,
    pub(crate) type_tags: Vec<Identifier>,

    flags: Flags,
}

impl<'b, 'a> EntitySelectorParser<'b, 'a> {
    /// Constructs a new [`EntitySelectorParser`].
    ///
    /// # Arguments
    ///
    /// * `reader`: The [`StringReader`] to use while parsing the entity selector.
    /// * `allow_selectors`: Whether to allow selector variables (like `@s` or `@p`).
    pub fn new(reader: &'b mut StringReader<'a>, allow_selectors: bool) -> Self {
        Self {
            reader,
            max_selected: 0,
            distance: None,
            experience_level: None,
            pos: Vector3::default(),
            delta: Vector3::default(),
            rotation: Vector2::default(),
            predicates: vec![],
            order: Order::Arbitrary,
            player_name: None,
            entity_uuid: None,
            entity_type: None,
            start_position: 0,
            allows_selector_variable: allow_selectors,
            uses_selector_variable: false,
            includes_entities: false,
            is_current_entity: false,
            name_option: InvertableSetOptionState::None,
            gamemode_option: InvertableSetOptionState::None,
            team_option: InvertableSetOptionState::None,
            type_option: InvertableSetOptionState::None,
            type_tags: Vec::new(),
            flags: Flags::empty(),
            suggestions: EntitySelectorParserSuggestions::Nothing,
        }
    }

    fn selector(mut self) -> EntitySelector {
        // We finalize our predicates.
        if let Some(x) = self.rotation.x {
            self.predicates
                .push(EntitySelectorPredicate::Rotation(x, RotationType::Pitch));
        }
        if let Some(y) = self.rotation.y {
            self.predicates
                .push(EntitySelectorPredicate::Rotation(y, RotationType::Yaw));
        }
        if let Some(level) = self.experience_level {
            self.predicates
                .push(EntitySelectorPredicate::ExperienceLevel(level));
        }

        let bounding_box =
            if self.delta.x.is_none() && self.delta.y.is_none() && self.delta.z.is_none() {
                if let Some(distance) = self.distance
                    && let Some(max) = distance.max()
                {
                    Some(BoundingBox::new(
                        Vector3::new(-max, -max, -max),
                        Vector3::new(max + 1.0, max + 1.0, max + 1.0),
                    ))
                } else {
                    None
                }
            } else {
                Some(Self::create_bounding_box(Vector3::new(
                    self.delta.x.unwrap_or(0.0),
                    self.delta.y.unwrap_or(0.0),
                    self.delta.z.unwrap_or(0.0),
                )))
            };

        let position_function =
            if self.pos.x.is_none() && self.pos.y.is_none() && self.pos.z.is_none() {
                PositionFunction::Identity
            } else {
                PositionFunction::OverrideWithParser(self.pos)
            };

        EntitySelector {
            max_selected: self.max_selected,
            includes_entities: self.includes_entities,
            predicates: self.predicates,
            distance: self.distance,
            position_function,
            bounding_box,
            order: self.order,
            is_current_entity: self.is_current_entity,
            player_name: self.player_name,
            entity_uuid: self.entity_uuid,
            entity_type: self.entity_type,
            uses_selector_variable: self.uses_selector_variable,
            is_world_limited: self.flags.contains(Flags::WORLD_LIMITED),
        }
    }

    fn create_bounding_box(pos: Vector3<f64>) -> BoundingBox {
        BoundingBox::new(
            Vector3::new(pos.x.min(0.0), pos.y.min(0.0), pos.z.min(0.0)),
            Vector3::new(
                pos.x.max(0.0) + 1.0,
                pos.y.max(0.0) + 1.0,
                pos.z.max(0.0) + 1.0,
            ),
        )
    }

    /// Limits the parsed selector's reach to players.
    pub const fn limit_to_players(&mut self) {
        self.entity_type = Some(&EntityType::PLAYER);
    }

    /// Tries to parse the selector from the provided [`StringReader`].
    pub fn parse(&mut self) -> Result<(), CommandSyntaxError> {
        self.start_position = self.reader.cursor();
        self.suggestions = EntitySelectorParserSuggestions::NameOrSelector;
        if self.reader.peek() == Some('@') {
            if !self.allows_selector_variable {
                return Err(SELECTORS_NOT_ALLOWED_ERROR_TYPE.create(self.reader));
            }
            self.reader.skip();
            self.parse_selector()?;
        } else {
            self.parse_name_or_uuid()?;
        }
        Ok(())
    }

    /// Tries to parse the selector from the provided [`StringReader`], and consumes
    /// itself in the process.
    pub fn parse_and_consume(mut self) -> Result<EntitySelector, CommandSyntaxError> {
        self.parse()?;
        Ok(self.selector())
    }

    fn parse_selector(&mut self) -> Result<(), CommandSyntaxError> {
        self.uses_selector_variable = true;
        self.suggestions = EntitySelectorParserSuggestions::Selector;
        let i = self.reader.cursor();
        let Some(char) = self.reader.read() else {
            return Err(MISSING_SELECTOR_TYPE_ERROR_TYPE.create(self.reader));
        };
        let mut add_alive_predicate = false;
        match char {
            'a' => {
                self.max_selected = i32::MAX;
                self.includes_entities = false;
                self.order = Order::Arbitrary;
                self.limit_to_players();
            }
            'e' => {
                self.max_selected = i32::MAX;
                self.includes_entities = true;
                self.order = Order::Arbitrary;
                add_alive_predicate = true;
            }
            'n' => {
                self.max_selected = 1;
                self.includes_entities = true;
                self.order = Order::Nearest;
                add_alive_predicate = true;
            }
            'p' => {
                self.max_selected = 1;
                self.includes_entities = false;
                self.order = Order::Nearest;
                self.limit_to_players();
            }
            'r' => {
                self.max_selected = 1;
                self.includes_entities = false;
                self.order = Order::Random;
                self.limit_to_players();
            }
            's' => {
                self.max_selected = 1;
                self.includes_entities = true;
                self.is_current_entity = true;
            }
            _ => {
                self.reader.set_cursor(i);
                let mut selector = "@".to_string();
                selector.push(char);
                return Err(UNKNOWN_SELECTOR_TYPE_ERROR_TYPE
                    .create(self.reader, TextComponent::text(selector)));
            }
        }
        if add_alive_predicate {
            self.predicates.push(EntitySelectorPredicate::IsAlive);
        }
        self.suggestions = EntitySelectorParserSuggestions::OpenOptions;
        if self.reader.peek() == Some('[') {
            self.reader.skip();
            self.suggestions = EntitySelectorParserSuggestions::OptionsKeyOrClose;
            //
            self.parse_options()?;
        }
        Ok(())
    }

    fn parse_name_or_uuid(&mut self) -> Result<(), CommandSyntaxError> {
        if self.reader.can_read_char() {
            self.suggestions = EntitySelectorParserSuggestions::Name;
        }

        let i = self.reader.cursor();
        let string = self.reader.read_string()?;
        if let Ok(uuid) = string.parse() {
            // The string is a UUID.
            self.entity_uuid = Some(uuid);
            self.includes_entities = true;
        } else {
            // Check for a player name.
            if string.is_empty() || string.len() > 16 {
                self.reader.set_cursor(i);
                return Err(INVALID_NAME_OR_UUID_ERROR_TYPE.create(self.reader));
            }
            self.includes_entities = false;
            self.player_name = Some(string);
        }
        self.max_selected = 1;

        Ok(())
    }

    fn parse_options(&mut self) -> Result<(), CommandSyntaxError> {
        self.suggestions = EntitySelectorParserSuggestions::OptionsKey;
        self.reader.skip_whitespace();
        while self.reader.can_read_char() && self.reader.peek() != Some(']') {
            self.reader.skip_whitespace();
            let i = self.reader.cursor();
            let string = self.reader.read_string()?;
            // Try to get the option.
            let option = string.parse::<EntitySelectorOption>();
            if let Ok(option) = option {
                if !option.can_use(self) {
                    self.reader.set_cursor(i);
                    return Err(INAPPLICABLE_OPTION_ERROR_TYPE
                        .create(self.reader, TextComponent::text(string)));
                }
                // Now, we start parsing the option.
                self.reader.skip_whitespace();
                if self.reader.peek() != Some('=') {
                    self.reader.set_cursor(i);
                    return Err(EXPECTED_OPTION_VALUE_ERROR_TYPE
                        .create(self.reader, TextComponent::text(string)));
                }
                self.reader.skip();
                self.reader.skip_whitespace();
                self.suggestions = EntitySelectorParserSuggestions::Nothing;
                option.modify_parser(self)?;
                self.reader.skip_whitespace();
                self.suggestions = EntitySelectorParserSuggestions::OptionsNextOrClose;
                if let Some(peeked) = self.reader.peek() {
                    if peeked != ',' {
                        if peeked != ']' {
                            return Err(EXPECTED_END_OF_OPTIONS_ERROR_TYPE.create(self.reader));
                        }
                        break;
                    }
                    self.reader.skip();
                    self.suggestions = EntitySelectorParserSuggestions::OptionsKey;
                }
            } else {
                self.reader.set_cursor(i);
                return Err(
                    UNKNOWN_OPTION_ERROR_TYPE.create(self.reader, TextComponent::text(string))
                );
            }
        }
        if self.reader.can_read_char() {
            self.reader.skip();
            self.suggestions = EntitySelectorParserSuggestions::Nothing;
            Ok(())
        } else {
            Err(EXPECTED_END_OF_OPTIONS_ERROR_TYPE.create(self.reader))
        }
    }

    /// Adds a single predicate to this parser.
    pub fn add_predicate(&mut self, predicate: EntitySelectorPredicate) {
        self.predicates.push(predicate);
    }

    /// Returns whether this parser's current cursor state tells that the
    /// currently-parsed entity selector option is inverted.
    ///
    /// This method also skips whitespace when required.
    pub fn consume_inverted_start(&mut self) -> bool {
        self.reader.skip_whitespace();
        if self.reader.peek() == Some('!') {
            self.reader.skip();
            self.reader.skip_whitespace();
            true
        } else {
            false
        }
    }

    /// Returns whether this parser's current cursor state tells that the
    /// currently-parsed entity selector option is a tag.
    ///
    /// This method also skips whitespace when required.
    pub fn consume_tag_start(&mut self) -> bool {
        self.reader.skip_whitespace();
        if self.reader.peek() == Some('#') {
            self.reader.skip();
            self.reader.skip_whitespace();
            true
        } else {
            false
        }
    }

    /// Sets a flag of this parser for options.
    pub fn set_flag(&mut self, flag: Flags, value: bool) {
        self.flags.set(flag, value);
    }

    /// Returns whether a flag is set for this parser for options.
    #[must_use]
    pub const fn has_flag(&self, flag: Flags) -> bool {
        self.flags.contains(flag)
    }

    /// Sets this parse to not include non-player entities.
    pub const fn set_includes_entities(&mut self, value: bool) {
        self.includes_entities = value;
    }

    /// Fills the given builder with suggestions.
    pub fn fill_suggestions(
        &self,
        builder: &SuggestionsBuilder,
        names: impl FnOnce(SuggestionsBuilder) -> SuggestionsBuilder,
    ) -> Suggestions {
        self.suggestions
            .fill_suggestions(builder.create_offset(self.reader.cursor()), names, self)
    }
}

#[derive(Copy, Clone, Default, Debug)]
pub(crate) enum EntitySelectorParserSuggestions {
    #[default]
    Nothing,

    Selector,
    OpenOptions,
    OptionsKeyOrClose,
    Name,
    OptionsKey,
    OptionsNextOrClose,
    NameOrSelector,
    Sort,
    Gamemode,
    Type,
}

impl EntitySelectorParserSuggestions {
    pub fn fill_suggestions(
        self,
        mut builder: SuggestionsBuilder,
        names: impl FnOnce(SuggestionsBuilder) -> SuggestionsBuilder,
        parser: &EntitySelectorParser,
    ) -> Suggestions {
        match self {
            Self::Nothing => {}
            Self::Selector => {
                let mut sub = builder.create_offset(builder.start.saturating_sub(1));
                sub = Self::fill_selector_suggestions(sub);
                builder = builder.append(sub);
            }
            Self::OpenOptions => {
                builder = builder.suggest("[");
            }
            Self::OptionsKeyOrClose => {
                builder = builder.suggest("]");
                builder = EntitySelectorOption::suggest_names(parser, builder);
            }
            Self::Name => {
                let mut sub = builder.create_offset(parser.start_position);
                sub = names(sub);
                builder = builder.append(sub);
            }
            Self::OptionsKey => builder = EntitySelectorOption::suggest_names(parser, builder),
            Self::OptionsNextOrClose => {
                builder = builder.suggest(",");
                builder = builder.suggest("]");
            }
            Self::NameOrSelector => {
                builder = names(builder);
                if parser.allows_selector_variable {
                    builder = Self::fill_selector_suggestions(builder);
                }
            }
            Self::Sort => {
                builder =
                    builder.filter_and_suggest(&["nearest", "furthest", "random", "arbitrary"]);
            }
            Self::Gamemode => {
                let mut prefix = builder.remaining_lowercase();
                let mut add_normal = parser.gamemode_option.can_parse_element(false);
                let mut add_inverted = parser.gamemode_option.can_parse_element(true);

                if !prefix.is_empty() {
                    // ! is an ASCII character, so this is fine.
                    if prefix.as_bytes()[0] == b'!' {
                        add_normal = false;
                        prefix = &prefix[1..];
                    } else {
                        add_inverted = false;
                    }
                }

                let mut suggestions: Vec<SuggestionText> =
                    Vec::with_capacity(GameMode::VALUES.len() * 2);
                for gamemode in GameMode::VALUES {
                    if gamemode.name().starts_with(prefix) {
                        if add_inverted {
                            suggestions.push(format!("!{}", gamemode.name()).into());
                        }
                        if add_normal {
                            suggestions.push(gamemode.name().into());
                        }
                    }
                }
                for suggestion in suggestions {
                    builder = builder.suggest(suggestion);
                }
            }
            Self::Type => {
                let types = || EntityType::ALL.iter().map(|entity| entity.resource_name);
                if parser.type_option.can_parse_element(true) {
                    builder = builder.filter_and_suggest_resources("!", types());
                }
                if parser.type_option.can_parse_element(false) {
                    builder = builder.filter_and_suggest_resources("", types());
                }
                if parser.type_option.can_parse_any() {
                    let mut tags: Vec<&str> =
                        get_registry_key_tags(CURRENT_MC_VERSION, RegistryKey::EntityType)
                            .into_iter()
                            .flat_map(|tags| tags.keys().copied())
                            .filter(|tag| {
                                Identifier::parse(tag)
                                    .is_ok_and(|tag| !parser.type_tags.contains(&tag))
                            })
                            .collect();
                    tags.sort_unstable();
                    for prefix in ["#", "!#"] {
                        builder =
                            builder.filter_and_suggest_resources(prefix, tags.iter().copied());
                    }
                }
            }
        }

        builder.build()
    }

    fn fill_selector_suggestions(mut builder: SuggestionsBuilder) -> SuggestionsBuilder {
        builder = builder.suggest_with_tooltip(
            "@p",
            TextComponent::translate_cross(
                translation::java::ARGUMENT_ENTITY_SELECTOR_NEARESTPLAYER,
                translation::java::ARGUMENT_ENTITY_SELECTOR_NEARESTPLAYER,
                [],
            ),
        );
        builder = builder.suggest_with_tooltip(
            "@a",
            TextComponent::translate_cross(
                translation::java::ARGUMENT_ENTITY_SELECTOR_ALLPLAYERS,
                translation::java::ARGUMENT_ENTITY_SELECTOR_ALLPLAYERS,
                [],
            ),
        );
        builder = builder.suggest_with_tooltip(
            "@r",
            TextComponent::translate_cross(
                translation::java::ARGUMENT_ENTITY_SELECTOR_RANDOMPLAYER,
                translation::java::ARGUMENT_ENTITY_SELECTOR_RANDOMPLAYER,
                [],
            ),
        );
        builder = builder.suggest_with_tooltip(
            "@s",
            TextComponent::translate_cross(
                translation::java::ARGUMENT_ENTITY_SELECTOR_SELF,
                translation::java::ARGUMENT_ENTITY_SELECTOR_SELF,
                [],
            ),
        );
        builder = builder.suggest_with_tooltip(
            "@e",
            TextComponent::translate_cross(
                translation::java::ARGUMENT_ENTITY_SELECTOR_ALLENTITIES,
                translation::java::ARGUMENT_ENTITY_SELECTOR_ALLENTITIES,
                [],
            ),
        );
        builder = builder.suggest_with_tooltip(
            "@n",
            TextComponent::translate_cross(
                translation::java::ARGUMENT_ENTITY_SELECTOR_NEARESTENTITY,
                translation::java::ARGUMENT_ENTITY_SELECTOR_NEARESTENTITY,
                [],
            ),
        );
        builder
    }

    pub fn list_suggestions(
        context: &CommandContext<'_>,
        suggestions_builder: &SuggestionsBuilder,
    ) -> Suggestions {
        let mut reader = StringReader::new(suggestions_builder.input.clone());
        reader.set_cursor(suggestions_builder.start);
        let mut parser = EntitySelectorParser::new(
            &mut reader,
            context.source.has_permission(ENTITY_SELECTOR_PERMISSION),
        );

        let _ = parser.parse();

        parser.fill_suggestions(suggestions_builder, |mut suggestions| {
            for player in context.server().get_all_players() {
                suggestions = suggestions.filter_and_suggest_one(player.gameprofile.name.clone());
            }
            // ONLY FOR EntityArgumentType: This is server-side, so no other entity will show up.
            suggestions
        })
    }
}

#[cfg(test)]
mod tests {
    use super::EntitySelectorParser;
    use crate::command::argument_types::entity_selector::{EntitySelectorPredicate, RotationType};
    use crate::command::string_reader::StringReader;

    fn parse(selector: &str) -> bool {
        let mut reader = StringReader::new(selector);
        EntitySelectorParser::new(&mut reader, true)
            .parse_and_consume()
            .is_ok()
    }

    #[test]
    fn parse_entity_type_with_namespace() {
        assert!(parse("@e[type=iron_golem]"));
        assert!(parse("@e[type=minecraft:iron_golem]"));
        assert!(parse("@e[type=!minecraft:iron_golem]"));
        assert!(!parse("@e[type=pumpkin:iron_golem]"));
        assert!(!parse("@e[type=minecraft:not_an_entity]"));
    }

    #[test]
    fn options_that_can_be_inverted_repeat_only_when_inverted() {
        for (option, value, other) in [
            ("name", "Steve", "\"Alex Smith\""),
            ("gamemode", "creative", "survival"),
            ("team", "red", "blue"),
            ("type", "cow", "pig"),
        ] {
            assert!(parse(&format!("@e[{option}={value}]")));
            assert!(parse(&format!("@e[{option}=!{value},{option}=!{other}]")));
            assert!(!parse(&format!("@e[{option}={value},{option}={other}]")));
            assert!(!parse(&format!("@e[{option}={value},{option}=!{other}]")));
            assert!(!parse(&format!("@e[{option}=!{value},{option}={other}]")));
        }
    }

    #[test]
    fn entity_type_tags() {
        assert!(parse("@e[type=#minecraft:skeletons]"));
        assert!(parse("@e[type=#skeletons,type=!#raiders,type=!cow]"));
        assert!(!parse("@e[type=#skeletons,type=!#minecraft:skeletons]"));
        assert!(!parse("@e[type=#skeletons,type=cow]"));
        assert!(!parse("@e[type=cow,type=#skeletons]"));
    }

    #[test]
    fn negative_ranges_are_rejected() {
        assert!(parse("@e[distance=..5]"));
        assert!(!parse("@e[distance=-1..5]"));
        assert!(parse("@a[level=3..]"));
        assert!(!parse("@a[level=-1..5]"));
    }

    #[test]
    fn nested_advancement_criteria() {
        assert!(parse("@a[advancements={story/root=true}]"));
        assert!(parse(
            "@a[advancements={minecraft:story/enter_the_nether={entered_nether=true, other=false},story/root=false}]"
        ));
        assert!(!parse("@a[advancements={story/root}]"));
    }

    #[test]
    fn nbt_option_takes_a_compound() {
        assert!(parse("@e[nbt={OnGround:1b}]"));
        assert!(!parse("@e[nbt=[1,2]]"));
    }

    #[test]
    fn player_options_select_players_only() {
        let includes_entities = |selector: &str| {
            EntitySelectorParser::new(&mut StringReader::new(selector), true)
                .parse_and_consume()
                .unwrap()
                .includes_entities
        };
        assert!(!includes_entities("@e[type=player]"));
        assert!(includes_entities("@e[type=!player]"));
        assert!(!includes_entities("@e[advancements={story/root=true}]"));
        assert!(includes_entities("@e[advancements={}]"));
    }

    #[test]
    fn rotation_options_read_their_own_axis() {
        let selector = EntitySelectorParser::new(
            &mut StringReader::new("@e[x_rotation=1,y_rotation=2]"),
            true,
        )
        .parse_and_consume()
        .unwrap();
        let min = |wanted: fn(&RotationType) -> bool| {
            selector
                .predicates
                .iter()
                .find_map(|predicate| match predicate {
                    EntitySelectorPredicate::Rotation(bounds, axis) if wanted(axis) => bounds.min(),
                    _ => None,
                })
        };
        assert_eq!(min(|axis| matches!(axis, RotationType::Pitch)), Some(1.0));
        assert_eq!(min(|axis| matches!(axis, RotationType::Yaw)), Some(2.0));
    }

    #[test]
    fn parse_predicate_option() {
        assert!(parse("@e[predicate=minecraft:tool/can_shear]"));
        assert!(parse("@e[predicate=!minecraft:tool/can_shear]"));
    }
}
