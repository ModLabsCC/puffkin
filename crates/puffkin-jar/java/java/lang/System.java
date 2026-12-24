package java.lang;

public final class System {
    private System() {}

    public static long nanoTime() {
        return puffkin.Host.nanos();
    }

    public static long currentTimeMillis() {
        return puffkin.Host.millis();
    }

    public static int identityHashCode(Object object) {
        return object == null ? 0 : puffkin.Vm.identity(object);
    }

    private static int arrayKind(Object array, String side) {
        int kind = puffkin.Vm.elementKind(array);
        if (kind == 0) {
            throw new ArrayStoreException("arraycopy: " + side + " type "
                + array.getClass().getName() + " is not an array");
        }
        // Booleans and bytes are held in the same way
        return array instanceof boolean[] ? 'Z' : kind;
    }

    private static String kindName(int kind) {
        return switch (kind) {
            case 'Z' -> "boolean";
            case 'B' -> "byte";
            case 'C' -> "char";
            case 'S' -> "short";
            case 'I' -> "int";
            case 'J' -> "long";
            case 'F' -> "float";
            case 'D' -> "double";
            default -> "object array";
        };
    }

    private static ArrayIndexOutOfBoundsException outside(String what, int kind, int size) {
        return new ArrayIndexOutOfBoundsException(
            "arraycopy: " + what + " out of bounds for " + kindName(kind) + "[" + size + "]");
    }

    public static void arraycopy(Object from, int at, Object to, int start, int length) {
        if (from == null || to == null) {
            throw new NullPointerException();
        }
        int kind = arrayKind(from, "source"), target = arrayKind(to, "destination");
        if (kind != target) {
            throw new ArrayStoreException("arraycopy: type mismatch: can not copy "
                + kindName(kind) + "[] into " + kindName(target) + "[]");
        }
        int size = puffkin.Vm.arrayLength(from), room = puffkin.Vm.arrayLength(to);
        if (at < 0) {
            throw outside("source index " + at, kind, size);
        }
        if (start < 0) {
            throw outside("destination index " + start, kind, room);
        }
        if (length < 0) {
            throw new ArrayIndexOutOfBoundsException(
                "arraycopy: length " + length + " is negative");
        }
        if (at > size - length) {
            throw outside("last source index " + (at + (long) length), kind, size);
        }
        if (start > room - length) {
            throw outside("last destination index " + (start + (long) length), kind, room);
        }
        if (kind == 'L' && from.getClass() != to.getClass()) {
            // Each object may be one the other array cannot hold
            Object[] values = (Object[]) from, others = (Object[]) to;
            for (int i = 0; i < length; i++) {
                others[start + i] = values[at + i];
            }
            return;
        }
        puffkin.Vm.copy(from, at, to, start, length);
    }

    public static String lineSeparator() {
        return "\n";
    }
}
