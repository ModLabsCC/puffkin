package org.bukkit.command;

import java.util.List;
import org.bukkit.plugin.Plugin;

public final class PluginCommand extends Command implements PluginIdentifiableCommand {
    private final Plugin plugin;
    private CommandExecutor executor;
    private TabCompleter completer;

    PluginCommand(String name, Plugin plugin) {
        super(name);
        this.plugin = plugin;
        this.executor = plugin;
        this.usageMessage = "";
    }

    /** For the server, as only it makes these. */
    public static PluginCommand make(String name, Plugin plugin) {
        return new PluginCommand(name, plugin);
    }

    public boolean execute(CommandSender sender, String label, String[] args) {
        if (!plugin.isEnabled()) {
            throw new CommandException("Cannot execute command '" + label + "' in plugin "
                + plugin.getName() + " - plugin is disabled.");
        }
        if (!testPermission(sender)) {
            return true;
        }
        boolean success;
        try {
            success = executor.onCommand(sender, this, label, args);
        } catch (Throwable thrown) {
            throw new CommandException("Unhandled exception executing command '" + label
                + "' in plugin " + plugin.getDescription().getFullName(), thrown);
        }
        if (!success && !usageMessage.isEmpty()) {
            String usage = usageMessage.replace("<command>", label);
            for (int start = 0; start < usage.length();) {
                int end = usage.indexOf('\n', start);
                end = end < 0 ? usage.length() : end;
                sender.sendMessage(usage.substring(start, end));
                start = end + 1;
            }
        }
        return success;
    }

    public List<String> tabComplete(CommandSender sender, String alias, String[] args) {
        if (sender == null || alias == null || args == null) {
            throw new IllegalArgumentException(
                sender == null ? "Sender cannot be null" : alias == null ? "Alias cannot be null"
                    : "Arguments cannot be null");
        }
        List<String> found = null;
        try {
            if (completer != null) {
                found = completer.onTabComplete(sender, this, alias, args);
            }
            if (found == null && executor instanceof TabCompleter other) {
                found = other.onTabComplete(sender, this, alias, args);
            }
        } catch (Throwable thrown) {
            StringBuilder message = new StringBuilder("Unhandled exception during tab completion "
                + "for command '/").append(alias).append(' ');
            for (String arg : args) {
                message.append(arg).append(' ');
            }
            message.deleteCharAt(message.length() - 1).append("' in plugin ")
                .append(plugin.getDescription().getFullName());
            throw new CommandException(message.toString(), thrown);
        }
        return found == null ? super.tabComplete(sender, alias, args) : found;
    }

    public void setExecutor(CommandExecutor executor) {
        this.executor = executor == null ? plugin : executor;
    }

    public CommandExecutor getExecutor() {
        return executor;
    }

    public void setTabCompleter(TabCompleter completer) {
        this.completer = completer;
    }

    public TabCompleter getTabCompleter() {
        return completer;
    }

    public Plugin getPlugin() {
        return plugin;
    }

    public String toString() {
        return super.toString().substring(0, super.toString().length() - 1) + ", "
            + plugin.getDescription().getFullName() + ')';
    }
}
