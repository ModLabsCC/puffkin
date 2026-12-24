package org.bukkit.entity;

import org.bukkit.GameMode;

public interface HumanEntity extends LivingEntity {
    String getName();

    GameMode getGameMode();

    void setGameMode(GameMode mode);

    int getFoodLevel();

    void setFoodLevel(int level);
}
