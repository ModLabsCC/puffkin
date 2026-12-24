package java.util;

import java.util.function.IntFunction;
import java.util.stream.Stream;
import puffkin.Vm;

public final class Arrays {
    private Arrays() {}

    private static void checkRange(int start, int end, int length) {
        if (start > end) {
            throw new IllegalArgumentException("fromIndex(" + start + ") > toIndex(" + end + ")");
        }
        if (start < 0) {
            throw new ArrayIndexOutOfBoundsException(start);
        }
        if (end > length) {
            throw new ArrayIndexOutOfBoundsException(end);
        }
    }

    private static void checkCopy(int start, int end, int length) {
        if (start > end) {
            throw new IllegalArgumentException(start + " > " + end);
        }
        if (start < 0 || start > length) {
            throw new ArrayIndexOutOfBoundsException(
                "Array index out of range: " + (start < 0 ? start : length - start));
        }
    }

    @SuppressWarnings("unchecked")
    public static <T> T[] copyOf(T[] values, int length) {
        if (length < 0) {
            throw new NegativeArraySizeException(Integer.toString(length));
        }
        Object[] copy = Vm.newArray(Vm.number(values), length);
        Vm.copy(values, 0, copy, 0, Math.min(length, values.length));
        return (T[]) copy;
    }

    @SuppressWarnings("unchecked")
    public static <T> T[] copyOfRange(T[] values, int start, int end) {
        checkCopy(start, end, values.length);
        Object[] copy = Vm.newArray(Vm.number(values), end - start);
        Vm.copy(values, start, copy, 0, Math.min(end, values.length) - start);
        return (T[]) copy;
    }

    public static void fill(Object[] values, Object value) {
        for (int i = 0; i < values.length; i++) {
            values[i] = value;
        }
    }

    public static void fill(Object[] values, int start, int end, Object value) {
        checkRange(start, end, values.length);
        for (int i = start; i < end; i++) {
            values[i] = value;
        }
    }

    public static <T> void setAll(T[] values, IntFunction<? extends T> make) {
        Objects.requireNonNull(make);
        for (int i = 0; i < values.length; i++) {
            values[i] = make.apply(i);
        }
    }

    public static boolean equals(Object[] a, Object[] b) {
        if (a == b) {
            return true;
        }
        if (a == null || b == null || a.length != b.length) {
            return false;
        }
        for (int i = 0; i < a.length; i++) {
            if (!Objects.equals(a[i], b[i])) {
                return false;
            }
        }
        return true;
    }

    public static int hashCode(Object[] values) {
        if (values == null) {
            return 0;
        }
        int hash = 1;
        for (Object value : values) {
            hash = 31 * hash + Objects.hashCode(value);
        }
        return hash;
    }

    public static String toString(Object[] values) {
        if (values == null) {
            return "null";
        }
        StringBuilder text = new StringBuilder("[");
        for (int i = 0; i < values.length; i++) {
            text.append(i == 0 ? "" : ", ").append(values[i]);
        }
        return text.append(']').toString();
    }

    public static void sort(Object[] values) {
        sort(values, null);
    }

    public static <T> void sort(T[] values, Comparator<? super T> order) {
        sort(values, 0, values.length, order);
    }

    public static void sort(Object[] values, int start, int end) {
        sort(values, start, end, null);
    }

    /** Merges ever longer sorted runs, which keeps equal values in their order. */
    @SuppressWarnings("unchecked")
    public static <T> void sort(T[] values, int start, int end, Comparator<? super T> order) {
        checkRange(start, end, values.length);
        Comparator<Object> by = order == null
            ? (Comparator<Object>) (Comparator<?>) Collections.Natural.INSTANCE
            : (Comparator<Object>) order;
        int count = end - start;
        Object[] from = new Object[count], to = new Object[count];
        Vm.copy(values, start, from, 0, count);
        for (int size = 1; size < count; size *= 2) {
            for (int left = 0; left < count; left += 2 * size) {
                int middle = Math.min(left + size, count), last = Math.min(middle + size, count);
                int a = left, b = middle;
                for (int i = left; i < last; i++) {
                    boolean isFirst = b >= last || a < middle && by.compare(from[a], from[b]) <= 0;
                    to[i] = isFirst ? from[a++] : from[b++];
                }
            }
            Object[] done = from;
            from = to;
            to = done;
        }
        Vm.copy(from, 0, values, start, count);
    }

