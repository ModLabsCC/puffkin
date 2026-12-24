package org.bukkit.event;

public abstract class Event {
    private String name;

    private final boolean isAsync;

    public Event() {
        this(false);
    }

    public Event(boolean isAsync) {
        this.isAsync = isAsync;
    }

    public String getEventName() {
        if (name == null) {
            name = getClass().getSimpleName();
        }
        return name;
    }

    public final boolean isAsynchronous() {
        return isAsync;
    }
}
