package org.bukkit;

import java.util.UUID;
import org.bukkit.permissions.ServerOperator;

public interface OfflinePlayer extends ServerOperator {
    String getName();

    UUID getUniqueId();

    boolean isOnline();
}
