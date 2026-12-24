package puffkin;

/** The names of an enum's constants, which the converter writes as one text. */
final class Names {
    private Names() {}

    /** Each name ends with a zero. */
    static String[] split(String text) {
        int count = 0;
        for (int i = 0; i < text.length(); i++) {
            if (text.charAt(i) == 0) {
                count++;
            }
        }
        String[] names = new String[count];
        int start = 0;
        for (int i = 0; i < count; i++) {
            int end = text.indexOf('\0', start);
            names[i] = text.substring(start, end);
            start = end + 1;
        }
        return names;
    }
}
