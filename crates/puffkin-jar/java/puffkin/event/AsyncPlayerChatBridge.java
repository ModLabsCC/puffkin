package puffkin.event;

import java.util.LinkedHashSet;
import java.util.Set;
import org.bukkit.entity.Player;
import org.bukkit.event.Event;
import org.bukkit.event.player.AsyncPlayerChatEvent;
import puffkin.bukkit.OnlinePlayer;
import puffkin.bukkit.RunningServer;
import wit.event.EventType;
import wit.event.PlayerChatEvent;

public final class AsyncPlayerChatBridge extends Bridge {
    public int type() {
        return EventType.playerChat();
    }

    public Event read(int event) {
        PlayerChatEvent data = wit.event.Event.getPlayerChat(event);
        // None stands for everyone
        int[] players = data.recipients.length > 0 ? data.recipients
            : wit.server.Server.getAllPlayers(RunningServer.handle());
        Set<Player> recipients = new LinkedHashSet<>();
        for (int player : players) {
            recipients.add(OnlinePlayer.of(player));
        }
        AsyncPlayerChatEvent made = new AsyncPlayerChatEvent(
            true, OnlinePlayer.of(data.player), data.message, recipients);
        made.setCancelled(data.cancelled);
        return made;
    }

    public boolean write(int event, Event changed) {
        AsyncPlayerChatEvent made = (AsyncPlayerChatEvent) changed;
        PlayerChatEvent data = wit.event.Event.getPlayerChat(event);
        if (data == null) {
            return false;
        }
        Set<Player> recipients = made.getRecipients();
        int[] everyone = wit.server.Server.getAllPlayers(RunningServer.handle());
        data.recipients = new int[0];
        if (recipients.size() < everyone.length) {
            data.recipients = new int[recipients.size()];
            int count = 0;
            for (Player player : recipients) {
                data.recipients[count++] = ((OnlinePlayer) player).again();
            }
        }
        data.message = made.getMessage();
        data.cancelled = made.isCancelled() || recipients.isEmpty();
        return wit.event.Event.setPlayerChat(event, data);
    }
}
