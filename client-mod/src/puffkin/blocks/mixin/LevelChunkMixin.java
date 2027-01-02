package puffkin.blocks.mixin;

import net.minecraft.network.protocol.game.ClientboundLevelChunkPacketData;
import net.minecraft.world.level.chunk.LevelChunk;
import org.jspecify.annotations.Nullable;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Unique;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;
import puffkin.blocks.ChunkKeeper;

@Mixin(LevelChunk.class)
abstract class LevelChunkMixin {
    @Unique private @Nullable ChunkKeeper puffkin$keeper;

    @Inject(method = "replaceWithPacketData", at = @At("HEAD"))
    private void puffkin$keepAdded(
            int x, int z, ClientboundLevelChunkPacketData data, CallbackInfo info) {
        puffkin$keeper = new ChunkKeeper((LevelChunk) (Object) this);
    }

    @Inject(
            method = "replaceWithPacketData",
            at = @At(
                    value = "INVOKE",
                    target = "Lnet/minecraft/world/level/chunk/LevelChunk;initializeLightSources()V"))
    private void puffkin$putBackAdded(
            int x, int z, ClientboundLevelChunkPacketData data, CallbackInfo info) {
        if (puffkin$keeper != null) {
            puffkin$keeper.putBack();
            puffkin$keeper = null;
        }
    }
}
