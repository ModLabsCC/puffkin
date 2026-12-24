package puffkin;

/** The handles of one call into the plugin, which are only valid until it ends. */
public final class Scope {
    private static Scope current;

    /** The server's handle, 0 before anything asks for it. */
    public int server;

    private final Scope outer;
    private int[] handles = new int[8], kinds = new int[8];
    private int count;

    private Scope(Scope outer) {
        this.outer = outer;
    }

    public static void enter() {
        current = new Scope(current);
    }

    public static void exit() {
        Scope scope = current;
        // The last first, as what belongs to a handle goes before it
        for (int i = scope.count - 1; i >= 0; i--) {
            drop(scope.handles[i], scope.kinds[i]);
        }
        scope.count = 0;
        current = scope.outer;
    }

    /** Different for each call; a handle from another one cannot be used. */
    public static Scope current() {
        return current;
    }

    /** Notes a handle to give back at the end. */
    public static int own(int handle, int kind) {
        Scope scope = current;
        if (scope.count == scope.handles.length) {
            int[] handles = new int[scope.count * 2], kinds = new int[scope.count * 2];
            System.arraycopy(scope.handles, 0, handles, 0, scope.count);
            System.arraycopy(scope.kinds, 0, kinds, 0, scope.count);
            scope.handles = handles;
            scope.kinds = kinds;
        }
        scope.handles[scope.count] = handle;
        scope.kinds[scope.count++] = kind;
        return handle;
    }

    /** Leaves a handle to the server. */
    public static int give(int handle, int kind) {
        Scope scope = current;
        for (int i = scope.count - 1; i >= 0; i--) {
            if (scope.handles[i] == handle && scope.kinds[i] == kind) {
                int behind = --scope.count - i;
                System.arraycopy(scope.handles, i + 1, scope.handles, i, behind);
                System.arraycopy(scope.kinds, i + 1, scope.kinds, i, behind);
                return handle;
            }
        }
        throw new IllegalStateException("This belongs to another call");
    }

    /** Keeps a handle for later calls. */
    public static int keep(int handle) {
        Scope scope = current;
        for (int i = scope.count - 1; i >= 0; i--) {
            if (scope.handles[i] == handle) {
                return give(handle, scope.kinds[i]);
            }
        }
        throw new IllegalStateException("This belongs to another call");
    }

    private static native void drop(int handle, int kind);
}
