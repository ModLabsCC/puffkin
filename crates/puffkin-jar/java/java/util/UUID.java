package java.util;

public final class UUID implements java.io.Serializable, Comparable<UUID> {
    private final long high, low;

    public UUID(long high, long low) {
        this.high = high;
        this.low = low;
    }

    public static UUID randomUUID() {
        wit.uuid.Uuid made = wit.Uuid.generate();
        return new UUID(made.high, made.low);
    }

    public static UUID fromString(String text) {
        if (text.length() != 36 || text.charAt(8) != '-' || text.charAt(13) != '-'
            || text.charAt(18) != '-' || text.charAt(23) != '-') {
            throw new IllegalArgumentException("Invalid UUID string: " + text);
        }
        long high = read(text, 0, 8) << 32 | read(text, 9, 13) << 16 | read(text, 14, 18);
        return new UUID(high, read(text, 19, 23) << 48 | read(text, 24, 36));
    }

    private static long read(String text, int start, int end) {
        return Long.parseLong(text.substring(start, end), 16);
    }

    public long getMostSignificantBits() {
        return high;
    }

    public long getLeastSignificantBits() {
        return low;
    }

    public int version() {
        return (int) (high >> 12 & 15);
    }

    public String toString() {
        char[] text = new char[36];
        write(text, 0, 8, high >>> 32);
        write(text, 9, 13, high >>> 16);
        write(text, 14, 18, high);
        write(text, 19, 23, low >>> 48);
        write(text, 24, 36, low);
        text[8] = text[13] = text[18] = text[23] = '-';
        return new String(text);
    }

    private static void write(char[] text, int start, int end, long value) {
        for (int i = end - 1; i >= start; i--) {
            text[i] = Character.forDigit((int) value & 15, 16);
            value >>>= 4;
        }
    }

    public int hashCode() {
        long both = high ^ low;
        return (int) (both >> 32) ^ (int) both;
    }

    public boolean equals(Object other) {
        return other instanceof UUID uuid && uuid.high == high && uuid.low == low;
    }

    public int compareTo(UUID other) {
        int order = Long.compare(high, other.high);
        return order != 0 ? order : Long.compare(low, other.low);
    }
}
