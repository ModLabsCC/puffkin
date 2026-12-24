package java.lang;

public class NumberFormatException extends IllegalArgumentException {
    public NumberFormatException() {}

    public NumberFormatException(String message) {
        super(message);
    }

    static NumberFormatException of(String text, int radix) {
        return new NumberFormatException("For input string: \"" + text + "\""
            + (radix == 10 ? "" : " under radix " + radix));
    }
}
