package puffkin.event;

import org.bukkit.event.Event;
import org.bukkit.event.player.PlayerQuitEvent;
import puffkin.bukkit.OnlinePlayer;
import wit.event.EventType;
import wit.text.TextComponent;

public final class PlayerQuitBridge extends Bridge {
    public int type() {
        return EventType.playerLeave();
    }

    public Event read(int event) {
        return new PlayerQuitEvent(
            OnlinePlayer.of(wit.event.Event.getPlayerLeave(event).player), null);
    }

    public boolean write(int event, Event changed) {
        PlayerQuitEvent made = (PlayerQuitEvent) changed;
        if (!made.puffkin$isChanged()) {
            return true;
        }
        wit.event.PlayerLeaveEvent data = wit.event.Event.getPlayerLeave(event);
        if (data == null) {
            return false;
        }
        String message = made.puffkin$message();
        // The server shows a message unless the event is cancelled, even an empty one
        data.cancelled = message == null || message.isEmpty();
        data.leaveMessage = TextComponent.fromLegacyString(message == null ? "" : message);
        return wit.event.Event.setPlayerLeave(event, data);
    }
}
