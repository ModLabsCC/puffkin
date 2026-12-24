package java.util.logging;

import puffkin.bukkit.Log;

/** Writes to the server's log. */
public class Logger {
    private final String name;
    private Level level;

    protected Logger(String name, String bundle) {
        if (bundle != null) {
            throw new UnsupportedOperationException("Translated log messages");
        }
        this.name = name;
    }

    public String getName() {
        return name;
    }

    public Level getLevel() {
        return level;
    }

    public void setLevel(Level level) {
        this.level = level;
    }

    public boolean isLoggable(Level level) {
        int least = this.level == null ? Level.INFO.intValue() : this.level.intValue();
        return level.intValue() >= least && least != Level.OFF.intValue();
    }

    public void log(Level level, String message) {
        if (isLoggable(level)) {
            Log.write(level, name, message, null);
        }
    }

    public void log(Level level, String message, Throwable thrown) {
        if (isLoggable(level)) {
            Log.write(level, name, message, thrown);
        }
    }

    public void severe(String message) {
        log(Level.SEVERE, message);
    }

    public void warning(String message) {
        log(Level.WARNING, message);
    }

    public void info(String message) {
        log(Level.INFO, message);
    }

    public void config(String message) {
        log(Level.CONFIG, message);
    }

    public void fine(String message) {
        log(Level.FINE, message);
    }

    public void finer(String message) {
        log(Level.FINER, message);
    }

    public void finest(String message) {
        log(Level.FINEST, message);
    }
}