    public static <T> Stream<T> stream(T[] values) {
        return Stream.of(values);
    }

    @SafeVarargs
    public static <T> List<T> asList(T... values) {
        return new ArrayView<>(Objects.requireNonNull(values));
    }

    private static final class ArrayView<E> extends AbstractList<E>
        implements RandomAccess, java.io.Serializable {
        private final E[] values;

        ArrayView(E[] values) {
            this.values = values;
        }

        public int size() {
            return values.length;
        }

        public E get(int index) {
            return values[index];
        }

        public E set(int index, E value) {
            E old = values[index];
            values[index] = value;
            return old;
        }

        public void sort(Comparator<? super E> order) {
            Arrays.sort(values, order);
        }
    }

    public static boolean[] copyOf(boolean[] values, int length) {
        boolean[] copy = new boolean[length];
        Vm.copy(values, 0, copy, 0, Math.min(length, values.length));
        return copy;
    }

    public static boolean[] copyOfRange(boolean[] values, int start, int end) {
        checkCopy(start, end, values.length);
        boolean[] copy = new boolean[end - start];
        Vm.copy(values, start, copy, 0, Math.min(end, values.length) - start);
        return copy;
    }

    public static void fill(boolean[] values, boolean value) {
        for (int i = 0; i < values.length; i++) {
            values[i] = value;
        }
    }

    public static void fill(boolean[] values, int start, int end, boolean value) {
        checkRange(start, end, values.length);
        for (int i = start; i < end; i++) {
            values[i] = value;
        }
    }

    public static boolean equals(boolean[] a, boolean[] b) {
        if (a == b) {
            return true;
        }
        if (a == null || b == null || a.length != b.length) {
            return false;
        }
        for (int i = 0; i < a.length; i++) {
            if (a[i] != b[i]) {
                return false;
            }
        }
        return true;
    }

    public static int hashCode(boolean[] values) {
        if (values == null) {
            return 0;
        }
        int hash = 1;
        for (boolean value : values) {
            hash = 31 * hash + Boolean.hashCode(value);
        }
        return hash;
    }

    public static String toString(boolean[] values) {
        if (values == null) {
            return "null";
        }
        StringBuilder text = new StringBuilder("[");
        for (int i = 0; i < values.length; i++) {
            text.append(i == 0 ? "" : ", ").append(values[i]);
        }
        return text.append(']').toString();
    }

    public static byte[] copyOf(byte[] values, int length) {
        byte[] copy = new byte[length];
        Vm.copy(values, 0, copy, 0, Math.min(length, values.length));
        return copy;
    }

    public static byte[] copyOfRange(byte[] values, int start, int end) {
        checkCopy(start, end, values.length);
        byte[] copy = new byte[end - start];
        Vm.copy(values, start, copy, 0, Math.min(end, values.length) - start);
        return copy;
    }

    public static void fill(byte[] values, byte value) {
        for (int i = 0; i < values.length; i++) {
            values[i] = value;
        }
    }

    public static void fill(byte[] values, int start, int end, byte value) {
        checkRange(start, end, values.length);
        for (int i = start; i < end; i++) {
            values[i] = value;
        }
    }

    public static boolean equals(byte[] a, byte[] b) {
        if (a == b) {
            return true;
        }
        if (a == null || b == null || a.length != b.length) {
            return false;
        }
        for (int i = 0; i < a.length; i++) {
            if (a[i] != b[i]) {
                return false;
            }
        }
        return true;
    }

    public static int hashCode(byte[] values) {
        if (values == null) {
            return 0;
        }
        int hash = 1;
        for (byte value : values) {
            hash = 31 * hash + Byte.hashCode(value);
        }
        return hash;
    }

