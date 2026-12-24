package puffkin.bukkit;

import java.util.ArrayList;
import java.util.List;
import puffkin.PluginCode;

/** The plugin.yml, which the converter has read. */
public final class Description {
    public static final Description INSTANCE = new Description(PluginCode.description());

    /** A command as the file describes it; texts that are not there are null. */
    public static final class Command {
        public String name, description, usage;
        public List<String> aliases;
    }

    public final String name, version, main, about, prefix;
    public final List<String> authors;
    public final List<Command> commands;

    private final String text;
    private int at;

    private Description(String text) {
        this.text = text;
        name = next();
        version = next();
        main = next();
        about = next();
        prefix = next();
        authors = list();
        commands = new ArrayList<>();
        for (int left = Integer.parseInt(next()); left > 0; left--) {
            Command command = new Command();
            command.name = next();
            command.description = next();
            command.usage = next();
            command.aliases = list();
            commands.add(command);
        }
    }

    /** Each text ends with a zero; one that is not there is a single 1. */
    private String next() {
        int end = text.indexOf('\0', at);
        String found = text.substring(at, end);
        at = end + 1;
        return found.equals("\1") ? null : found;
    }

    private List<String> list() {
        List<String> all = new ArrayList<>();
        for (int left = Integer.parseInt(next()); left > 0; left--) {
            all.add(next());
        }
        return all;
    }
}
