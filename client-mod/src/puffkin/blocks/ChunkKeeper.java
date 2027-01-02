package puffkin.blocks;

import java.util.ArrayList;
import java.util.List;
import net.minecraft.core.BlockPos;
import net.minecraft.core.SectionPos;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.LevelChunk;
import net.minecraft.world.level.chunk.LevelChunkSection;

/** The added blocks of a chunk while the server sends it once more. */
public final class ChunkKeeper {
    private static final int SIZE = SectionPos.SECTION_SIZE;

    private record Kept(LevelChunkSection section, BlockPos local, BlockState state) {}

    private final List<Kept> kept = new ArrayList<>();

    public ChunkKeeper(LevelChunk chunk) {
        for (LevelChunkSection section : chunk.getSections()) {
            if (!section.maybeHas(state -> AddedBlock.of(state) != null)) {
                continue;
            }
            for (BlockPos local : BlockPos.betweenClosed(0, 0, 0, SIZE - 1, SIZE - 1, SIZE - 1)) {
                BlockState state =
                        section.getBlockState(local.getX(), local.getY(), local.getZ());
                if (AddedBlock.of(state) != null) {
                    kept.add(new Kept(section, local.immutable(), state));
                }
            }
        }
    }

    public void putBack() {
        for (Kept one : kept) {
            BlockPos local = one.local;
            BlockState sent =
                    one.section.getBlockState(local.getX(), local.getY(), local.getZ());
            BlockState state = AddedBlock.keep(one.state, sent);
            if (state != sent) {
                one.section.setBlockState(local.getX(), local.getY(), local.getZ(), state);
            }
        }
    }
}