    public static String toString(byte[] values) {
        if (values == null) {
            return "null";
        }
        StringBuilder text = new StringBuilder("[");
        for (int i = 0; i < values.length; i++) {
            text.append(i == 0 ? "" : ", ").append(values[i]);
        }
        return text.append(']').toString();
    }

    public static void sort(byte[] values) {
        sort(values, 0, values.length);
    }

    public static void sort(byte[] values, int start, int end) {
        checkRange(start, end, values.length);
        int count = end - start;
        for (int i = count / 2 - 1; i >= 0; i--) {
            sink(values, start, i, count);
        }
        for (int i = count - 1; i > 0; i--) {
            byte value = values[start];
            values[start] = values[start + i];
            values[start + i] = value;
            sink(values, start, 0, i);
        }
    }

    private static void sink(byte[] values, int start, int at, int count) {
        byte value = values[start + at];
        while (at * 2 + 1 < count) {
            int child = at * 2 + 1;
            if (child + 1 < count && values[start + child] < values[start + child + 1]) {
                child++;
            }
            if (!(value < values[start + child])) {
                break;
            }
            values[start + at] = values[start + child];
            at = child;
        }
        values[start + at] = value;
    }

    public static char[] copyOf(char[] values, int length) {
        char[] copy = new char[length];
        Vm.copy(values, 0, copy, 0, Math.min(length, values.length));
        return copy;
    }

    public static char[] copyOfRange(char[] values, int start, int end) {
        checkCopy(start, end, values.length);
        char[] copy = new char[end - start];
        Vm.copy(values, start, copy, 0, Math.min(end, values.length) - start);
        return copy;
    }

    public static void fill(char[] values, char value) {
        for (int i = 0; i < values.length; i++) {
            values[i] = value;
        }
    }

    public static void fill(char[] values, int start, int end, char value) {
        checkRange(start, end, values.length);
        for (int i = start; i < end; i++) {
            values[i] = value;
        }
    }

    public static boolean equals(char[] a, char[] b) {
        if (a == b) {
            return true;
        }
        if (a == null || b == null || a.length != b.length) {
            return false;
        }
        for (int i = 0; i < a.length; i++) {
            if (a[i] != b[i]) {
                return false;
            }
        }
        return true;
    }

    public static int hashCode(char[] values) {
        if (values == null) {
            return 0;
        }
        int hash = 1;
        for (char value : values) {
            hash = 31 * hash + Character.hashCode(value);
        }
        return hash;
    }

    public static String toString(char[] values) {
        if (values == null) {
            return "null";
        }
        StringBuilder text = new StringBuilder("[");
        for (int i = 0; i < values.length; i++) {
            text.append(i == 0 ? "" : ", ").append(values[i]);
        }
        return text.append(']').toString();
    }

    public static void sort(char[] values) {
        sort(values, 0, values.length);
    }

    public static void sort(char[] values, int start, int end) {
        checkRange(start, end, values.length);
        int count = end - start;
        for (int i = count / 2 - 1; i >= 0; i--) {
            sink(values, start, i, count);
        }
        for (int i = count - 1; i > 0; i--) {
            char value = values[start];
            values[start] = values[start + i];
            values[start + i] = value;
            sink(values, start, 0, i);
        }
    }

    private static void sink(char[] values, int start, int at, int count) {
        char value = values[start + at];
        while (at * 2 + 1 < count) {
            int child = at * 2 + 1;
            if (child + 1 < count && values[start + child] < values[start + child + 1]) {
                child++;
            }
            if (!(value < values[start + child])) {
                break;
            }
            values[start + at] = values[start + child];
            at = child;
        }
        values[start + at] = value;
    }

    public static short[] copyOf(short[] values, int length) {
        short[] copy = new short[length];
        Vm.copy(values, 0, copy, 0, Math.min(length, values.length));
        return copy;
    }

    public static short[] copyOfRange(short[] values, int start, int end) {
        checkCopy(start, end, values.length);
        short[] copy = new short[end - start];
        Vm.copy(values, start, copy, 0, Math.min(end, values.length) - start);
        return copy;
    }

