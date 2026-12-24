package java.lang;

import puffkin.Vm;

public final class Long extends Number implements Comparable<Long> {
    public static final long MIN_VALUE = 0x8000000000000000L;
    public static final long MAX_VALUE = 0x7fffffffffffffffL;
    public static final int SIZE = 64;
    public static final int BYTES = 8;

    private static final Long[] CACHE = new Long[256];

    private final long value;

    @Deprecated
    public Long(long value) {
        this.value = value;
    }

    public static Long valueOf(long value) {
        if (value < -128 || value > 127) {
            return new Long(value);
        }
        Long known = CACHE[(int) value + 128];
        if (known == null) {
            known = CACHE[(int) value + 128] = new Long(value);
        }
        return known;
    }

    public static Long valueOf(String text) {
        return valueOf(parseLong(text, 10));
    }

    public static Long valueOf(String text, int radix) {
        return valueOf(parseLong(text, radix));
    }

    public static long parseLong(String text) {
        return parseLong(text, 10);
    }

    public byte byteValue() {
        return (byte) value;
    }

    public short shortValue() {
        return (short) value;
    }

    public int intValue() {
        return (int) value;
    }

    public long longValue() {
        return value;
    }

    public float floatValue() {
        return value;
    }

    public double doubleValue() {
        return value;
    }

    public String toString() {
        return Long.toString(value);
    }

    public static String toString(long value) {
        return toString(value, 10);
    }

    public int hashCode() {
        return hashCode(value);
    }

    public static int hashCode(long value) {
        return (int) (value ^ value >>> 32);
    }

    public boolean equals(Object other) {
        return other instanceof Long number && number.value == value;
    }

    public int compareTo(Long other) {
        return compare(value, other.value);
    }

    public static int compare(long x, long y) {
        return x < y ? -1 : x == y ? 0 : 1;
    }

    public static long parseLong(String text, int radix) {
        if (text == null) {
            throw new NumberFormatException("Cannot parse null string");
        }
        int length = text.length();
        if (length == 0) {
            throw NumberFormatException.of("", radix);
        }
        char first = text.charAt(0);
        boolean negative = first == '-';
        int at = negative || first == '+' ? 1 : 0;
        if (at == length) {
            throw NumberFormatException.of(text, radix);
        }
        // Counted downwards, which has room for the lowest number
        long limit = negative ? MIN_VALUE : -MAX_VALUE;
        long most = limit / radix;
        long result = 0;
        while (at < length) {
            int digit = Character.digit(text.charAt(at++), radix);
            if (digit < 0 || result < most) {
                throw NumberFormatException.of(text, radix);
            }
            result *= radix;
            if (result < limit + digit) {
                throw NumberFormatException.of(text, radix);
            }
            result -= digit;
        }
        return negative ? result : -result;
    }

    public static String toString(long value, int radix) {
        if (radix < Character.MIN_RADIX || radix > Character.MAX_RADIX) {
            radix = 10;
        }
        char[] digits = new char[65];
        int at = digits.length;
        long left = value < 0 ? value : -value;
        do {
            digits[--at] = Character.forDigit((int) -(left % radix), radix);
            left /= radix;
        } while (left != 0);
        if (value < 0) {
            digits[--at] = '-';
        }
        return new String(digits, at, digits.length - at);
    }

    private static String unsigned(long value, int shift) {
        char[] digits = new char[64];
        int at = digits.length;
        do {
            digits[--at] = Character.forDigit((int) value & (1 << shift) - 1, 16);
            value >>>= shift;
        } while (value != 0);
        return new String(digits, at, digits.length - at);
    }

    public static String toHexString(long value) {
        return unsigned(value, 4);
    }

    public static String toOctalString(long value) {
        return unsigned(value, 3);
    }

    public static String toBinaryString(long value) {
        return unsigned(value, 1);
    }

    public static long sum(long a, long b) {
        return a + b;
    }

    public static long max(long a, long b) {
        return a >= b ? a : b;
    }

    public static long min(long a, long b) {
        return a <= b ? a : b;
    }

    public static int signum(long value) {
        return value > 0 ? 1 : value < 0 ? -1 : 0;
    }

    public static int numberOfLeadingZeros(long value) {
        return Vm.leadingZerosLong(value);
    }

    public static int numberOfTrailingZeros(long value) {
        return Vm.trailingZerosLong(value);
    }

    public static int bitCount(long value) {
        return Vm.bitCountLong(value);
    }

    public static long highestOneBit(long value) {
        return value & MIN_VALUE >>> numberOfLeadingZeros(value);
    }

    public static long lowestOneBit(long value) {
        return value & -value;
    }

    public static long rotateLeft(long value, int by) {
        return value << by | value >>> -by;
    }

    public static long rotateRight(long value, int by) {
        return value >>> by | value << -by;
    }

    public static int compareUnsigned(long x, long y) {
        return compare(x + MIN_VALUE, y + MIN_VALUE);
    }
}
