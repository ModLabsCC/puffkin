package org.bukkit.event.block;

import org.bukkit.block.Block;

public class BlockExpEvent extends BlockEvent {
    private int experience;

    public BlockExpEvent(Block block, int experience) {
        super(block);
        this.experience = experience;
    }

    public int getExpToDrop() {
        return experience;
    }

    public void setExpToDrop(int experience) {
        this.experience = experience;
    }
}
