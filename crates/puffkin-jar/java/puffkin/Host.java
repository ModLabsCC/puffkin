package puffkin;

import wit.MonotonicClock;
import wit.SystemClock;
import wit.systemClock.Instant;

/** What only the host knows. */
public final class Host {
    private Host() {}

    public static long random() {
        return wit.Uuid.generate().low;
    }

    public static long nanos() {
        return MonotonicClock.now();
    }

    public static long millis() {
        Instant now = SystemClock.now();
        return now.seconds * 1000 + now.nanoseconds / 1000000;
    }
}
