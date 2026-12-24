package org.bukkit.event;

public enum EventPriority {
    LOWEST, LOW, NORMAL, HIGH, HIGHEST, MONITOR;

    public int getSlot() {
        return ordinal();
    }
}
