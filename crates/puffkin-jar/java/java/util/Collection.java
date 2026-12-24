package java.util;

import java.util.function.IntFunction;
import java.util.function.Predicate;
import java.util.stream.Stream;

public interface Collection<E> extends Iterable<E> {
    int size();

    boolean isEmpty();

    boolean contains(Object value);

    Object[] toArray();

    <T> T[] toArray(T[] array);

    default <T> T[] toArray(IntFunction<T[]> maker) {
        return toArray(maker.apply(0));
    }

    boolean add(E value);

    boolean remove(Object value);

    boolean containsAll(Collection<?> values);

    boolean addAll(Collection<? extends E> values);

    boolean removeAll(Collection<?> values);

    default boolean removeIf(Predicate<? super E> filter) {
        Objects.requireNonNull(filter);
        boolean changed = false;
        for (Iterator<E> each = iterator(); each.hasNext();) {
            if (filter.test(each.next())) {
                each.remove();
                changed = true;
            }
        }
        return changed;
    }

    boolean retainAll(Collection<?> values);

    void clear();

    boolean equals(Object other);

    int hashCode();

    default Stream<E> stream() {
        return puffkin.Flow.of(this);
    }
}
