package puffkin.event;

import org.bukkit.event.Event;

/** Turns the server's event into Bukkit's and back. */
public abstract class Bridge {
    /** The kind of event the server knows it as. */
    public abstract int type();

    /** Null when Bukkit has no event for what happened. */
    public abstract Event read(int event);

    /** False when the event is over, so that nothing can change it any more. */
    public abstract boolean write(int event, Event changed);
}
