package puffkin.extractor;

import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.util.LinkedHashMap;
import java.util.Map;

/** Reads fields the game doesn't expose. */
final class Reflect {
    private Reflect() {}

    static Field field(Class<?> owner, String name) {
        try {
            Field field = owner.getDeclaredField(name);
            field.setAccessible(true);
            return field;
        } catch (ReflectiveOperationException e) {
            throw new IllegalStateException(e);
        }
    }

    @SuppressWarnings("unchecked")
    static <T> T get(Class<?> owner, String name, Object instance) {
        try {
            return (T) field(owner, name).get(instance);
        } catch (IllegalAccessException e) {
            throw new IllegalStateException(e);
        }
    }

    /** Calls the method of {@code owner} with this name, which must not be overloaded. */
    static Object call(Class<?> owner, String name, Object instance, Object... arguments) {
        for (Method method : owner.getDeclaredMethods()) {
            if (method.getName().equals(name)) {
                method.setAccessible(true);
                try {
                    return method.invoke(instance, arguments);
                } catch (ReflectiveOperationException e) {
                    throw new IllegalStateException(e);
                }
            }
        }
        throw new IllegalStateException(owner + " has no " + name);
    }

    /** The static final fields of {@code owner} that hold a {@code type}, in the order the class declares them. */
    @SuppressWarnings("unchecked")
    static <T> Map<String, T> constants(Class<?> owner, Class<T> type) {
        Map<String, T> constants = new LinkedHashMap<>();
        for (Field field : owner.getDeclaredFields()) {
            int modifiers = field.getModifiers();
            if (Modifier.isStatic(modifiers) && Modifier.isFinal(modifiers) && type.isAssignableFrom(field.getType())) {
                constants.put(field.getName(), get(owner, field.getName(), null));
            }
        }
        return constants;
    }
}
