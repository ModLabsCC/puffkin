package puffkin.event;

import org.bukkit.event.Event;
import org.bukkit.event.block.BlockPlaceEvent;
import puffkin.bukkit.BlockAt;
import puffkin.bukkit.OnlinePlayer;
import wit.event.EventType;

public final class BlockPlaceBridge extends Bridge {
    public int type() {
        return EventType.blockPlace();
    }

    public Event read(int event) {
        wit.event.BlockPlaceEvent data = wit.event.Event.getBlockPlace(event);
        OnlinePlayer player = OnlinePlayer.of(data.player);
        BlockAt block = BlockAt.placed(player.getWorld(), data.blockPos, data.blockPlaced);
        BlockPlaceEvent made = BlockPlaceEvent.make(block, player);
        made.setCancelled(data.cancelled);
        return made;
    }

    public boolean write(int event, Event changed) {
        BlockPlaceEvent made = (BlockPlaceEvent) changed;
        ((BlockAt) made.getBlock()).settle();
        wit.event.BlockPlaceEvent data = wit.event.Event.getBlockPlace(event);
        if (data == null) {
            return false;
        }
        data.cancelled = made.isCancelled();
        return wit.event.Event.setBlockPlace(event, data);
    }
}
