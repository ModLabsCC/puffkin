package java.lang;

import java.util.ArrayList;
import java.util.Comparator;
import java.util.Iterator;
import java.util.List;
import java.util.Locale;
import puffkin.Letters;
import puffkin.Vm;

public final class String implements java.io.Serializable, Comparable<String>, CharSequence {
    public static final Comparator<String> CASE_INSENSITIVE_ORDER = String::compareToIgnoreCase;

    // Made by converted code too, which sets only this field
    private final char[] value;
    private int hash;

    public String() {
        value = new char[0];
    }

    public String(String other) {
        value = other.value;
        hash = other.hash;
    }

    public String(char[] letters) {
        value = letters.clone();
    }

    public String(char[] letters, int start, int length) {
        checkRange(start, length, letters.length);
        value = new char[length];
        Vm.copy(letters, start, value, 0, length);
    }

    public String(StringBuilder builder) {
        this(builder.letters, 0, builder.length);
    }

    /** Takes the array itself. */
    private String(char[] letters, Void own) {
        value = letters;
    }

    static String own(char[] letters) {
        return new String(letters, (Void) null);
    }

    static StringIndexOutOfBoundsException outside(int start, int end, int size) {
        return new StringIndexOutOfBoundsException(
            "Range [" + start + ", " + end + ") out of bounds for length " + size);
    }

    static void checkRange(int start, int length, int size) {
        if (start < 0 || length < 0 || start > size - length) {
            throw outside(start, start + length, size);
        }
    }

    static void checkSpan(int start, int end, int size) {
        if (start < 0 || start > end || end > size) {
            throw outside(start, end, size);
        }
    }

    char[] letters() {
        return value;
    }

    public int length() {
        return value.length;
    }

    public boolean isEmpty() {
        return value.length == 0;
    }

    public char charAt(int index) {
        if (index < 0 || index >= value.length) {
            throw new StringIndexOutOfBoundsException(
                "Index " + index + " out of bounds for length " + value.length);
        }
        return value[index];
    }

    public int codePointAt(int index) {
        char high = charAt(index);
        if (Character.isHighSurrogate(high) && index + 1 < value.length) {
            char low = value[index + 1];
            if (Character.isLowSurrogate(low)) {
                return Character.toCodePoint(high, low);
            }
        }
        return high;
    }

    public void getChars(int start, int end, char[] to, int at) {
        checkSpan(start, end, value.length);
        System.arraycopy(value, start, to, at, end - start);
    }

    public char[] toCharArray() {
        return value.clone();
    }

    public boolean equals(Object other) {
        if (this == other) {
            return true;
        }
        if (!(other instanceof String text) || text.value.length != value.length) {
            return false;
        }
        for (int i = 0; i < value.length; i++) {
            if (value[i] != text.value[i]) {
                return false;
            }
        }
        return true;
    }

    public boolean contentEquals(CharSequence other) {
        return equals(other.toString());
    }

    private static boolean isSameLetter(char a, char b) {
        if (a == b) {
            return true;
        }
        a = Character.toUpperCase(a);
        b = Character.toUpperCase(b);
        return a == b || Character.toLowerCase(a) == Character.toLowerCase(b);
    }

    public boolean equalsIgnoreCase(String other) {
        return other != null && other.value.length == value.length
            && regionMatches(true, 0, other, 0, value.length);
    }

    public boolean regionMatches(boolean ignoreCase, int start, String other, int at, int length) {
        if (at < 0 || start < 0 || start > value.length - (long) length
            || at > other.value.length - (long) length) {
            return false;
        }
        for (int i = 0; i < length; i++) {
            char a = value[start + i], b = other.value[at + i];
            if (a != b && !(ignoreCase && isSameLetter(a, b))) {
                return false;
            }
        }
        return true;
    }

    public boolean regionMatches(int start, String other, int at, int length) {
        return regionMatches(false, start, other, at, length);
    }

    public int compareTo(String other) {
        int length = Math.min(value.length, other.value.length);
        for (int i = 0; i < length; i++) {
            if (value[i] != other.value[i]) {
                return value[i] - other.value[i];
            }
        }
        return value.length - other.value.length;
    }

