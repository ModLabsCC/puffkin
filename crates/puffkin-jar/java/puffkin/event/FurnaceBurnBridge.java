package puffkin.event;

import org.bukkit.event.Event;
import org.bukkit.event.inventory.FurnaceBurnEvent;
import puffkin.bukkit.BlockAt;
import wit.event.EventType;

public final class FurnaceBurnBridge extends Bridge {
    public int type() {
        return EventType.furnaceBurn();
    }

    public Event read(int event) {
        wit.event.FurnaceBurnEvent data = wit.event.Event.getFurnaceBurn(event);
        FurnaceBurnEvent made =
            FurnaceBurnEvent.puffkin$make(BlockAt.ofContainer(event, data.blockPos), data.burnTime);
        made.setCancelled(data.cancelled);
        return made;
    }

    public boolean write(int event, Event changed) {
        FurnaceBurnEvent made = (FurnaceBurnEvent) changed;
        wit.event.FurnaceBurnEvent data = wit.event.Event.getFurnaceBurn(event);
        if (data == null) {
            return false;
        }
        data.burnTime = Math.max(0, made.getBurnTime());
        data.cancelled = made.isCancelled();
        return wit.event.Event.setFurnaceBurn(event, data);
    }
}
