package puffkin.blocks.mixin;

import net.minecraft.client.renderer.blockentity.BlockEntityRenderDispatcher;
import net.minecraft.client.renderer.blockentity.BlockEntityRenderer;
import net.minecraft.world.level.block.entity.BlockEntity;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;
import puffkin.blocks.AddedBlock;

@Mixin(BlockEntityRenderDispatcher.class)
abstract class BlockEntityRenderDispatcherMixin {
    /** Otherwise one that is based on a chest would look like a chest. */
    @Inject(
            method = "getRenderer(Lnet/minecraft/world/level/block/entity/BlockEntity;)"
                    + "Lnet/minecraft/client/renderer/blockentity/BlockEntityRenderer;",
            at = @At("HEAD"),
            cancellable = true)
    private void puffkin$onlyShowModel(
            BlockEntity entity, CallbackInfoReturnable<BlockEntityRenderer<?, ?>> info) {
        if (AddedBlock.looksByItself(entity.getBlockState())) {
            info.setReturnValue(null);
        }
    }
}
