package org.bukkit.event.player;

import org.bukkit.entity.Player;

public class PlayerQuitEvent extends PlayerEvent {
    private String message;
    private boolean isChanged;

    public PlayerQuitEvent(Player player, String message) {
        super(player);
        this.message = message;
    }

    public void setQuitMessage(String message) {
        this.message = message;
        isChanged = true;
    }

    /** Whether a plugin gave a message, which may be none at all. */
    public boolean puffkin$isChanged() {
        return isChanged;
    }

    public String puffkin$message() {
        return message;
    }
}