    public static void fill(short[] values, short value) {
        for (int i = 0; i < values.length; i++) {
            values[i] = value;
        }
    }

    public static void fill(short[] values, int start, int end, short value) {
        checkRange(start, end, values.length);
        for (int i = start; i < end; i++) {
            values[i] = value;
        }
    }

    public static boolean equals(short[] a, short[] b) {
        if (a == b) {
            return true;
        }
        if (a == null || b == null || a.length != b.length) {
            return false;
        }
        for (int i = 0; i < a.length; i++) {
            if (a[i] != b[i]) {
                return false;
            }
        }
        return true;
    }

    public static int hashCode(short[] values) {
        if (values == null) {
            return 0;
        }
        int hash = 1;
        for (short value : values) {
            hash = 31 * hash + Short.hashCode(value);
        }
        return hash;
    }

    public static String toString(short[] values) {
        if (values == null) {
            return "null";
        }
        StringBuilder text = new StringBuilder("[");
        for (int i = 0; i < values.length; i++) {
            text.append(i == 0 ? "" : ", ").append(values[i]);
        }
        return text.append(']').toString();
    }

    public static void sort(short[] values) {
        sort(values, 0, values.length);
    }

    public static void sort(short[] values, int start, int end) {
        checkRange(start, end, values.length);
        int count = end - start;
        for (int i = count / 2 - 1; i >= 0; i--) {
            sink(values, start, i, count);
        }
        for (int i = count - 1; i > 0; i--) {
            short value = values[start];
            values[start] = values[start + i];
            values[start + i] = value;
            sink(values, start, 0, i);
        }
    }

    private static void sink(short[] values, int start, int at, int count) {
        short value = values[start + at];
        while (at * 2 + 1 < count) {
            int child = at * 2 + 1;
            if (child + 1 < count && values[start + child] < values[start + child + 1]) {
                child++;
            }
            if (!(value < values[start + child])) {
                break;
            }
            values[start + at] = values[start + child];
            at = child;
        }
        values[start + at] = value;
    }

    public static int[] copyOf(int[] values, int length) {
        int[] copy = new int[length];
        Vm.copy(values, 0, copy, 0, Math.min(length, values.length));
        return copy;
    }

    public static int[] copyOfRange(int[] values, int start, int end) {
        checkCopy(start, end, values.length);
        int[] copy = new int[end - start];
        Vm.copy(values, start, copy, 0, Math.min(end, values.length) - start);
        return copy;
    }

    public static void fill(int[] values, int value) {
        for (int i = 0; i < values.length; i++) {
            values[i] = value;
        }
    }

    public static void fill(int[] values, int start, int end, int value) {
        checkRange(start, end, values.length);
        for (int i = start; i < end; i++) {
            values[i] = value;
        }
    }

    public static boolean equals(int[] a, int[] b) {
        if (a == b) {
            return true;
        }
        if (a == null || b == null || a.length != b.length) {
            return false;
        }
        for (int i = 0; i < a.length; i++) {
            if (a[i] != b[i]) {
                return false;
            }
        }
        return true;
    }

    public static int hashCode(int[] values) {
        if (values == null) {
            return 0;
        }
        int hash = 1;
        for (int value : values) {
            hash = 31 * hash + Integer.hashCode(value);
        }
        return hash;
    }

    public static String toString(int[] values) {
        if (values == null) {
            return "null";
        }
        StringBuilder text = new StringBuilder("[");
        for (int i = 0; i < values.length; i++) {
            text.append(i == 0 ? "" : ", ").append(values[i]);
        }
        return text.append(']').toString();
    }

    public static void sort(int[] values) {
        sort(values, 0, values.length);
    }

    public static void sort(int[] values, int start, int end) {
        checkRange(start, end, values.length);
        int count = end - start;
        for (int i = count / 2 - 1; i >= 0; i--) {
            sink(values, start, i, count);
        }
        for (int i = count - 1; i > 0; i--) {
            int value = values[start];
            values[start] = values[start + i];
            values[start + i] = value;
            sink(values, start, 0, i);
        }
    }

