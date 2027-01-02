package puffkin.blocks;

import com.mojang.logging.LogUtils;
import io.netty.buffer.Unpooled;
import java.util.ArrayList;
import java.util.List;
import net.minecraft.client.Minecraft;
import net.minecraft.client.multiplayer.ClientLevel;
import net.minecraft.core.BlockPos;
import net.minecraft.core.SectionPos;
import net.minecraft.core.registries.Registries;
import net.minecraft.network.Connection;
import net.minecraft.network.FriendlyByteBuf;
import net.minecraft.network.codec.StreamCodec;
import net.minecraft.network.protocol.common.ServerboundCustomPayloadPacket;
import net.minecraft.network.protocol.common.custom.CustomPacketPayload;
import net.minecraft.resources.Identifier;
import net.minecraft.tags.TagKey;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.LevelChunk;
import net.minecraft.world.level.chunk.LevelChunkSection;
import net.minecraft.world.level.chunk.status.ChunkStatus;
import org.slf4j.Logger;
import puffkin.blocks.AddedBlock.Definition;
import puffkin.blocks.AddedBlocks.Description;

/**
 * What the server and the mod say to each other. {@code net/java/block_mod.rs} of the server writes
 * the messages and describes them.
 */
public record Message(byte[] data) implements CustomPacketPayload {
    private static final Logger LOGGER = LogUtils.getLogger();
    public static final Identifier CHANNEL = Identifier.fromNamespaceAndPath("puffkin", "blocks");
    private static final Type<Message> TYPE = new Type<>(CHANNEL);
    public static final StreamCodec<FriendlyByteBuf, Message> CODEC = CustomPacketPayload.codec(
            (message, buffer) -> buffer.writeBytes(message.data),
            buffer -> {
                byte[] data = new byte[buffer.readableBytes()];
                buffer.readBytes(data);
                return new Message(data);
            });
    /** Has to be the same as in the server. */
    private static final int PROTOCOL = 1;

    private static final int HELLO = 0;
    private static final int BLOCKS = 1;
    private static final int CHUNK = 2;
    private static final int CHANGES = 3;
    private static final int EVENT = 4;

    private static final int SIZE = SectionPos.SECTION_SIZE;
    /** As for a block update of the server. */
    private static final int UPDATE_FLAGS =
            Block.UPDATE_NEIGHBORS | Block.UPDATE_CLIENTS | Block.UPDATE_KNOWN_SHAPE;

    /** Whether a block is set that the mod must not replace. */
    private static boolean isExact;

    @Override
    public Type<Message> type() {
        return TYPE;
    }

    public void handle(Connection connection) {
        FriendlyByteBuf buffer = new FriendlyByteBuf(Unpooled.wrappedBuffer(data));
        try {
            int kind = buffer.readByte();
            ClientLevel level = Minecraft.getInstance().level;
            if (kind == HELLO) {
                Message answer = new Message(new byte[] {PROTOCOL});
                connection.send(new ServerboundCustomPayloadPacket(answer));
            } else if (kind == BLOCKS) {
                AddedBlocks.learn(descriptions(buffer));
                if (level != null) {
                    BlockModels.loadMissing();
                }
            } else if (level != null) {
                switch (kind) {
                    case CHUNK -> putChunk(level, buffer);
                    case CHANGES -> change(level, buffer);
                    case EVENT -> playEvent(level, buffer);
                    default -> LOGGER.warn("Unknown message {}", kind);
                }
            }
        } catch (RuntimeException error) {
            LOGGER.error("Can't read a message about blocks", error);
        }
    }

