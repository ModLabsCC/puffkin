package java.lang;

import java.util.ArrayList;

public class Throwable implements java.io.Serializable {
    private String detail;
    private Throwable cause = this;
    private ArrayList<Throwable> suppressed;

    public Throwable() {}

    public Throwable(String message) {
        detail = message;
    }

    public Throwable(String message, Throwable cause) {
        detail = message;
        this.cause = cause;
    }

    public Throwable(Throwable cause) {
        detail = cause == null ? null : cause.toString();
        this.cause = cause;
    }

    public String getMessage() {
        return detail;
    }

    public String getLocalizedMessage() {
        return getMessage();
    }

    public Throwable getCause() {
        return cause == this ? null : cause;
    }

    public Throwable initCause(Throwable cause) {
        if (this.cause != this) {
            throw new IllegalStateException(
                "Can't overwrite cause with " + (cause == null ? "a null" : cause.toString()), this);
        }
        if (cause == this) {
            throw new IllegalArgumentException("Self-causation not permitted", this);
        }
        this.cause = cause;
        return this;
    }

    public final void addSuppressed(Throwable exception) {
        if (exception == this) {
            throw new IllegalArgumentException("Self-suppression not permitted", exception);
        }
        if (exception == null) {
            throw new NullPointerException("Cannot suppress a null exception.");
        }
        if (suppressed == null) {
            suppressed = new ArrayList<>();
        }
        suppressed.add(exception);
    }

    public final Throwable[] getSuppressed() {
        return suppressed == null ? new Throwable[0] : suppressed.toArray(new Throwable[0]);
    }

    public String toString() {
        String name = getClass().getName();
        String message = getLocalizedMessage();
        return message == null ? name : name + ": " + message;
    }
}