    private static void sink(int[] values, int start, int at, int count) {
        int value = values[start + at];
        while (at * 2 + 1 < count) {
            int child = at * 2 + 1;
            if (child + 1 < count && values[start + child] < values[start + child + 1]) {
                child++;
            }
            if (!(value < values[start + child])) {
                break;
            }
            values[start + at] = values[start + child];
            at = child;
        }
        values[start + at] = value;
    }

    public static long[] copyOf(long[] values, int length) {
        long[] copy = new long[length];
        Vm.copy(values, 0, copy, 0, Math.min(length, values.length));
        return copy;
    }

    public static long[] copyOfRange(long[] values, int start, int end) {
        checkCopy(start, end, values.length);
        long[] copy = new long[end - start];
        Vm.copy(values, start, copy, 0, Math.min(end, values.length) - start);
        return copy;
    }

    public static void fill(long[] values, long value) {
        for (int i = 0; i < values.length; i++) {
            values[i] = value;
        }
    }

    public static void fill(long[] values, int start, int end, long value) {
        checkRange(start, end, values.length);
        for (int i = start; i < end; i++) {
            values[i] = value;
        }
    }

    public static boolean equals(long[] a, long[] b) {
        if (a == b) {
            return true;
        }
        if (a == null || b == null || a.length != b.length) {
            return false;
        }
        for (int i = 0; i < a.length; i++) {
            if (a[i] != b[i]) {
                return false;
            }
        }
        return true;
    }

    public static int hashCode(long[] values) {
        if (values == null) {
            return 0;
        }
        int hash = 1;
        for (long value : values) {
            hash = 31 * hash + Long.hashCode(value);
        }
        return hash;
    }

    public static String toString(long[] values) {
        if (values == null) {
            return "null";
        }
        StringBuilder text = new StringBuilder("[");
        for (int i = 0; i < values.length; i++) {
            text.append(i == 0 ? "" : ", ").append(values[i]);
        }
        return text.append(']').toString();
    }

    public static void sort(long[] values) {
        sort(values, 0, values.length);
    }

    public static void sort(long[] values, int start, int end) {
        checkRange(start, end, values.length);
        int count = end - start;
        for (int i = count / 2 - 1; i >= 0; i--) {
            sink(values, start, i, count);
        }
        for (int i = count - 1; i > 0; i--) {
            long value = values[start];
            values[start] = values[start + i];
            values[start + i] = value;
            sink(values, start, 0, i);
        }
    }

    private static void sink(long[] values, int start, int at, int count) {
        long value = values[start + at];
        while (at * 2 + 1 < count) {
            int child = at * 2 + 1;
            if (child + 1 < count && values[start + child] < values[start + child + 1]) {
                child++;
            }
            if (!(value < values[start + child])) {
                break;
            }
            values[start + at] = values[start + child];
            at = child;
        }
        values[start + at] = value;
    }

    public static float[] copyOf(float[] values, int length) {
        float[] copy = new float[length];
        Vm.copy(values, 0, copy, 0, Math.min(length, values.length));
        return copy;
    }

    public static float[] copyOfRange(float[] values, int start, int end) {
        checkCopy(start, end, values.length);
        float[] copy = new float[end - start];
        Vm.copy(values, start, copy, 0, Math.min(end, values.length) - start);
        return copy;
    }

    public static void fill(float[] values, float value) {
        for (int i = 0; i < values.length; i++) {
            values[i] = value;
        }
    }

    public static void fill(float[] values, int start, int end, float value) {
        checkRange(start, end, values.length);
        for (int i = start; i < end; i++) {
            values[i] = value;
        }
    }

    public static boolean equals(float[] a, float[] b) {
        if (a == b) {
            return true;
        }
        if (a == null || b == null || a.length != b.length) {
            return false;
        }
        for (int i = 0; i < a.length; i++) {
            if (Float.compare(a[i], b[i]) != 0) {
                return false;
            }
        }
        return true;
    }

