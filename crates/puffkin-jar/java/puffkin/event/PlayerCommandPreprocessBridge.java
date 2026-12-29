package puffkin.event;

import org.bukkit.event.Event;
import org.bukkit.event.player.PlayerCommandPreprocessEvent;
import puffkin.bukkit.OnlinePlayer;
import wit.event.EventType;

public final class PlayerCommandPreprocessBridge extends Bridge {
    public int type() {
        return EventType.playerCommandPreprocess();
    }

    public Event read(int event) {
        wit.event.PlayerCommandPreprocessEvent data =
            wit.event.Event.getPlayerCommandPreprocess(event);
        PlayerCommandPreprocessEvent made = new PlayerCommandPreprocessEvent(
            OnlinePlayer.of(data.player), "/" + data.command);
        made.setCancelled(data.cancelled);
        return made;
    }

    public boolean write(int event, Event changed) {
        PlayerCommandPreprocessEvent made = (PlayerCommandPreprocessEvent) changed;
        wit.event.PlayerCommandPreprocessEvent data =
            wit.event.Event.getPlayerCommandPreprocess(event);
        if (data == null) {
            return false;
        }
        data.command = made.getMessage().substring(1);
        data.cancelled = made.isCancelled();
        return wit.event.Event.setPlayerCommandPreprocess(event, data);
    }
}
