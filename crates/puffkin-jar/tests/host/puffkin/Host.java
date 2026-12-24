package puffkin;

/** What only the host knows, without the plugin interface. */
public final class Host {
    private Host() {}

    public static native long random();

    public static native long nanos();

    public static native long millis();

    public static native void put(char letter);
}
