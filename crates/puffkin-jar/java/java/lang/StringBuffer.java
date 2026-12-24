package java.lang;

import puffkin.Vm;

public final class StringBuffer implements CharSequence, Comparable<StringBuffer>, java.io.Serializable {
    char[] letters;
    int length;

    public StringBuffer() {
        letters = new char[16];
    }

    public StringBuffer(int size) {
        letters = new char[size];
    }

    public StringBuffer(String text) {
        letters = new char[text.length() + 16];
        append(text);
    }

    public StringBuffer(CharSequence text) {
        this(text.toString());
    }

    private void reserve(int more) {
        if (length + more > letters.length) {
            char[] larger = new char[Math.max(length + more, letters.length * 2 + 2)];
            Vm.copy(letters, 0, larger, 0, length);
            letters = larger;
        }
    }

    public StringBuffer append(String text) {
        if (text == null) {
            text = "null";
        }
        char[] more = text.letters();
        reserve(more.length);
        Vm.copy(more, 0, letters, length, more.length);
        length += more.length;
        return this;
    }

    public StringBuffer append(CharSequence text) {
        return append(String.valueOf(text));
    }

    public StringBuffer append(CharSequence text, int start, int end) {
        if (text == null) {
            text = "null";
        }
        if (start < 0 || start > end || end > text.length()) {
            throw new IndexOutOfBoundsException("Range [" + start + ", " + end
                + ") out of bounds for length " + text.length());
        }
        if (text instanceof String string) {
            reserve(end - start);
            Vm.copy(string.letters(), start, letters, length, end - start);
            length += end - start;
            return this;
        }
        for (int i = start; i < end; i++) {
            append(text.charAt(i));
        }
        return this;
    }

    public StringBuffer append(char[] text) {
        return append(String.valueOf(text));
    }

    public StringBuffer append(char[] text, int start, int length) {
        return append(new String(text, start, length));
    }

    public StringBuffer appendCodePoint(int point) {
        return append(Character.toString(point));
    }

    public StringBuffer append(Object value) {
        return append(String.valueOf(value));
    }

    public StringBuffer append(boolean value) {
        return append(String.valueOf(value));
    }

    public StringBuffer insert(int at, boolean value) {
        return insert(at, String.valueOf(value));
    }

    public StringBuffer append(char value) {
        reserve(1);
        letters[length++] = value;
        return this;
    }

    public StringBuffer insert(int at, char value) {
        return insert(at, String.valueOf(value));
    }

    public StringBuffer append(int value) {
        return append(String.valueOf(value));
    }

    public StringBuffer insert(int at, int value) {
        return insert(at, String.valueOf(value));
    }

    public StringBuffer append(long value) {
        return append(String.valueOf(value));
    }

    public StringBuffer insert(int at, long value) {
        return insert(at, String.valueOf(value));
    }

    public StringBuffer append(float value) {
        return append(String.valueOf(value));
    }

    public StringBuffer insert(int at, float value) {
        return insert(at, String.valueOf(value));
    }

    public StringBuffer append(double value) {
        return append(String.valueOf(value));
    }

    public StringBuffer insert(int at, double value) {
        return insert(at, String.valueOf(value));
    }

    public StringBuffer insert(int at, Object value) {
        return insert(at, String.valueOf(value));
    }

    public StringBuffer insert(int at, String text) {
        if (at < 0 || at > length) {
            throw String.outside(at, length, length);
        }
        if (text == null) {
            text = "null";
        }
        char[] more = text.letters();
        reserve(more.length);
        Vm.copy(letters, at, letters, at + more.length, length - at);
        Vm.copy(more, 0, letters, at, more.length);
        length += more.length;
        return this;
    }

    public StringBuffer delete(int start, int end) {
        end = Math.min(end, length);
        if (start < 0 || start > end) {
            throw String.outside(start, end, length);
        }
        Vm.copy(letters, end, letters, start, length - end);
        length -= end - start;
        return this;
    }

    private void check(int index) {
        if (index < 0 || index >= length) {
            throw new StringIndexOutOfBoundsException(
                "Index " + index + " out of bounds for length " + length);
        }
    }

    public StringBuffer deleteCharAt(int index) {
        check(index);
        return delete(index, index + 1);
    }

    public StringBuffer replace(int start, int end, String text) {
        end = Math.min(end, length);
        if (start < 0 || start > end) {
            throw String.outside(start, end, length);
        }
        return delete(start, end).insert(start, text);
    }

    public StringBuffer reverse() {
        for (int i = 0, j = length - 1; i < j; i++, j--) {
            char letter = letters[i];
            letters[i] = letters[j];
            letters[j] = letter;
        }
        for (int i = 0; i + 1 < length; i++) {
            // Pairs stay in their order
            if (Character.isLowSurrogate(letters[i]) && Character.isHighSurrogate(letters[i + 1])) {
                char letter = letters[i];
                letters[i] = letters[i + 1];
                letters[++i] = letter;
            }
        }
        return this;
    }

    public int length() {
        return length;
    }

    public int capacity() {
        return letters.length;
    }

    public char charAt(int index) {
        check(index);
        return letters[index];
    }

    public void setCharAt(int index, char value) {
        check(index);
        letters[index] = value;
    }

    public void setLength(int size) {
        if (size < 0) {
            throw new StringIndexOutOfBoundsException(size);
        }
        if (size > length) {
            reserve(size - length);
            for (int i = length; i < size; i++) {
                letters[i] = 0;
            }
        }
        length = size;
    }

    public String substring(int start) {
        return substring(start, length);
    }

    public String substring(int start, int end) {
        if (start < 0 || start > end || end > length) {
            throw String.outside(start, end, length);
        }
        return new String(letters, start, end - start);
    }

    public CharSequence subSequence(int start, int end) {
        return substring(start, end);
    }

    public int indexOf(String text) {
        return toString().indexOf(text);
    }

    public int indexOf(String text, int from) {
        return toString().indexOf(text, from);
    }

    public int lastIndexOf(String text) {
        return toString().lastIndexOf(text);
    }

    public int compareTo(StringBuffer other) {
        return toString().compareTo(other.toString());
    }

    public String toString() {
        return new String(letters, 0, length);
    }
}
