/** Prints for the converted programs. */
public class Out {
    public static void line(Object value) {
        String text = value + "\n";
        for (int i = 0; i < text.length(); i++) {
            puffkin.Host.put(text.charAt(i));
        }
    }
}
