package java.util;

public interface Set<E> extends Collection<E> {
    boolean equals(Object other);

    int hashCode();

    static <E> Set<E> of() {
        return Fixed.set();
    }

    static <E> Set<E> of(E v1) {
        return Fixed.set(v1);
    }

    static <E> Set<E> of(E v1, E v2) {
        return Fixed.set(v1, v2);
    }

    static <E> Set<E> of(E v1, E v2, E v3) {
        return Fixed.set(v1, v2, v3);
    }

    static <E> Set<E> of(E v1, E v2, E v3, E v4) {
        return Fixed.set(v1, v2, v3, v4);
    }

    static <E> Set<E> of(E v1, E v2, E v3, E v4, E v5) {
        return Fixed.set(v1, v2, v3, v4, v5);
    }

    static <E> Set<E> of(E v1, E v2, E v3, E v4, E v5, E v6) {
        return Fixed.set(v1, v2, v3, v4, v5, v6);
    }

    static <E> Set<E> of(E v1, E v2, E v3, E v4, E v5, E v6, E v7) {
        return Fixed.set(v1, v2, v3, v4, v5, v6, v7);
    }

    static <E> Set<E> of(E v1, E v2, E v3, E v4, E v5, E v6, E v7, E v8) {
        return Fixed.set(v1, v2, v3, v4, v5, v6, v7, v8);
    }

    static <E> Set<E> of(E v1, E v2, E v3, E v4, E v5, E v6, E v7, E v8, E v9) {
        return Fixed.set(v1, v2, v3, v4, v5, v6, v7, v8, v9);
    }

    static <E> Set<E> of(E v1, E v2, E v3, E v4, E v5, E v6, E v7, E v8, E v9, E v10) {
        return Fixed.set(v1, v2, v3, v4, v5, v6, v7, v8, v9, v10);
    }

    @SafeVarargs
    static <E> Set<E> of(E... values) {
        return Fixed.set(values.clone());
    }

    @SuppressWarnings("unchecked")
    static <E> Set<E> copyOf(Collection<? extends E> values) {
        if (values instanceof Fixed.FixedSet) {
            return (Set<E>) values;
        }
        return (Set<E>) Fixed.set(new HashSet<>(values).toArray());
    }
}
