package puffkin.event;

import org.bukkit.event.Event;
import org.bukkit.event.player.PlayerToggleSneakEvent;
import puffkin.bukkit.OnlinePlayer;
import wit.event.EventType;

public final class PlayerToggleSneakBridge extends Bridge {
    public int type() {
        return EventType.playerToggleSneak();
    }

    public Event read(int event) {
        wit.event.PlayerToggleSneakEvent data = wit.event.Event.getPlayerToggleSneak(event);
        PlayerToggleSneakEvent made =
            new PlayerToggleSneakEvent(OnlinePlayer.of(data.player), data.isSneaking);
        made.setCancelled(data.cancelled);
        return made;
    }

    public boolean write(int event, Event changed) {
        wit.event.PlayerToggleSneakEvent data = wit.event.Event.getPlayerToggleSneak(event);
        if (data == null) {
            return false;
        }
        data.cancelled = ((PlayerToggleSneakEvent) changed).isCancelled();
        return wit.event.Event.setPlayerToggleSneak(event, data);
    }
}