    public static int hashCode(float[] values) {
        if (values == null) {
            return 0;
        }
        int hash = 1;
        for (float value : values) {
            hash = 31 * hash + Float.hashCode(value);
        }
        return hash;
    }

    public static String toString(float[] values) {
        if (values == null) {
            return "null";
        }
        StringBuilder text = new StringBuilder("[");
        for (int i = 0; i < values.length; i++) {
            text.append(i == 0 ? "" : ", ").append(values[i]);
        }
        return text.append(']').toString();
    }

    public static void sort(float[] values) {
        sort(values, 0, values.length);
    }

    public static void sort(float[] values, int start, int end) {
        checkRange(start, end, values.length);
        int count = end - start;
        for (int i = count / 2 - 1; i >= 0; i--) {
            sink(values, start, i, count);
        }
        for (int i = count - 1; i > 0; i--) {
            float value = values[start];
            values[start] = values[start + i];
            values[start + i] = value;
            sink(values, start, 0, i);
        }
    }

    private static void sink(float[] values, int start, int at, int count) {
        float value = values[start + at];
        while (at * 2 + 1 < count) {
            int child = at * 2 + 1;
            if (child + 1 < count && Float.compare(values[start + child], values[start + child + 1]) < 0) {
                child++;
            }
            if (!(Float.compare(value, values[start + child]) < 0)) {
                break;
            }
            values[start + at] = values[start + child];
            at = child;
        }
        values[start + at] = value;
    }

    public static double[] copyOf(double[] values, int length) {
        double[] copy = new double[length];
        Vm.copy(values, 0, copy, 0, Math.min(length, values.length));
        return copy;
    }

    public static double[] copyOfRange(double[] values, int start, int end) {
        checkCopy(start, end, values.length);
        double[] copy = new double[end - start];
        Vm.copy(values, start, copy, 0, Math.min(end, values.length) - start);
        return copy;
    }

    public static void fill(double[] values, double value) {
        for (int i = 0; i < values.length; i++) {
            values[i] = value;
        }
    }

    public static void fill(double[] values, int start, int end, double value) {
        checkRange(start, end, values.length);
        for (int i = start; i < end; i++) {
            values[i] = value;
        }
    }

    public static boolean equals(double[] a, double[] b) {
        if (a == b) {
            return true;
        }
        if (a == null || b == null || a.length != b.length) {
            return false;
        }
        for (int i = 0; i < a.length; i++) {
            if (Double.compare(a[i], b[i]) != 0) {
                return false;
            }
        }
        return true;
    }

    public static int hashCode(double[] values) {
        if (values == null) {
            return 0;
        }
        int hash = 1;
        for (double value : values) {
            hash = 31 * hash + Double.hashCode(value);
        }
        return hash;
    }

    public static String toString(double[] values) {
        if (values == null) {
            return "null";
        }
        StringBuilder text = new StringBuilder("[");
        for (int i = 0; i < values.length; i++) {
            text.append(i == 0 ? "" : ", ").append(values[i]);
        }
        return text.append(']').toString();
    }

    public static void sort(double[] values) {
        sort(values, 0, values.length);
    }

    public static void sort(double[] values, int start, int end) {
        checkRange(start, end, values.length);
        int count = end - start;
        for (int i = count / 2 - 1; i >= 0; i--) {
            sink(values, start, i, count);
        }
        for (int i = count - 1; i > 0; i--) {
            double value = values[start];
            values[start] = values[start + i];
            values[start + i] = value;
            sink(values, start, 0, i);
        }
    }

    private static void sink(double[] values, int start, int at, int count) {
        double value = values[start + at];
        while (at * 2 + 1 < count) {
            int child = at * 2 + 1;
            if (child + 1 < count && Double.compare(values[start + child], values[start + child + 1]) < 0) {
                child++;
            }
            if (!(Double.compare(value, values[start + child]) < 0)) {
                break;
            }
            values[start + at] = values[start + child];
            at = child;
        }
        values[start + at] = value;
    }
}
