use puffkin_core::command::argument_builder::{ArgumentBuilder, argument, command, literal};
use puffkin_core::command::argument_types::entity::EntityArgumentType;
use puffkin_core::command::argument_types::registry_id::RegistryIdArgumentType;
use puffkin_core::command::argument_types::resource_or_tag::ERROR_UNKNOWN_RESOURCE;
use puffkin_core::command::context::command_context::CommandContext;
use puffkin_core::command::errors::command_syntax_error::CommandSyntaxError;
use puffkin_core::command::node::dispatcher::CommandDispatcher;
use puffkin_core::command::node::{CommandExecutor, CommandExecutorResult};
use puffkin_core::command::suggestion::provider::{SuggestionProvider, SuggestionProviderResult};
use puffkin_core::command::suggestion::suggestions::SuggestionsBuilder;
use puffkin_core::entity::EntityBase;
use puffkin_data::translation;
use puffkin_protocol::codec::recipe::DynamicRecipe;
use puffkin_protocol::codec::var_int::VarInt;
use puffkin_protocol::java::client::play::{
    CRecipeBookAdd, CRecipeBookGive, CRecipeBookRemove, added_display_ids, displayed_recipes,
};
use puffkin_util::PermissionLvl;
use puffkin_util::identifier::Identifier;
use puffkin_util::permission::{Permission, PermissionDefault, PermissionRegistry};
use puffkin_util::text::TextComponent;

const DESCRIPTION: &str = "Gives or takes player recipes.";
const PERMISSION: &str = "minecraft:command.recipe";

fn recipe_not_found(recipe: &str) -> CommandSyntaxError {
    ERROR_UNKNOWN_RESOURCE.create_without_context(
        TextComponent::text(recipe.to_string()),
        TextComponent::text("minecraft:recipe"),
    )
}

fn get_recipe_id(recipe: &DynamicRecipe) -> String {
    recipe.recipe_id().map_or_else(
        || match recipe {
            DynamicRecipe::Crafting(
                puffkin_protocol::codec::recipe::OwnedCraftingRecipe::Shaped { result, .. }
                | puffkin_protocol::codec::recipe::OwnedCraftingRecipe::Shapeless { result, .. },
            ) => result.item_id.clone(),
            _ => String::new(),
        },
        str::to_string,
    )
}

/// Whether a player means this recipe with `name`, which can leave out the namespace `minecraft`.
fn is_named(recipe: &DynamicRecipe, name: &str) -> bool {
    let id = get_recipe_id(recipe);
    id == name || id.strip_prefix("minecraft:").unwrap_or(&id) == name
}

struct RecipeSuggestionProvider;

impl SuggestionProvider for RecipeSuggestionProvider {
    fn suggest(
        &self,
        context: &CommandContext,
        mut builder: SuggestionsBuilder,
    ) -> SuggestionProviderResult {
        if let Some(server) = &context.source.server {
            let recipes = server.recipe_manager.get_dynamic_recipes_internal();
            for recipe in recipes {
                let id = get_recipe_id(&recipe);
                builder = builder.suggest(id);
            }
        }
        builder.build()
    }
}

struct RecipeGiveExecutor {
    all: bool,
}

impl CommandExecutor for RecipeGiveExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let targets = EntityArgumentType::get_players(context, "targets")?;
        let recipe_str = if self.all {
            "*".to_string()
        } else {
            context.get_argument::<Identifier>("recipe")?.to_string()
        };

        let server = context
            .source
            .server
            .as_ref()
            .ok_or_else(|| recipe_not_found(&recipe_str))?;

        let all_recipes = server.recipe_manager.get_dynamic_recipes_internal();

        let is_all = recipe_str == "*";
        let recipe_count = if is_all {
            displayed_recipes(&all_recipes).count()
        } else {
            all_recipes
                .iter()
                .filter(|recipe| is_named(recipe, &recipe_str))
                .count()
        };

        if !is_all && recipe_count == 0 {
            return Err(recipe_not_found(&recipe_str));
        }

        let display_ids = added_display_ids(&all_recipes, |recipe| is_named(recipe, &recipe_str));
        for player in &targets {
            if is_all {
                player.try_send_client_packet(&CRecipeBookAdd::new(false, &all_recipes));
            } else if !display_ids.is_empty() {
                player.try_send_client_packet(&CRecipeBookGive::new(&all_recipes, &display_ids));
            }
        }

        let recipe_count_str = recipe_count.to_string();
        if targets.len() == 1 {
            let msg = TextComponent::translate_cross(
                translation::java::COMMANDS_RECIPE_GIVE_SUCCESS_SINGLE,
                translation::java::COMMANDS_RECIPE_GIVE_SUCCESS_SINGLE,
                [
                    TextComponent::text(recipe_count_str),
                    targets[0].get_display_name(),
                ],
            );
            context.source.send_feedback(msg, true);
        } else {
            let msg = TextComponent::translate_cross(
                translation::java::COMMANDS_RECIPE_GIVE_SUCCESS_MULTIPLE,
                translation::java::COMMANDS_RECIPE_GIVE_SUCCESS_MULTIPLE,
                [
                    TextComponent::text(recipe_count_str),
                    TextComponent::text(targets.len().to_string()),
                ],
            );
            context.source.send_feedback(msg, true);
        }

        Ok((targets.len() * recipe_count) as i32)
    }
}

