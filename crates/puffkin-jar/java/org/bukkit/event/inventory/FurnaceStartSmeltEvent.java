package org.bukkit.event.inventory;

import org.bukkit.block.Block;
import org.bukkit.event.block.BlockEvent;

public class FurnaceStartSmeltEvent extends BlockEvent {
    private int totalCookTime;

    /** For the server; plugins cannot make one, as they would need an item. */
    FurnaceStartSmeltEvent(Block furnace, int totalCookTime) {
        super(furnace);
        this.totalCookTime = totalCookTime;
    }

    public static FurnaceStartSmeltEvent puffkin$make(Block furnace, int totalCookTime) {
        return new FurnaceStartSmeltEvent(furnace, totalCookTime);
    }

    public int getTotalCookTime() {
        return totalCookTime;
    }

    public void setTotalCookTime(int cookTime) {
        totalCookTime = cookTime;
    }
}
