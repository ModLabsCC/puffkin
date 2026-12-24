/** Prints for the programs on a real Java. Everything but plain ASCII is written as a number. */
public class Out {
    public static void line(Object value) {
        StringBuilder text = new StringBuilder();
        for (char c : String.valueOf(value).toCharArray()) {
            text.append(c >= ' ' && c <= '~' && c != '\\' || c == '\n'
                ? String.valueOf(c) : String.format("\\u%04x", (int) c));
        }
        System.out.print(text.append('\n'));
    }
}
