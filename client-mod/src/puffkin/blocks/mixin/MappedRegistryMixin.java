package puffkin.blocks.mixin;

import net.minecraft.core.MappedRegistry;
import net.minecraft.core.registries.BuiltInRegistries;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;
import puffkin.blocks.AddedBlocks;

@Mixin(MappedRegistry.class)
abstract class MappedRegistryMixin {
    @Inject(method = "refreshTagsInHolders", at = @At("TAIL"))
    private void puffkin$bindTags(CallbackInfo info) {
        if ((Object) this == BuiltInRegistries.BLOCK) {
            AddedBlocks.bindTags();
        }
    }
}
