package puffkin.bukkit;

import java.util.ArrayList;
import java.util.List;
import java.util.logging.Level;
import org.bukkit.command.CommandException;
import org.bukkit.command.CommandSender;
import org.bukkit.command.PluginCommand;
import org.bukkit.entity.Player;
import wit.command.CommandSuggestion;
import wit.command.CommandSuggestions;

/** What the client offers while a command is typed. */
public final class Completions {
    private Completions() {}

    /** The names of players that start with a text, which is what a command has by default. */
    public static List<String> players(CommandSender sender, String start) {
        List<String> names = new ArrayList<>();
        for (Player player : RunningServer.INSTANCE.getOnlinePlayers()) {
            String name = player.getName();
            if ((!(sender instanceof OnlinePlayer viewer) || viewer.canSee(player))
                && name.regionMatches(true, 0, start, 0, start.length())) {
                names.add(name);
            }
        }
        names.sort(String.CASE_INSENSITIVE_ORDER);
        return names;
    }

    /** Completes the last word of the text after the command, which starts at a place. */
    static CommandSuggestions complete(
        PluginCommand command, String label, CommandSender sender, String line, int place) {
        List<String> words = new ArrayList<>();
        int start = 0;
        for (int end; (end = line.indexOf(' ', start)) >= 0; start = end + 1) {
            words.add(line.substring(start, end));
        }
        words.add(line.substring(start));
        List<String> found = null;
        if (command.testPermissionSilent(sender)) {
            try {
                found = command.tabComplete(sender, label, words.toArray(new String[0]));
            } catch (CommandException thrown) {
                sender.sendMessage("\u00A7cAn internal error occurred while attempting to "
                    + "tab-complete this command");
                Log.write(Level.SEVERE, null, "Exception when " + sender.getName()
                    + " attempted to tab complete " + label + " " + line, thrown);
            }
        }
        CommandSuggestions made = new CommandSuggestions();
        made.start = place + start;
        made.length = line.length() - start;
        made.values = new CommandSuggestion[found == null ? 0 : found.size()];
        for (int i = 0; i < made.values.length; i++) {
            made.values[i] = new CommandSuggestion();
            made.values[i].value = found.get(i);
        }
        return made;
    }
}
