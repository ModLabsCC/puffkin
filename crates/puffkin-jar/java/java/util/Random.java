package java.util;

import puffkin.Vm;

public class Random implements java.io.Serializable {
    private static long next = 8682522807148012L ^ puffkin.Host.random();

    private long seed;
    private double spare;
    private boolean hasSpare;

    public Random() {
        this(next = next * 1181783497276652981L ^ puffkin.Host.random());
    }

    public Random(long seed) {
        setSeed(seed);
    }

    public void setSeed(long seed) {
        this.seed = (seed ^ 0x5DEECE66DL) & (1L << 48) - 1;
        hasSpare = false;
    }

    protected int next(int bits) {
        seed = seed * 0x5DEECE66DL + 0xBL & (1L << 48) - 1;
        return (int) (seed >>> 48 - bits);
    }

    public void nextBytes(byte[] bytes) {
        for (int i = 0; i < bytes.length;) {
            for (int number = nextInt(), n = Math.min(bytes.length - i, 4); n-- > 0; number >>= 8) {
                bytes[i++] = (byte) number;
            }
        }
    }

    public int nextInt() {
        return next(32);
    }

    public int nextInt(int bound) {
        if (bound <= 0) {
            throw new IllegalArgumentException("bound must be positive");
        }
        int bits = next(31);
        if ((bound & bound - 1) == 0) {
            return (int) (bound * (long) bits >> 31);
        }
        int value = bits % bound;
        while (bits - value + (bound - 1) < 0) {
            bits = next(31);
            value = bits % bound;
        }
        return value;
    }

    public long nextLong() {
        return ((long) next(32) << 32) + next(32);
    }

    public boolean nextBoolean() {
        return next(1) != 0;
    }

    public float nextFloat() {
        return next(24) / (float) (1 << 24);
    }

    public double nextDouble() {
        return (((long) next(26) << 27) + next(27)) * 0x1.0p-53;
    }
}
