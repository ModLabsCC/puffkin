package puffkin;

import java.util.logging.Level;
import org.bukkit.plugin.java.JavaPlugin;
import puffkin.bukkit.Commands;
import puffkin.bukkit.Description;
import puffkin.bukkit.Events;
import puffkin.bukkit.Log;
import puffkin.bukkit.RunningServer;
import puffkin.bukkit.Tasks;
import wit.command.CommandError;
import wit.command.CommandSuggestion;
import wit.command.CommandSuggestions;
import wit.command.SuggestionRequest;
import wit.metadata.PluginMetadata;
import wit.of.IntCommandError;

/** The functions the server calls. */
public final class Entry {
    private Entry() {}

    public static void initPlugin() {}

    public static PluginMetadata getMetadata() {
        Description description = Description.INSTANCE;
        PluginMetadata metadata = new PluginMetadata();
        metadata.name = description.name;
        metadata.version = description.version;
        metadata.authors = description.authors.toArray(new String[0]);
        metadata.description = description.about == null ? "" : description.about;
        metadata.dependencies = new String[0];
        metadata.permissions = new String[0];
        return metadata;
    }

    /** Null when it worked. */
    public static String onLoad(int context) {
        RunningServer.context = Scope.keep(context);
        try {
            JavaPlugin plugin = PluginCode.create();
            Commands.add(plugin);
            String name = plugin.getDescription().getFullName();
            plugin.getLogger().info("Loading server plugin " + name);
            plugin.onLoad();
            plugin.getLogger().info("Enabling " + name);
            JavaPlugin.enable(plugin, true);
            Commands.register();
            return null;
        } catch (Throwable thrown) {
            Log.write(Level.SEVERE, null, "Error occurred while enabling "
                + Description.INSTANCE.name + " v" + Description.INSTANCE.version, thrown);
            return thrown.toString();
        }
    }

    public static String onUnload(int context) {
        if (RunningServer.plugin != null) {
            Events.INSTANCE.disablePlugin(RunningServer.plugin);
        }
        return null;
    }

    public static void handleEvent(int id, int server, int event) {
        Scope.current().server = server;
        try {
            Events.INSTANCE.handle(id, event);
        } catch (Throwable thrown) {
            Log.write(Level.SEVERE, null, "An event did not reach the plugin", thrown);
        }
    }

    public static void handleTask(int id, int server) {
        Scope.current().server = server;
        Tasks.INSTANCE.beat(id);
    }

    public static CommandSuggestions handleCommandSuggestion(
        int id, int sender, int server, SuggestionRequest request) {
        Scope.current().server = server;
        try {
            return Commands.suggest(id, sender, request);
        } catch (Throwable thrown) {
            Log.write(Level.SEVERE, null, "A completion did not reach the plugin", thrown);
            CommandSuggestions none = new CommandSuggestions();
            none.start = request.start;
            none.values = new CommandSuggestion[0];
            return none;
        }
    }

    public static IntCommandError handleCommand(int id, int sender, int server, int args) {
        Scope.current().server = server;
        IntCommandError result = new IntCommandError();
        try {
            result.ok = Commands.run(id, sender, args);
        } catch (Throwable thrown) {
            Log.write(Level.SEVERE, null, "A command did not reach the plugin", thrown);
            result.tag = IntCommandError.ERR;
            result.err = new CommandError();
            result.err.tag = CommandError.INVALIDREQUIREMENT;
        }
        return result;
    }
}
