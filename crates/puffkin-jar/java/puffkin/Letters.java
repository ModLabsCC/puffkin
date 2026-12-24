package puffkin;

/** What Unicode says about letters beyond ASCII. */
public final class Letters {
    // Runs of code points of one type
    private static int[] starts;
    private static char[] types;
    private static int[] uppers;
    private static int[] lowers;

    private Letters() {}

    /** Reads numbers of up to 30 bits, each in one char or, from 0x8000 on, two. */
    private static int[] read(String data) {
        int count = 0;
        for (int i = 0; i < data.length(); i++) {
            if (data.charAt(i) >= 0x8000) {
                i++;
            }
            count++;
        }
        int[] numbers = new int[count];
        int at = 0;
        for (int i = 0; i < count; i++) {
            int number = data.charAt(at++);
            if (number >= 0x8000) {
                number = (number & 0x7FFF) << 15 | data.charAt(at++);
            }
            numbers[i] = number;
        }
        return numbers;
    }

    public static int type(int point) {
        if (point < 0 || point > 0x10FFFF) {
            return 0;
        }
        if (starts == null) {
            int[] runs = read(LetterData.TYPES);
            int[] places = new int[runs.length];
            char[] found = new char[runs.length];
            int at = 0;
            for (int i = 0; i < runs.length; i++) {
                places[i] = at;
                found[i] = (char) (runs[i] & 31);
                at += runs[i] >> 5;
            }
            types = found;
            starts = places;
        }
        return types[run(starts, 1, point)];
    }

    /** The last entry that starts at or before a point. */
    private static int run(int[] entries, int size, int point) {
        int low = 0, high = entries.length / size - 1;
        while (low < high) {
            int middle = low + high + 1 >>> 1;
            if (entries[middle * size] <= point) {
                low = middle;
            } else {
                high = middle - 1;
            }
        }
        return low;
    }

    /** Entries are the first point, how many follow, their distance and what to add. */
    private static int map(int[] entries, int point) {
        int at = run(entries, 4, point) * 4;
        int distance = point - entries[at];
        int step = entries[at + 2];
        if (distance < 0 || distance % step != 0 || distance / step >= entries[at + 1]) {
            return point;
        }
        int change = entries[at + 3];
        return point + (change >>> 1 ^ -(change & 1));
    }

    public static int upper(int point) {
        if (uppers == null) {
            uppers = read(LetterData.UPPER);
        }
        return map(uppers, point);
    }

    public static int lower(int point) {
        if (lowers == null) {
            lowers = read(LetterData.LOWER);
        }
        return map(lowers, point);
    }

    private static boolean isIn(String set, int point) {
        // Pairs of a first point and how many there are
        int[] entries = read(set);
        for (int i = 0; i < entries.length; i += 2) {
            if (point >= entries[i] && point < entries[i] + entries[i + 1]) {
                return true;
            }
        }
        return false;
    }

    public static boolean isUpper(int point) {
        return type(point) == 1 || isIn(LetterData.OTHER_UPPER, point);
    }

    public static boolean isLower(int point) {
        return type(point) == 2 || isIn(LetterData.OTHER_LOWER, point);
    }

    public static int digit(int point) {
        if (type(point) == 9) {
            return (point - starts[run(starts, 1, point)]) % 10;
        }
        int letter = point >= 0xFF41 ? point - 0xFF41 : point - 0xFF21;
        return letter >= 0 && letter < 26 ? letter + 10 : -1;
    }

    private static boolean isBefore(String text, int at) {
        while (at > 0) {
            int point = text.charAt(--at);
            if (Character.isLowSurrogate((char) point) && at > 0) {
                point = text.codePointAt(--at);
            }
            if (!isIn(LetterData.IGNORED, point)) {
                return isIn(LetterData.CASED, point);
            }
        }
        return false;
    }

    private static boolean isAfter(String text, int at) {
        while (at < text.length()) {
            int point = text.codePointAt(at);
            if (!isIn(LetterData.IGNORED, point)) {
                return isIn(LetterData.CASED, point);
            }
            at += Character.charCount(point);
        }
        return false;
    }

    public static String lower(String text) {
        StringBuilder result = new StringBuilder(text.length());
        for (int i = 0; i < text.length();) {
            int point = text.codePointAt(i);
            int next = i + Character.charCount(point);
            if (point == 0x130) {
                result.append("i\u0307");
            } else if (point == 0x3A3 && isBefore(text, i) && !isAfter(text, next)) {
                result.append('\u03C2');
            } else {
                result.appendCodePoint(Character.toLowerCase(point));
            }
            i = next;
        }
        return result.toString();
    }

    public static String upper(String text) {
        StringBuilder result = new StringBuilder(text.length());
        for (int i = 0; i < text.length();) {
            int point = text.codePointAt(i);
            i += Character.charCount(point);
            int special = point < 0xDF ? -1 : LetterData.SPECIAL.indexOf("\0" + (char) point);
            if (point > 0xFFFF || special < 0) {
                result.appendCodePoint(Character.toUpperCase(point));
            } else {
                int end = LetterData.SPECIAL.indexOf('\0', special + 2);
                result.append(LetterData.SPECIAL, special + 2, end);
            }
        }
        return result.toString();
    }
}
