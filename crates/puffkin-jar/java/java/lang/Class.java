package java.lang;

import puffkin.Vm;

public final class Class<T> implements java.io.Serializable {
    private static Class<?>[] made = new Class<?>[64];

    private final int number;
    private T[] constants;

    private Class(int number) {
        this.number = number;
    }

    /** The one object for the class with a number. */
    public static Class<?> of(int number) {
        if (number >= made.length) {
            Class<?>[] more = new Class<?>[number + 64];
            Vm.copy(made, 0, more, 0, made.length);
            made = more;
        }
        Class<?> found = made[number];
        if (found == null) {
            found = made[number] = new Class<>(number);
        }
        return found;
    }

    public String getName() {
        return Vm.className(number);
    }

    public String getSimpleName() {
        String name = getName();
        if (name.charAt(0) == '[') {
            return arrayName(name);
        }
        int start = Math.max(name.lastIndexOf('.'), name.lastIndexOf('$')) + 1;
        while (start < name.length() && Character.isDigit(name.charAt(start))) {
            start++;
        }
        return name.substring(start);
    }

    private static String arrayName(String name) {
        int size = name.lastIndexOf('[') + 1;
        String element = switch (name.charAt(size)) {
            case 'Z' -> "boolean";
            case 'B' -> "byte";
            case 'C' -> "char";
            case 'S' -> "short";
            case 'I' -> "int";
            case 'J' -> "long";
            case 'F' -> "float";
            case 'D' -> "double";
            default -> {
                int start = Math.max(name.lastIndexOf('.'), name.lastIndexOf('$'));
                yield name.substring(Math.max(start, size) + 1, name.length() - 1);
            }
        };
        return element + "[]".repeat(size);
    }

    /** Java leaves assertions off unless it is started with an option. */
    public boolean desiredAssertionStatus() {
        return false;
    }

    public boolean isInstance(Object object) {
        return Vm.isInstance(object, number);
    }

    @SuppressWarnings("unchecked")
    public T cast(Object object) {
        if (object != null && !isInstance(object)) {
            throw new ClassCastException(
                "Cannot cast " + object.getClass().getName() + " to " + getName());
        }
        return (T) object;
    }

    /** The constants of an enum, shared; null for other classes. */
    @SuppressWarnings("unchecked")
    T[] constants() {
        if (constants == null) {
            constants = (T[]) Vm.enumValues(number);
        }
        return constants;
    }

    public T[] getEnumConstants() {
        T[] all = constants();
        return all == null ? null : all.clone();
    }
}
