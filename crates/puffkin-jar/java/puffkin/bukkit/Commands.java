package puffkin.bukkit;

import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import java.util.logging.Level;
import org.bukkit.command.CommandException;
import org.bukkit.command.CommandSender;
import org.bukkit.command.PluginCommand;
import org.bukkit.plugin.java.JavaPlugin;
import wit.command.Arg;
import wit.command.ArgumentType;
import wit.command.Command;
import wit.command.CommandNode;
import wit.command.ConsumedArgs;
import wit.command.CommandSuggestions;
import wit.command.StringType;
import wit.command.SuggestionRequest;
import wit.context.Context;
import wit.permission.Permission;
import wit.permission.PermissionChild;
import wit.permission.PermissionDefault;

/** The commands in the plugin.yml. */
public final class Commands {
    private static final String REST = "args";

    /** A command by one of its names; the server knows it by its place. */
    private record Label(PluginCommand command, String label) {}

    private static final List<PluginCommand> COMMANDS = new ArrayList<>();
    private static final List<Label> LABELS = new ArrayList<>();

    private Commands() {}

    public static void add(JavaPlugin plugin) {
        for (Description.Command described : Description.INSTANCE.commands) {
            PluginCommand command = PluginCommand.make(described.name, plugin);
            if (described.description != null) {
                command.setDescription(described.description);
            }
            if (described.usage != null) {
                command.setUsage(described.usage);
            }
            command.setAliases(described.aliases);
            COMMANDS.add(command);
        }
    }

    public static PluginCommand find(String name) {
        String wanted = name.toLowerCase(Locale.ENGLISH);
        for (PluginCommand command : COMMANDS) {
            if (command.getName().equals(wanted)) {
                return command;
            }
        }
        return null;
    }

    public static void register() {
        if (COMMANDS.isEmpty()) {
            return;
        }
        String plugin = Description.INSTANCE.name;
        Permission permission = new Permission();
        permission.node = plugin + ":command";
        permission.description = "The commands of " + plugin;
        permission.default_ = new PermissionDefault();
        permission.default_.tag = PermissionDefault.ALLOW;
        permission.children = new PermissionChild[0];
        Context.registerPermission(RunningServer.context, permission);
        for (PluginCommand command : COMMANDS) {
            List<String> names = new ArrayList<>(command.getAliases());
            names.add(0, command.getName());
            for (String name : names) {
                String label = name.toLowerCase(Locale.ENGLISH);
                register(command, label, permission.node);
                register(command, plugin.toLowerCase(Locale.ENGLISH) + ":" + label,
                    permission.node);
            }
        }
    }

    private static void register(PluginCommand command, String label, String permission) {
        int place = LABELS.size();
        LABELS.add(new Label(command, label));
        ArgumentType type = new ArgumentType();
        type.tag = ArgumentType.STRING;
        type.string = StringType.greedy();
        int rest = CommandNode.argument(REST, type);
        CommandNode.executeWithHandlerId(rest, place);
        CommandNode.suggestWithHandlerId(rest, place);
        int root = Command.constructor(new String[] {label}, command.getDescription());
        Command.executeWithHandlerId(root, place);
        Command.then(root, rest);
        Context.registerCommand(RunningServer.context, root, permission);
    }

    public static int run(int place, int sender, int args) {
        Label label = LABELS.get(place);
        CommandSender from = sender(sender);
        String line = "";
        Arg rest = ConsumedArgs.getValue(args, REST);
        if (rest.tag == Arg.SIMPLE) {
            line = rest.simple;
        } else if (rest.tag == Arg.MSG) {
            line = rest.msg;
        }
        try {
            return label.command.execute(from, label.label, split(line)) ? 1 : 0;
        } catch (CommandException thrown) {
            from.sendMessage(
                "\u00A7cAn internal error occurred while attempting to perform this command");
            Log.write(Level.SEVERE, null, thrown.getMessage(), thrown.getCause());
            return 0;
        }
    }

    public static CommandSuggestions suggest(int place, int sender, SuggestionRequest request) {
        Label label = LABELS.get(place);
        return Completions.complete(
            label.command, label.label, sender(sender), request.remaining, request.start);
    }

    private static CommandSender sender(int sender) {
        int player = wit.command.CommandSender.asPlayer(sender);
        return player != 0 ? OnlinePlayer.of(player) : Console.INSTANCE;
    }

    /** The words between spaces, of which there can be several. */
    private static String[] split(String line) {
        List<String> words = new ArrayList<>();
        int start = 0;
        for (int i = 0; i <= line.length(); i++) {
            if (i == line.length() || line.charAt(i) == ' ') {
                if (i > start) {
                    words.add(line.substring(start, i));
                }
                start = i + 1;
            }
        }
        return words.toArray(new String[0]);
    }
}
