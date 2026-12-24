package org.bukkit.plugin;

public abstract class PluginBase implements Plugin {
    public PluginBase() {}

    public final int hashCode() {
        return getName().hashCode();
    }

    public final boolean equals(Object other) {
        return this == other || other instanceof Plugin plugin && getName().equals(plugin.getName());
    }

    public final String getName() {
        return getDescription().getName();
    }
}
