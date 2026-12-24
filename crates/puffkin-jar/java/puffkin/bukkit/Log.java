package puffkin.bukkit;

import java.util.logging.Level;
import wit.Logging;
import wit.text.TextComponent;

/** The server's log. */
public final class Log {
    private Log() {}

    public static void write(Level level, String logger, String message, Throwable thrown) {
        // The server names the plugin itself
        boolean isNamed = logger == null || logger.isEmpty()
            || logger.equals(Description.INSTANCE.name);
        String text = isNamed ? message : "[" + logger + "] " + message;
        if (thrown != null) {
            text = text + "\n" + trace(thrown);
        }
        print(level, text);
    }

    public static void print(Level level, String text) {
        if (text.indexOf('\u00A7') >= 0) {
            text = TextComponent.toPrettyConsole(TextComponent.fromLegacyString(text));
        }
        int value = level.intValue();
        Logging.log(value >= Level.SEVERE.intValue() ? wit.logging.Level.error()
            : value >= Level.WARNING.intValue() ? wit.logging.Level.warn()
            : value >= Level.INFO.intValue() ? wit.logging.Level.info()
            : wit.logging.Level.debug(), text);
    }

    private static String trace(Throwable thrown) {
        StringBuilder text = new StringBuilder(thrown.toString());
        for (Throwable cause = thrown.getCause(); cause != null; cause = cause.getCause()) {
            text.append("\nCaused by: ").append(cause);
        }
        return text.toString();
    }
}