    public int compareToIgnoreCase(String other) {
        int length = Math.min(value.length, other.value.length);
        for (int i = 0; i < length; i++) {
            char a = value[i], b = other.value[i];
            if (a != b) {
                a = Character.toLowerCase(Character.toUpperCase(a));
                b = Character.toLowerCase(Character.toUpperCase(b));
                if (a != b) {
                    return a - b;
                }
            }
        }
        return value.length - other.value.length;
    }

    public boolean startsWith(String start, int at) {
        return regionMatches(false, at, start, 0, start.value.length);
    }

    public boolean startsWith(String start) {
        return startsWith(start, 0);
    }

    public boolean endsWith(String end) {
        return startsWith(end, value.length - end.value.length);
    }

    public int hashCode() {
        if (hash == 0) {
            int hash = 0;
            for (char letter : value) {
                hash = 31 * hash + letter;
            }
            this.hash = hash;
        }
        return hash;
    }

    public int indexOf(int point) {
        return indexOf(point, 0);
    }

    public int indexOf(int point, int from) {
        if (point >= 0x10000) {
            return point > 0x10FFFF ? -1 : indexOf(Character.toString(point), from);
        }
        for (int i = Math.max(from, 0); i < value.length; i++) {
            if (value[i] == point) {
                return i;
            }
        }
        return -1;
    }

    public int lastIndexOf(int point) {
        return lastIndexOf(point, value.length - 1);
    }

    public int lastIndexOf(int point, int from) {
        if (point >= 0x10000) {
            return point > 0x10FFFF ? -1 : lastIndexOf(Character.toString(point), from);
        }
        for (int i = Math.min(from, value.length - 1); i >= 0; i--) {
            if (value[i] == point) {
                return i;
            }
        }
        return -1;
    }

    public int indexOf(String text) {
        return indexOf(text, 0);
    }

    public int indexOf(String text, int from) {
        from = Math.min(Math.max(from, 0), value.length);
        for (int i = from; i <= value.length - text.value.length; i++) {
            if (startsWith(text, i)) {
                return i;
            }
        }
        return -1;
    }

    public int lastIndexOf(String text) {
        return lastIndexOf(text, value.length);
    }

    public int lastIndexOf(String text, int from) {
        for (int i = Math.min(from, value.length - text.value.length); i >= 0; i--) {
            if (startsWith(text, i)) {
                return i;
            }
        }
        return -1;
    }

    public boolean contains(CharSequence text) {
        return indexOf(text.toString()) >= 0;
    }

    public String substring(int start) {
        return substring(start, value.length);
    }

    public String substring(int start, int end) {
        checkSpan(start, end, value.length);
        if (start == 0 && end == value.length) {
            return this;
        }
        char[] letters = new char[end - start];
        Vm.copy(value, start, letters, 0, end - start);
        return own(letters);
    }

    public CharSequence subSequence(int start, int end) {
        return substring(start, end);
    }

    public String concat(String other) {
        if (other.isEmpty()) {
            return this;
        }
        char[] letters = new char[value.length + other.value.length];
        Vm.copy(value, 0, letters, 0, value.length);
        Vm.copy(other.value, 0, letters, value.length, other.value.length);
        return own(letters);
    }

    public String replace(char from, char to) {
        if (from == to || indexOf(from) < 0) {
            return this;
        }
        char[] letters = value.clone();
        for (int i = 0; i < letters.length; i++) {
            if (letters[i] == from) {
                letters[i] = to;
            }
        }
        return own(letters);
    }

    public String replace(CharSequence from, CharSequence to) {
        String find = from.toString(), put = to.toString();
        int at = indexOf(find);
        if (at < 0) {
            return this;
        }
        StringBuilder result = new StringBuilder();
        int done = 0;
        while (at >= 0) {
            result.append(this, done, at).append(put);
            done = at + find.length();
            if (at >= value.length) {
                break;
            }
            // An empty text is found before every letter and at the end
            at = indexOf(find, find.isEmpty() ? at + 1 : done);
        }
        return result.append(this, done, value.length).toString();
    }

