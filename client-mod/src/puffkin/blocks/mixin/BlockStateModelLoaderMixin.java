package puffkin.blocks.mixin;

import java.util.concurrent.CompletableFuture;
import java.util.concurrent.Executor;
import net.minecraft.client.resources.model.BlockStateModelLoader;
import net.minecraft.server.packs.resources.ResourceManager;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;
import puffkin.blocks.BlockModels;

@Mixin(BlockStateModelLoader.class)
abstract class BlockStateModelLoaderMixin {
    @Inject(method = "loadBlockStates", at = @At("RETURN"), cancellable = true)
    private static void puffkin$addModels(
            ResourceManager resources,
            Executor executor,
            CallbackInfoReturnable<CompletableFuture<BlockStateModelLoader.LoadedModels>> info) {
        info.setReturnValue(info.getReturnValue()
                .thenApplyAsync(loaded -> BlockModels.add(resources, loaded), executor));
    }
}