    private static List<Description> descriptions(FriendlyByteBuf buffer) {
        List<Description> blocks = new ArrayList<>();
        for (int count = buffer.readVarInt(); count > 0; count--) {
            Identifier name = Identifier.parse(buffer.readUtf());
            Identifier base = Identifier.parse(buffer.readUtf());
            float hardness = buffer.readFloat();
            float blastResistance = buffer.readFloat();
            int light = buffer.readByte();
            int requiresTool = buffer.readByte();
            String sound = buffer.readUtf();
            int mapColor = buffer.readByte();
            String model = buffer.readUtf();
            List<TagKey<Block>> tags = new ArrayList<>();
            for (int tag = buffer.readVarInt(); tag > 0; tag--) {
                tags.add(TagKey.create(Registries.BLOCK, Identifier.parse(buffer.readUtf())));
            }
            int first = buffer.readVarInt();
            List<Integer> sent = new ArrayList<>();
            List<Byte> turns = new ArrayList<>();
            for (int state = buffer.readVarInt(); state > 0; state--) {
                sent.add(buffer.readVarInt());
                turns.add(buffer.readByte());
            }
            Definition definition = new Definition(name, base, hardness, blastResistance, light,
                    requiresTool, sound, mapColor, model, List.copyOf(sent), List.copyOf(turns));
            blocks.add(new Description(definition, List.copyOf(tags), first));
        }
        return blocks;
    }

    private static void putChunk(ClientLevel level, FriendlyByteBuf buffer) {
        int chunkX = buffer.readInt();
        int chunkZ = buffer.readInt();
        LevelChunk chunk = level.getChunkSource().getChunk(chunkX, chunkZ, ChunkStatus.FULL, false);
        if (chunk == null) {
            return;
        }
        for (int count = buffer.readVarInt(); count > 0; count--) {
            int index = buffer.readVarInt();
            int sectionY = level.getSectionYFromSectionIndex(index);
            BlockPos corner = new BlockPos(chunkX * SIZE, sectionY * SIZE, chunkZ * SIZE);
            int at = 0;
            for (int runs = buffer.readVarInt(); runs > 0; runs--) {
                at += buffer.readVarInt();
                int end = at + buffer.readVarInt();
                BlockState state = AddedBlocks.state(buffer.readVarInt());
                for (; at < end; at++) {
                    BlockPos local =
                            new BlockPos(at % SIZE, at / (SIZE * SIZE), at / SIZE % SIZE);
                    put(level, chunk.getSection(index), corner, local, state);
                }
            }
            level.setSectionDirtyWithNeighbors(chunkX, sectionY, chunkZ);
        }
        // Light and heights came with the chunk. Only what the sky reaches depends on the blocks.
        chunk.initializeLightSources();
    }

    private static void put(ClientLevel level, LevelChunkSection section, BlockPos corner,
            BlockPos local, BlockState state) {
        if (state == null) {
            return;
        }
        if (state.hasBlockEntity()) {
            set(level, corner.offset(local), state);
        } else {
            section.setBlockState(local.getX(), local.getY(), local.getZ(), state);
        }
    }

    private static void change(ClientLevel level, FriendlyByteBuf buffer) {
        for (int count = buffer.readVarInt(); count > 0; count--) {
            BlockPos position = buffer.readBlockPos();
            BlockState state = AddedBlocks.state(buffer.readVarInt() - 1);
            BlockState known = ((ServerBlocks) level).puffkin$known(position);
            AddedBlock added = AddedBlock.of(known);
            if (state != null) {
                set(level, position, state);
            } else if (added != null) {
                set(level, position, added.sent(known));
            }
        }
    }

    private static void set(ClientLevel level, BlockPos position, BlockState state) {
        isExact = true;
        try {
            level.setServerVerifiedBlockState(position, state, UPDATE_FLAGS);
        } finally {
            isExact = false;
        }
    }

    /** What belongs to a place where the server sends {@code sent}. */
    public static BlockState correct(ClientLevel level, BlockPos position, BlockState sent) {
        return isExact ? sent : AddedBlock.keep(((ServerBlocks) level).puffkin$known(position), sent);
    }

    private static void playEvent(ClientLevel level, FriendlyByteBuf buffer) {
        int event = buffer.readInt();
        BlockPos position = buffer.readBlockPos();
        BlockState state = AddedBlocks.state(buffer.readVarInt());
        if (state != null) {
            level.levelEvent(event, position, Block.getId(state));
        }
    }

    /** What the mod adds to the level. */
    public interface ServerBlocks {
        /** The last block that the server sent. The player may have changed it since. */
        BlockState puffkin$known(BlockPos position);
    }
}