struct RecipeTakeExecutor {
    all: bool,
}

impl CommandExecutor for RecipeTakeExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let targets = EntityArgumentType::get_players(context, "targets")?;
        let recipe_str = if self.all {
            "*".to_string()
        } else {
            context.get_argument::<Identifier>("recipe")?.to_string()
        };

        let server = context
            .source
            .server
            .as_ref()
            .ok_or_else(|| recipe_not_found(&recipe_str))?;

        let all_recipes = server.recipe_manager.get_dynamic_recipes_internal();

        let is_all = recipe_str == "*";

        let recipe_ids_to_remove: Vec<VarInt> = if is_all {
            (0..displayed_recipes(&all_recipes).count())
                .map(|id| VarInt(id as i32))
                .collect()
        } else {
            added_display_ids(&all_recipes, |recipe| is_named(recipe, &recipe_str))
        };

        if recipe_ids_to_remove.is_empty() {
            return Err(recipe_not_found(&recipe_str));
        }

        let taken_count = recipe_ids_to_remove.len();

        let packet = CRecipeBookRemove::new(&recipe_ids_to_remove);
        for player in &targets {
            player.try_send_client_packet(&packet);
        }

        let taken_count_str = taken_count.to_string();
        if targets.len() == 1 {
            let msg = TextComponent::translate_cross(
                translation::java::COMMANDS_RECIPE_TAKE_SUCCESS_SINGLE,
                translation::java::COMMANDS_RECIPE_TAKE_SUCCESS_SINGLE,
                [
                    TextComponent::text(taken_count_str),
                    targets[0].get_display_name(),
                ],
            );
            context.source.send_feedback(msg, true);
        } else {
            let msg = TextComponent::translate_cross(
                translation::java::COMMANDS_RECIPE_TAKE_SUCCESS_MULTIPLE,
                translation::java::COMMANDS_RECIPE_TAKE_SUCCESS_MULTIPLE,
                [
                    TextComponent::text(taken_count_str),
                    TextComponent::text(targets.len().to_string()),
                ],
            );
            context.source.send_feedback(msg, true);
        }

        Ok((targets.len() * taken_count) as i32)
    }
}

pub fn register(dispatcher: &mut CommandDispatcher, registry: &PermissionRegistry) {
    registry.register_permission_or_panic(Permission::new(
        PERMISSION,
        DESCRIPTION,
        PermissionDefault::Op(PermissionLvl::Two),
    ));

    let builder = command("recipe", DESCRIPTION)
        .requires(PERMISSION)
        .then(
            literal("give").then(
                argument("targets", EntityArgumentType::Players)
                    .then(literal("*").executes(RecipeGiveExecutor { all: true }))
                    .then(
                        argument(
                            "recipe",
                            RegistryIdArgumentType::resource_key(Identifier::vanilla_static(
                                "recipe",
                            )),
                        )
                        .suggests(RecipeSuggestionProvider)
                        .executes(RecipeGiveExecutor { all: false }),
                    ),
            ),
        )
        .then(
            literal("take").then(
                argument("targets", EntityArgumentType::Players)
                    .then(literal("*").executes(RecipeTakeExecutor { all: true }))
                    .then(
                        argument(
                            "recipe",
                            RegistryIdArgumentType::resource_key(Identifier::vanilla_static(
                                "recipe",
                            )),
                        )
                        .suggests(RecipeSuggestionProvider)
                        .executes(RecipeTakeExecutor { all: false }),
                    ),
            ),
        );

    dispatcher.register(builder);
}