    public static String join(CharSequence between, CharSequence... parts) {
        StringBuilder result = new StringBuilder();
        String comma = between.toString();
        for (int i = 0; i < parts.length; i++) {
            if (i > 0) {
                result.append(comma);
            }
            result.append(parts[i]);
        }
        return result.toString();
    }

    public static String join(CharSequence between, Iterable<? extends CharSequence> parts) {
        String comma = between.toString();
        StringBuilder result = new StringBuilder();
        boolean first = true;
        for (CharSequence part : parts) {
            if (!first) {
                result.append(comma);
            }
            first = false;
            result.append(part);
        }
        return result.toString();
    }

    public String toLowerCase() {
        return toLowerCase(Locale.ROOT);
    }

    public String toLowerCase(Locale locale) {
        for (int i = 0; i < value.length; i++) {
            char letter = value[i];
            if (letter > 127) {
                return Letters.lower(this);
            }
            if (letter >= 'A' && letter <= 'Z') {
                char[] letters = value.clone();
                for (; i < letters.length; i++) {
                    letter = letters[i];
                    if (letter > 127) {
                        return Letters.lower(this);
                    }
                    if (letter >= 'A' && letter <= 'Z') {
                        letters[i] = (char) (letter + 32);
                    }
                }
                return own(letters);
            }
        }
        return this;
    }

    public String toUpperCase() {
        return toUpperCase(Locale.ROOT);
    }

    public String toUpperCase(Locale locale) {
        for (int i = 0; i < value.length; i++) {
            char letter = value[i];
            if (letter > 127) {
                return Letters.upper(this);
            }
            if (letter >= 'a' && letter <= 'z') {
                char[] letters = value.clone();
                for (; i < letters.length; i++) {
                    letter = letters[i];
                    if (letter > 127) {
                        return Letters.upper(this);
                    }
                    if (letter >= 'a' && letter <= 'z') {
                        letters[i] = (char) (letter - 32);
                    }
                }
                return own(letters);
            }
        }
        return this;
    }

    public String trim() {
        int start = 0, end = value.length;
        while (start < end && value[start] <= ' ') {
            start++;
        }
        while (start < end && value[end - 1] <= ' ') {
            end--;
        }
        return substring(start, end);
    }

    public String strip() {
        return stripLeading().stripTrailing();
    }

    public String stripLeading() {
        int start = 0;
        while (start < value.length && Character.isWhitespace(value[start])) {
            start++;
        }
        return start == value.length ? "" : substring(start);
    }

    public String stripTrailing() {
        int end = value.length;
        while (end > 0 && Character.isWhitespace(value[end - 1])) {
            end--;
        }
        return end == 0 ? "" : substring(0, end);
    }

    public boolean isBlank() {
        return stripLeading().isEmpty();
    }

    public String repeat(int count) {
        if (count < 0) {
            throw new IllegalArgumentException("count is negative: " + count);
        }
        if (count == 1) {
            return this;
        }
        if (value.length == 0 || count == 0) {
            return "";
        }
        if ((long) value.length * count > Integer.MAX_VALUE) {
            throw new OutOfMemoryError("Required length exceeds implementation limit");
        }
        char[] letters = new char[value.length * count];
        for (int i = 0; i < count; i++) {
            Vm.copy(value, 0, letters, i * value.length, value.length);
        }
        return own(letters);
    }

    public String toString() {
        return this;
    }

    public static String valueOf(Object value) {
        return value == null ? "null" : value.toString();
    }

    public static String valueOf(char[] letters) {
        return new String(letters);
    }

    public static String copyValueOf(char[] letters) {
        return new String(letters);
    }

    public static String valueOf(boolean value) {
        return value ? "true" : "false";
    }

    public static String valueOf(char value) {
        return own(new char[] {value});
    }

    public static String valueOf(int value) {
        return Integer.toString(value);
    }

    public static String valueOf(long value) {
        return Long.toString(value);
    }

    public static String valueOf(float value) {
        return Float.toString(value);
    }

    public static String valueOf(double value) {
        return Double.toString(value);
    }

}
