package org.bukkit.plugin;

import java.util.logging.Logger;
import org.bukkit.Server;
import org.bukkit.command.TabExecutor;

public interface Plugin extends TabExecutor {
    PluginDescriptionFile getDescription();

    Server getServer();

    boolean isEnabled();

    void onDisable();

    void onLoad();

    void onEnable();

    Logger getLogger();

    String getName();
}
