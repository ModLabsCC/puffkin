package org.bukkit.plugin;

import java.util.List;
import puffkin.bukkit.Description;

public final class PluginDescriptionFile {
    private final Description description;

    /** For the server, which has read the file. */
    public PluginDescriptionFile(Description description) {
        this.description = description;
    }

    public String getName() {
        return description.name;
    }

    public String getVersion() {
        return description.version;
    }

    public String getPrefix() {
        return description.prefix;
    }

    public String getFullName() {
        return description.name + " v" + description.version;
    }

    public String getMain() {
        return description.main;
    }

    public String getDescription() {
        return description.about;
    }

    public List<String> getAuthors() {
        return description.authors;
    }
}
