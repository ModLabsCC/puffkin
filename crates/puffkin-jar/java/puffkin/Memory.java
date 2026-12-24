package puffkin;

/**
 * Hands out the memory through which the server and the plugin exchange values.
 *
 * <p>Nothing in it is needed after the call it was for. A call can lead to another call into the
 * plugin, so all of it is given back when the last one ends.
 */
public final class Memory {
    private static final int START = 16, PAGE = 65536;

    private static int used;
    private static int users;

    private Memory() {}

    public static void enter() {
        if (users++ == 0) {
            used = 0;
        }
    }

    public static void leave() {
        users--;
    }

    /** The parameters of a call into the plugin are read. */
    public static void lifted() {
        if (users == 0) {
            used = 0;
        }
    }

    public static int reserve(int size, int align) {
        int at = START + used + align - 1 & -align;
        int end = at + size;
        if (size < 0 || end < at) {
            throw new OutOfMemoryError("Too much for the plugin interface");
        }
        int pages = (end + PAGE - 1) / PAGE;
        if (pages > Vm.pages() && Vm.grow(pages - Vm.pages()) < 0) {
            throw new OutOfMemoryError("Java heap space");
        }
        used = end - START;
        return at;
    }

    /** For the server, which only ever makes the last piece of memory larger. */
    public static int reallocate(int old, int oldSize, int align, int size) {
        if (old != 0 && old + oldSize == START + used && size >= oldSize) {
            reserve(size - oldSize, 1);
            return old;
        }
        int at = reserve(size, align);
        for (int i = 0; i < Math.min(oldSize, size); i++) {
            Vm.storeByte(at + i, Vm.loadByte(old + i));
        }
        return at;
    }

    /** Writes a text. Halves of letters that stand alone become '?', as they do in UTF-8. */
    public static int write(String text) {
        int length = text.length();
        int at = reserve(length * 2, 2);
        for (int i = 0; i < length; i++) {
            char letter = text.charAt(i);
            if (letter >= Character.MIN_SURROGATE && letter <= Character.MAX_SURROGATE) {
                if (Character.isHighSurrogate(letter) && i + 1 < length
                    && Character.isLowSurrogate(text.charAt(i + 1))) {
                    Vm.storeChar(at + i * 2, letter);
                    letter = text.charAt(++i);
                } else {
                    letter = '?';
                }
            }
            Vm.storeChar(at + i * 2, letter);
        }
        return at;
    }

    public static String read(int at, int length) {
        char[] letters = new char[length];
        for (int i = 0; i < length; i++) {
            letters[i] = (char) Vm.loadChar(at + i * 2);
        }
        return new String(letters);
    }
}
