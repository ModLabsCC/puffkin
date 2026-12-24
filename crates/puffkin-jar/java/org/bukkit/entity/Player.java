package org.bukkit.entity;

import org.bukkit.OfflinePlayer;
import org.bukkit.plugin.Plugin;

public interface Player extends HumanEntity, OfflinePlayer {
    String getName();

    void chat(String message);

    boolean performCommand(String command);

    void kickPlayer(String message);

    boolean isSneaking();

    void setSneaking(boolean sneak);

    boolean isSprinting();

    int getLevel();

    void setLevel(int level);

    boolean getAllowFlight();

    void setAllowFlight(boolean flight);

    boolean isFlying();

    void setFlying(boolean value);

    int getPing();

    default void hidePlayer(Plugin plugin, Player player) {
        throw new UnsupportedOperationException();
    }

    default void showPlayer(Plugin plugin, Player player) {
        throw new UnsupportedOperationException();
    }

    boolean canSee(Player player);

    void sendTitle(String title, String subtitle, int fadeIn, int stay, int fadeOut);
}
