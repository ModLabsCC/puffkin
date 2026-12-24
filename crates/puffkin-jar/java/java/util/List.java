package java.util;

import java.util.function.UnaryOperator;

public interface List<E> extends Collection<E> {
    boolean equals(Object other);

    int hashCode();

    boolean addAll(int index, Collection<? extends E> values);

    default void replaceAll(UnaryOperator<E> change) {
        Objects.requireNonNull(change);
        for (ListIterator<E> each = listIterator(); each.hasNext();) {
            each.set(change.apply(each.next()));
        }
    }

    @SuppressWarnings("unchecked")
    default void sort(Comparator<? super E> order) {
        Object[] values = toArray();
        Arrays.sort(values, (Comparator<Object>) order);
        ListIterator<E> each = listIterator();
        for (Object value : values) {
            each.next();
            each.set((E) value);
        }
    }

    E get(int index);

    E set(int index, E value);

    void add(int index, E value);

    E remove(int index);

    int indexOf(Object value);

    int lastIndexOf(Object value);

    ListIterator<E> listIterator();

    ListIterator<E> listIterator(int index);

    List<E> subList(int start, int end);

    default void addFirst(E value) {
        add(0, value);
    }

    default void addLast(E value) {
        add(value);
    }

    default E getFirst() {
        if (isEmpty()) {
            throw new NoSuchElementException();
        }
        return get(0);
    }

    default E getLast() {
        if (isEmpty()) {
            throw new NoSuchElementException();
        }
        return get(size() - 1);
    }

    default E removeFirst() {
        if (isEmpty()) {
            throw new NoSuchElementException();
        }
        return remove(0);
    }

    default E removeLast() {
        if (isEmpty()) {
            throw new NoSuchElementException();
        }
        return remove(size() - 1);
    }

    static <E> List<E> of() {
        return Fixed.list();
    }

    static <E> List<E> of(E v1) {
        return Fixed.list(v1);
    }

    static <E> List<E> of(E v1, E v2) {
        return Fixed.list(v1, v2);
    }

    static <E> List<E> of(E v1, E v2, E v3) {
        return Fixed.list(v1, v2, v3);
    }

    static <E> List<E> of(E v1, E v2, E v3, E v4) {
        return Fixed.list(v1, v2, v3, v4);
    }

    static <E> List<E> of(E v1, E v2, E v3, E v4, E v5) {
        return Fixed.list(v1, v2, v3, v4, v5);
    }

    static <E> List<E> of(E v1, E v2, E v3, E v4, E v5, E v6) {
        return Fixed.list(v1, v2, v3, v4, v5, v6);
    }

    static <E> List<E> of(E v1, E v2, E v3, E v4, E v5, E v6, E v7) {
        return Fixed.list(v1, v2, v3, v4, v5, v6, v7);
    }

    static <E> List<E> of(E v1, E v2, E v3, E v4, E v5, E v6, E v7, E v8) {
        return Fixed.list(v1, v2, v3, v4, v5, v6, v7, v8);
    }

    static <E> List<E> of(E v1, E v2, E v3, E v4, E v5, E v6, E v7, E v8, E v9) {
        return Fixed.list(v1, v2, v3, v4, v5, v6, v7, v8, v9);
    }

    static <E> List<E> of(E v1, E v2, E v3, E v4, E v5, E v6, E v7, E v8, E v9, E v10) {
        return Fixed.list(v1, v2, v3, v4, v5, v6, v7, v8, v9, v10);
    }

    @SafeVarargs
    static <E> List<E> of(E... values) {
        return Fixed.list(values.clone());
    }

    @SuppressWarnings("unchecked")
    static <E> List<E> copyOf(Collection<? extends E> values) {
        if (values instanceof Fixed.FixedList<?> list && !list.hasNull) {
            return (List<E>) values;
        }
        return (List<E>) Fixed.list(values.toArray());
    }
}
