package puffkin.event;

import org.bukkit.event.Event;
import org.bukkit.event.block.BlockBreakEvent;
import puffkin.bukkit.BlockAt;
import puffkin.bukkit.LoadedWorld;
import puffkin.bukkit.OnlinePlayer;
import wit.event.EventType;

public final class BlockBreakBridge extends Bridge {
    public int type() {
        return EventType.blockBreak();
    }

    public Event read(int event) {
        wit.event.BlockBreakEvent data = wit.event.Event.getBlockBreak(event);
        if (data.player == 0) {
            return null;
        }
        BlockAt block = new BlockAt(LoadedWorld.of(data.targetWorld), data.blockPos.x,
            data.blockPos.y, data.blockPos.z);
        BlockBreakEvent made = new BlockBreakEvent(block, OnlinePlayer.of(data.player));
        made.setExpToDrop(data.exp);
        made.setDropItems(data.shouldDrop);
        made.setCancelled(data.cancelled);
        return made;
    }

    public boolean write(int event, Event changed) {
        BlockBreakEvent made = (BlockBreakEvent) changed;
        wit.event.BlockBreakEvent data = wit.event.Event.getBlockBreak(event);
        if (data == null) {
            return false;
        }
        data.exp = made.getExpToDrop();
        data.shouldDrop = made.isDropItems();
        data.cancelled = made.isCancelled();
        return wit.event.Event.setBlockBreak(event, data);
    }
}
