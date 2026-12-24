package org.bukkit.plugin.java;

import java.util.List;
import java.util.logging.Logger;
import org.bukkit.Server;
import org.bukkit.command.Command;
import org.bukkit.command.CommandSender;
import org.bukkit.command.PluginCommand;
import org.bukkit.plugin.PluginBase;
import org.bukkit.plugin.PluginDescriptionFile;
import org.bukkit.plugin.PluginLogger;
import puffkin.bukkit.Commands;
import puffkin.bukkit.Description;
import puffkin.bukkit.RunningServer;

public abstract class JavaPlugin extends PluginBase {
    private final PluginDescriptionFile description;
    private final Logger logger;
    private boolean isEnabled;

    public JavaPlugin() {
        description = new PluginDescriptionFile(Description.INSTANCE);
        logger = new PluginLogger(this);
        RunningServer.plugin = this;
    }

    public final Server getServer() {
        return RunningServer.INSTANCE;
    }

    public final boolean isEnabled() {
        return isEnabled;
    }

    protected final void setEnabled(boolean enabled) {
        if (isEnabled != enabled) {
            isEnabled = enabled;
            if (enabled) {
                onEnable();
            } else {
                onDisable();
            }
        }
    }

    /** For the server, in place of the loader it has in Java. */
    public static void enable(JavaPlugin plugin, boolean enabled) {
        plugin.setEnabled(enabled);
    }

    public final PluginDescriptionFile getDescription() {
        return description;
    }

    public PluginCommand getCommand(String name) {
        return Commands.find(name);
    }

    public boolean onCommand(CommandSender sender, Command command, String label, String[] args) {
        return false;
    }

    public List<String> onTabComplete(
        CommandSender sender, Command command, String label, String[] args) {
        return null;
    }

    public void onLoad() {}

    public void onDisable() {}

    public void onEnable() {}

    public Logger getLogger() {
        return logger;
    }

    public String toString() {
        return description.getFullName();
    }
}
