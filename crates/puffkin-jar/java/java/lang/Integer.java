package java.lang;

import puffkin.Vm;

public final class Integer extends Number implements Comparable<Integer> {
    public static final int MIN_VALUE = 0x80000000;
    public static final int MAX_VALUE = 0x7fffffff;
    public static final int SIZE = 32;
    public static final int BYTES = 4;

    private static final Integer[] CACHE = new Integer[256];

    private final int value;

    @Deprecated
    public Integer(int value) {
        this.value = value;
    }

    public static Integer valueOf(int value) {
        if (value < -128 || value > 127) {
            return new Integer(value);
        }
        Integer known = CACHE[value + 128];
        if (known == null) {
            known = CACHE[value + 128] = new Integer(value);
        }
        return known;
    }

    public static Integer valueOf(String text) {
        return valueOf(parseInt(text, 10));
    }

    public static Integer valueOf(String text, int radix) {
        return valueOf(parseInt(text, radix));
    }

    public static int parseInt(String text) {
        return parseInt(text, 10);
    }

    public byte byteValue() {
        return (byte) value;
    }

    public short shortValue() {
        return (short) value;
    }

    public int intValue() {
        return value;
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
        return Integer.toString(value);
    }

    public static String toString(int value) {
        return toString(value, 10);
    }

    public int hashCode() {
        return hashCode(value);
    }

    public static int hashCode(int value) {
        return value;
    }

    public boolean equals(Object other) {
        return other instanceof Integer number && number.value == value;
    }

    public int compareTo(Integer other) {
        return compare(value, other.value);
    }

    public static int compare(int x, int y) {
        return x < y ? -1 : x == y ? 0 : 1;
    }

    public static int parseInt(String text, int radix) {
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
        int limit = negative ? MIN_VALUE : -MAX_VALUE;
        int most = limit / radix;
        int result = 0;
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

    public static String toString(int value, int radix) {
        if (radix < Character.MIN_RADIX || radix > Character.MAX_RADIX) {
            radix = 10;
        }
        char[] digits = new char[33];
        int at = digits.length;
        int left = value < 0 ? value : -value;
        do {
            digits[--at] = Character.forDigit(-(left % radix), radix);
            left /= radix;
        } while (left != 0);
        if (value < 0) {
            digits[--at] = '-';
        }
        return new String(digits, at, digits.length - at);
    }

    private static String unsigned(int value, int shift) {
        char[] digits = new char[32];
        int at = digits.length;
        do {
            digits[--at] = Character.forDigit(value & (1 << shift) - 1, 16);
            value >>>= shift;
        } while (value != 0);
        return new String(digits, at, digits.length - at);
    }

    public static String toHexString(int value) {
        return unsigned(value, 4);
    }

    public static String toOctalString(int value) {
        return unsigned(value, 3);
    }

    public static String toBinaryString(int value) {
        return unsigned(value, 1);
    }

    public static int sum(int a, int b) {
        return a + b;
    }

    public static int max(int a, int b) {
        return a >= b ? a : b;
    }

    public static int min(int a, int b) {
        return a <= b ? a : b;
    }

    public static int signum(int value) {
        return value > 0 ? 1 : value < 0 ? -1 : 0;
    }

    public static int numberOfLeadingZeros(int value) {
        return Vm.leadingZeros(value);
    }

    public static int numberOfTrailingZeros(int value) {
        return Vm.trailingZeros(value);
    }

    public static int bitCount(int value) {
        return Vm.bitCount(value);
    }

    public static int highestOneBit(int value) {
        return value & MIN_VALUE >>> numberOfLeadingZeros(value);
    }

    public static int lowestOneBit(int value) {
        return value & -value;
    }

    public static int rotateLeft(int value, int by) {
        return value << by | value >>> -by;
    }

    public static int rotateRight(int value, int by) {
        return value >>> by | value << -by;
    }

    public static int compareUnsigned(int x, int y) {
        return compare(x + MIN_VALUE, y + MIN_VALUE);
    }

    public static long toUnsignedLong(int value) {
        return value & 0xFFFFFFFFL;
    }

    public static int reverseBytes(int value) {
        return value << 24 | (value & 0xFF00) << 8 | value >>> 8 & 0xFF00 | value >>> 24;
    }
}
