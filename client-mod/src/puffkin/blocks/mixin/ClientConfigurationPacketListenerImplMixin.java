package puffkin.blocks.mixin;

import net.minecraft.client.multiplayer.ClientConfigurationPacketListenerImpl;
import net.minecraft.network.protocol.configuration.ClientboundFinishConfigurationPacket;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;
import puffkin.blocks.BlockModels;

@Mixin(ClientConfigurationPacketListenerImpl.class)
abstract class ClientConfigurationPacketListenerImplMixin {
    /** A resource pack of the server would have loaded them already. */
    @Inject(method = "handleConfigurationFinished", at = @At("TAIL"))
    private void puffkin$loadMissing(
            ClientboundFinishConfigurationPacket packet, CallbackInfo info) {
        BlockModels.loadMissing();
    }
}
