package puffkin.blocks.mixin;

import java.util.Map;
import net.minecraft.core.MappedRegistry;
import org.jspecify.annotations.Nullable;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Accessor;

@Mixin(MappedRegistry.class)
public interface MappedRegistryAccess {
    @Accessor("frozen")
    void puffkin$setFrozen(boolean isFrozen);

    /** The values that the registry waits for. Blocks can only be made while there is a map. */
    @Accessor("unregisteredIntrusiveHolders")
    void puffkin$setUnregisteredIntrusiveHolders(@Nullable Map<?, ?> holders);
}
