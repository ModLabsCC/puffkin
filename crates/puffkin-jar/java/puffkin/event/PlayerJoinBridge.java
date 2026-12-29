package puffkin.event;

import org.bukkit.event.Event;
import org.bukkit.event.player.PlayerJoinEvent;
import puffkin.bukkit.OnlinePlayer;
import wit.event.EventType;
import wit.text.TextComponent;

public final class PlayerJoinBridge extends Bridge {
    public int type() {
        return EventType.playerJoin();
    }

    public Event read(int event) {
        return new PlayerJoinEvent(
            OnlinePlayer.of(wit.event.Event.getPlayerJoin(event).player), null);
    }

    public boolean write(int event, Event changed) {
        PlayerJoinEvent made = (PlayerJoinEvent) changed;
        if (!made.puffkin$isChanged()) {
            return true;
        }
        wit.event.PlayerJoinEvent data = wit.event.Event.getPlayerJoin(event);
        if (data == null) {
            return false;
        }
        String message = made.puffkin$message();
        // The server shows a message unless the event is cancelled, even an empty one
        data.cancelled = message == null || message.isEmpty();
        data.joinMessage = TextComponent.fromLegacyString(message == null ? "" : message);
        return wit.event.Event.setPlayerJoin(event, data);
    }
}
