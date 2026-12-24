package org.bukkit.event.entity;

import org.bukkit.entity.HumanEntity;
import org.bukkit.event.Cancellable;

public class FoodLevelChangeEvent extends EntityEvent implements Cancellable {
    private int level;
    private boolean isCancelled;

    public FoodLevelChangeEvent(HumanEntity entity, int level) {
        super(entity);
        this.level = level;
    }

    public HumanEntity getEntity() {
        return (HumanEntity) entity;
    }

    public int getFoodLevel() {
        return level;
    }

    public void setFoodLevel(int level) {
        this.level = level > 20 ? 20 : level < 0 ? 0 : level;
    }

    public boolean isCancelled() {
        return isCancelled;
    }

    public void setCancelled(boolean cancel) {
        isCancelled = cancel;
    }
}
