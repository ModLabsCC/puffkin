package java.util.concurrent;

import java.util.Random;

public final class ThreadLocalRandom extends Random {
    private static ThreadLocalRandom one;

    private final boolean isMade;

    private ThreadLocalRandom() {
        isMade = true;
    }

    public static ThreadLocalRandom current() {
        if (one == null) {
            one = new ThreadLocalRandom();
        }
        return one;
    }

    public void setSeed(long seed) {
        if (isMade) {
            throw new UnsupportedOperationException();
        }
        super.setSeed(seed);
    }
}
