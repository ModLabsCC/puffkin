use puffkin_data::translation;
use puffkin_util::PermissionLvl;
use puffkin_util::permission::{Permission, PermissionDefault, PermissionRegistry};
use puffkin_util::text::TextComponent;
use puffkin_util::text::hover::HoverEvent;

use puffkin_core::command::argument_builder::{ArgumentBuilder, argument, command};
use puffkin_core::command::argument_types::core::integer::IntegerArgumentType;
use puffkin_core::command::argument_types::entity::EntityArgumentType;
use puffkin_core::command::argument_types::item::ItemStackArgumentType;
use puffkin_core::command::context::command_context::CommandContext;
use puffkin_core::command::errors::error_types::CommandErrorType;
use puffkin_core::command::node::dispatcher::CommandDispatcher;
use puffkin_core::command::node::{CommandExecutor, CommandExecutorResult};
use puffkin_core::entity::EntityBase;

const DESCRIPTION: &str = "Give items to player(s).";
const PERMISSION: &str = "minecraft:command.give";

const ERROR_TOO_MANY_ITEMS: CommandErrorType<2> = CommandErrorType::new(
    translation::java::COMMANDS_GIVE_FAILED_TOOMANYITEMS,
    translation::java::COMMANDS_GIVE_FAILED_TOOMANYITEMS,
);

/// `GiveCommand.MAX_ALLOWED_ITEMSTACKS`
const MAX_ALLOWED_ITEMSTACKS: i32 = 100;

struct GiveExecutor {
    has_count: bool,
}

impl CommandExecutor for GiveExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let targets = EntityArgumentType::get_players(context, "targets")?;
        let parsed_stack = ItemStackArgumentType::get(context, "item")?;

        let item_count = if self.has_count {
            IntegerArgumentType::get(context, "count")?
        } else {
            1
        };

        let max_stack = i32::from(parsed_stack.get_max_stack_size());
        let max_count = max_stack * MAX_ALLOWED_ITEMSTACKS;
        let item_name = TextComponent::text("[")
            .add_child(parsed_stack.translated_name())
            .add_child(TextComponent::text("]"))
            .hover_event(HoverEvent::ShowItem {
                id: parsed_stack.item.registry_key.to_string().into(),
                count: Some(1),
                components: None,
            });
        if item_count > max_count {
            return Err(ERROR_TOO_MANY_ITEMS.create_without_context_args_slice(&[
                TextComponent::text(max_count.to_string()),
                item_name,
            ]));
        }

        for target in &targets {
            let mut remaining = item_count;

            while remaining > 0 {
                let take = remaining.min(max_stack);
                let mut stack = parsed_stack.clone();
                stack.item_count = take as u8;
                target.inventory().insert_stack_anywhere(&mut stack);
                if stack.is_empty() {
                    // The throw of the item that shows the pickup and the pitch of its sound.
                    target.get_entity().random.skip(6);
                } else {
                    target.drop_item(stack);
                }
                remaining -= take;
            }
        }

        let msg = if targets.len() == 1 {
            TextComponent::translate_cross(
                puffkin_data::translation::java::COMMANDS_GIVE_SUCCESS_SINGLE,
                puffkin_data::translation::bedrock::COMMANDS_GIVE_SUCCESS,
                [
                    TextComponent::text(item_count.to_string()),
                    item_name,
                    targets[0].as_ref().get_display_name(),
                ],
            )
        } else {
            TextComponent::translate_cross(
                puffkin_data::translation::java::COMMANDS_GIVE_SUCCESS_MULTIPLE,
                puffkin_data::translation::bedrock::COMMANDS_GIVE_SUCCESS,
                [
                    TextComponent::text(item_count.to_string()),
                    item_name,
                    TextComponent::text(targets.len().to_string()),
                ],
            )
        };
        context.source.send_feedback(msg, true);

        Ok(targets.len() as i32)
    }
}

pub fn register(dispatcher: &mut CommandDispatcher, registry: &PermissionRegistry) {
    registry.register_permission_or_panic(Permission::new(
        PERMISSION,
        DESCRIPTION,
        PermissionDefault::Op(PermissionLvl::Two),
    ));

    dispatcher.register(
        command("give", DESCRIPTION).requires(PERMISSION).then(
            argument("targets", EntityArgumentType::Players).then(
                argument("item", ItemStackArgumentType)
                    .executes(GiveExecutor { has_count: false })
                    .then(
                        argument("count", IntegerArgumentType::with_min(1))
                            .executes(GiveExecutor { has_count: true }),
                    ),
            ),
        ),
    );
}
