package org.bukkit.event.inventory;

import org.bukkit.block.Block;
import org.bukkit.event.Cancellable;
import org.bukkit.event.block.BlockEvent;

public class FurnaceBurnEvent extends BlockEvent implements Cancellable {
    private int burnTime;
    private boolean isCancelled;

    /** For the server; plugins cannot make one, as they would need an item. */
    FurnaceBurnEvent(Block furnace, int burnTime) {
        super(furnace);
        this.burnTime = burnTime;
    }

    public static FurnaceBurnEvent puffkin$make(Block furnace, int burnTime) {
        return new FurnaceBurnEvent(furnace, burnTime);
    }

    public int getBurnTime() {
        return burnTime;
    }

    public void setBurnTime(int burnTime) {
        this.burnTime = Math.max(Short.MIN_VALUE, Math.min(burnTime, Short.MAX_VALUE));
    }

    public boolean isCancelled() {
        return isCancelled;
    }

    public void setCancelled(boolean cancel) {
        isCancelled = cancel;
    }
}
