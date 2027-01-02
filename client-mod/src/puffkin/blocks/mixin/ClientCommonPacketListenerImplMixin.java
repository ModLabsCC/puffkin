package puffkin.blocks.mixin;

import net.minecraft.client.Minecraft;
import net.minecraft.client.multiplayer.ClientCommonPacketListenerImpl;
import net.minecraft.network.Connection;
import net.minecraft.network.protocol.PacketUtils;
import net.minecraft.network.protocol.common.ClientCommonPacketListener;
import net.minecraft.network.protocol.common.ClientboundCustomPayloadPacket;
import org.spongepowered.asm.mixin.Final;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Shadow;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;
import puffkin.blocks.Message;

@Mixin(ClientCommonPacketListenerImpl.class)
abstract class ClientCommonPacketListenerImplMixin implements ClientCommonPacketListener {
    @Shadow @Final protected Minecraft minecraft;
    @Shadow @Final protected Connection connection;

    @Inject(
            method = "handleCustomPayload(Lnet/minecraft/network/protocol/common/"
                    + "ClientboundCustomPayloadPacket;)V",
            at = @At("HEAD"),
            cancellable = true)
    private void puffkin$handle(ClientboundCustomPayloadPacket packet, CallbackInfo info) {
        if (packet.payload() instanceof Message message) {
            PacketUtils.ensureRunningOnSameThread(packet, this, minecraft.packetProcessor());
            message.handle(connection);
            info.cancel();
        }
    }
}
