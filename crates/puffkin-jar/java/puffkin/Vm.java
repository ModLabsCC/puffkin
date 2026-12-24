package puffkin;

/** What converted code needs besides its own classes. */
public final class Vm {
    private Vm() {}

    // Memory shared with the host
    public static native int loadByte(int at);
    public static native int loadChar(int at);
    public static native int loadInt(int at);
    public static native long loadLong(int at);
    public static native float loadFloat(int at);
    public static native double loadDouble(int at);
    public static native void storeByte(int at, int value);
    public static native void storeChar(int at, int value);
    public static native void storeInt(int at, int value);
    public static native void storeLong(int at, long value);
    public static native void storeFloat(int at, float value);
    public static native void storeDouble(int at, double value);
    public static native int pages();
    public static native int grow(int pages);

    // Numbers
    public static native double sqrt(double value);
    public static native double floor(double value);
    public static native double ceil(double value);
    public static native double rint(double value);
    public static native double abs(double value);
    public static native double copySign(double value, double sign);
    public static native long bits(double value);
    public static native double ofBits(long value);
    public static native int floatBits(float value);
    public static native float floatOfBits(int value);
    public static native int leadingZeros(int value);
    public static native int trailingZeros(int value);
    public static native int bitCount(int value);
    public static native int leadingZerosLong(long value);
    public static native int trailingZerosLong(long value);
    public static native int bitCountLong(long value);

    // Objects
    public static native int number(Object object);
    public static native int hash(Object object);
    public static native void setHash(Object object, int hash);
    public static native int arrayLength(Object array);
    public static native Object[] newArray(int number, int length);
    public static native void copy(Object from, int at, Object to, int start, int length);
    /** The first letter of what an array holds, 'L' for objects; 0 for other objects. */
    public static native int elementKind(Object object);
    public static native String className(int number);
    public static native boolean isInstance(Object object, int number);
    public static native Object[] enumValues(int number);
    /** The number of the class above; -1 for Object. */
    public static native int parent(int number);

    /** The enum a constant belongs to, which may have a class of its own. */
    public static Class<?> enumOf(Enum<?> constant) {
        int number = number(constant);
        Class<?> above = Class.of(parent(number));
        return above == Enum.class ? Class.of(number) : above;
    }

    private static int lastHash = 0x2545F491;

    public static int identity(Object object) {
        int hash = hash(object);
        if (hash == 0) {
            int next = lastHash;
            next ^= next << 13;
            next ^= next >>> 17;
            next ^= next << 5;
            lastHash = next;
            hash = (next & 0x7FFFFFFF) == 0 ? 1 : next & 0x7FFFFFFF;
            setHash(object, hash);
        }
        return hash;
    }

    public static Class<?> classOf(int number) {
        return Class.of(number);
    }

    public static boolean isNumber(int number, Object value) {
        return value instanceof Integer i ? i.intValue() == number
            : value instanceof Character c && c.charValue() == number;
    }

    public static void noObject() {
        throw new NullPointerException();
    }

    public static void outOfBounds(int index, int length) {
        throw new ArrayIndexOutOfBoundsException(
            "Index " + index + " out of bounds for length " + length);
    }

    public static void divideByZero() {
        throw new ArithmeticException("/ by zero");
    }

    public static void negativeSize(int size) {
        throw new NegativeArraySizeException(Integer.toString(size));
    }

    public static void notA(Object object, int number) {
        throw new ClassCastException("class " + className(number(object))
            + " cannot be cast to class " + className(number));
    }

    public static void wrongElement(Object object) {
        throw new ArrayStoreException(className(number(object)));
    }

    public static void notInitialized(int number) {
        NoClassDefFoundError error =
            new NoClassDefFoundError("Could not initialize class " + className(number));
        error.initCause(new ExceptionInInitializerError((Throwable) null));
        throw error;
    }

    public static void initializerFailed(Throwable cause) {
        throw cause instanceof Error error ? error : new ExceptionInInitializerError(cause);
    }

    /** The exact remainder of a division, as Java's % gives it. */
    public static double remainder(double x, double y) {
        double left = abs(x), right = abs(y);
        if (!(left < Double.POSITIVE_INFINITY) || !(right > 0)) {
            return Double.NaN;
        }
        if (left < right || right == Double.POSITIVE_INFINITY) {
            return x;
        }
        long a = bits(left), b = bits(right);
        int ea = (int) (a >>> 52), eb = (int) (b >>> 52);
        long ma = a & 0xFFFFFFFFFFFFFL, mb = b & 0xFFFFFFFFFFFFFL;
        if (ea == 0) ea = 1; else ma |= 0x10000000000000L;
        if (eb == 0) eb = 1; else mb |= 0x10000000000000L;
        for (; ea > eb; ea--) {
            if (ma >= mb) ma -= mb;
            ma <<= 1;
        }
        if (ma >= mb) ma -= mb;
        if (ma == 0) {
            return copySign(0, x);
        }
        while (ma < 0x10000000000000L && eb > 1) {
            ma <<= 1;
            eb--;
        }
        long result = ma < 0x10000000000000L ? ma : ma & 0xFFFFFFFFFFFFFL | (long) eb << 52;
        return copySign(ofBits(result), x);
    }
}
