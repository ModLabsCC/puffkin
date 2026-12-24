package java.util;

public final class StringJoiner {
    private final String between, start, end;
    private StringBuilder text;
    private String empty;

    public StringJoiner(CharSequence between) {
        this(between, "", "");
    }

    public StringJoiner(CharSequence between, CharSequence start, CharSequence end) {
        this.between = between.toString();
        this.start = start.toString();
        this.end = end.toString();
    }

    public StringJoiner setEmptyValue(CharSequence empty) {
        this.empty = empty.toString();
        return this;
    }

    public StringJoiner add(CharSequence part) {
        if (text == null) {
            text = new StringBuilder(start);
        } else {
            text.append(between);
        }
        text.append(part);
        return this;
    }

    public int length() {
        return text == null && empty != null ? empty.length() : toString().length();
    }

    public String toString() {
        if (text == null) {
            return empty != null ? empty : start + end;
        }
        return text + end;
    }
}
