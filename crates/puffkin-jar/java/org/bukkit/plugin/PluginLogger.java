package org.bukkit.plugin;

import java.util.logging.Logger;

public class PluginLogger extends Logger {
    public PluginLogger(Plugin plugin) {
        super(plugin.getDescription().getPrefix() == null ? plugin.getDescription().getName()
            : plugin.getDescription().getPrefix(), null);
    }
}
