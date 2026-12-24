package java.lang;

import puffkin.Letters;

public final class Character implements java.io.Serializable, Comparable<Character> {
    public static final char MIN_VALUE = '\u0000';
    public static final char MAX_VALUE = '\uFFFF';
    public static final int MIN_RADIX = 2;
    public static final int MAX_RADIX = 36;
    public static final char MIN_HIGH_SURROGATE = '\uD800';
    public static final char MAX_HIGH_SURROGATE = '\uDBFF';
    public static final char MIN_LOW_SURROGATE = '\uDC00';
    public static final char MAX_LOW_SURROGATE = '\uDFFF';
    public static final char MIN_SURROGATE = MIN_HIGH_SURROGATE;
    public static final char MAX_SURROGATE = MAX_LOW_SURROGATE;
    public static final int SIZE = 16;
    public static final int BYTES = 2;

    private static final Character[] CACHE = new Character[128];

    private final char value;

    @Deprecated
    public Character(char value) {
        this.value = value;
    }

    public static Character valueOf(char value) {
        if (value > 127) {
            return new Character(value);
        }
        Character known = CACHE[value];
        if (known == null) {
            known = CACHE[value] = new Character(value);
        }
        return known;
    }

    public char charValue() {
        return value;
    }

    public int hashCode() {
        return value;
    }

    public static int hashCode(char value) {
        return value;
    }

    public boolean equals(Object other) {
        return other instanceof Character letter && letter.value == value;
    }

    public String toString() {
        return String.valueOf(value);
    }

    public static String toString(char value) {
        return String.valueOf(value);
    }

    public static String toString(int point) {
        return new String(toChars(point));
    }

    public int compareTo(Character other) {
        return value - other.value;
    }

    public static int compare(char x, char y) {
        return x - y;
    }

    public static boolean isHighSurrogate(char value) {
        return value >= '\uD800' && value < '\uDC00';
    }

    public static boolean isLowSurrogate(char value) {
        return value >= '\uDC00' && value < '\uE000';
    }

    public static boolean isSurrogate(char value) {
        return value >= '\uD800' && value < '\uE000';
    }

    public static int charCount(int point) {
        return point >= 0x10000 ? 2 : 1;
    }

    public static int toCodePoint(char high, char low) {
        return (high - 0xD800 << 10) + (low - 0xDC00) + 0x10000;
    }

    public static char[] toChars(int point) {
        if (point >>> 16 == 0) {
            return new char[] {(char) point};
        }
        if (point < 0 || point > 0x10FFFF) {
            throw new IllegalArgumentException(
                "Not a valid Unicode code point: 0x" + Integer.toHexString(point).toUpperCase());
        }
        return new char[] {
            (char) (0xD800 + (point - 0x10000 >> 10)), (char) (0xDC00 + (point & 0x3FF))};
    }

    public static boolean isLetter(char value) {
        return isLetter((int) value);
    }

    public static boolean isLetter(int point) {
        // Lu, Ll, Lt, Lm, Lo
        return (0b111110 >> getType(point) & 1) != 0;
    }

    public static boolean isDigit(char value) {
        return isDigit((int) value);
    }

    public static boolean isDigit(int point) {
        return getType(point) == 9;
    }

    public static boolean isLetterOrDigit(char value) {
        return isLetterOrDigit((int) value);
    }

    public static boolean isLetterOrDigit(int point) {
        return (0b1000111110 >> getType(point) & 1) != 0;
    }

    public static boolean isUpperCase(char value) {
        return value < 128 ? value >= 'A' && value <= 'Z' : Letters.isUpper(value);
    }

    public static boolean isLowerCase(char value) {
        return value < 128 ? value >= 'a' && value <= 'z' : Letters.isLower(value);
    }

    public static boolean isWhitespace(char value) {
        return isWhitespace((int) value);
    }

    public static boolean isWhitespace(int point) {
        if (point < 128) {
            return point == ' ' || point >= 9 && point <= 13 || point >= 28 && point <= 31;
        }
        int type = getType(point);
        return type >= 12 && type <= 14 && point != 0xA0 && point != 0x2007 && point != 0x202F;
    }

    public static boolean isSpaceChar(char value) {
        int type = getType(value);
        return type >= 12 && type <= 14;
    }

    public static int getType(char value) {
        return Letters.type(value);
    }

    public static int getType(int point) {
        return Letters.type(point);
    }

    public static char toUpperCase(char value) {
        return (char) toUpperCase((int) value);
    }

    public static int toUpperCase(int point) {
        if (point < 128) {
            return point >= 'a' && point <= 'z' ? point - 32 : point;
        }
        return Letters.upper(point);
    }

    public static char toLowerCase(char value) {
        return (char) toLowerCase((int) value);
    }

    public static int toLowerCase(int point) {
        if (point < 128) {
            return point >= 'A' && point <= 'Z' ? point + 32 : point;
        }
        return Letters.lower(point);
    }

    public static int digit(char value, int radix) {
        return digit((int) value, radix);
    }

    public static int digit(int point, int radix) {
        int digit;
        if (point >= '0' && point <= '9') {
            digit = point - '0';
        } else if (point >= 'a' && point <= 'z') {
            digit = point - 'a' + 10;
        } else if (point >= 'A' && point <= 'Z') {
            digit = point - 'A' + 10;
        } else {
            digit = point < 128 ? -1 : Letters.digit(point);
        }
        return digit < radix && radix >= MIN_RADIX && radix <= MAX_RADIX ? digit : -1;
    }

    public static int getNumericValue(char value) {
        return digit(value, 36);
    }

    public static char forDigit(int digit, int radix) {
        if (digit < 0 || digit >= radix || radix < MIN_RADIX || radix > MAX_RADIX) {
            return 0;
        }
        return (char) (digit < 10 ? '0' + digit : 'a' - 10 + digit);
    }
}
