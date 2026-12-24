package java.util.stream;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.Comparator;
import java.util.Iterator;
import java.util.List;
import java.util.Objects;
import java.util.Optional;
import java.util.function.BiConsumer;
import java.util.function.BiFunction;
import java.util.function.BinaryOperator;
import java.util.function.Consumer;
import java.util.function.Function;
import java.util.function.IntFunction;
import java.util.function.Predicate;
import java.util.function.Supplier;
import java.util.function.UnaryOperator;
import puffkin.Flow;

public interface Stream<T> extends BaseStream<T, Stream<T>> {
    Stream<T> filter(Predicate<? super T> filter);

    <R> Stream<R> map(Function<? super T, ? extends R> change);

    <R> Stream<R> flatMap(Function<? super T, ? extends Stream<? extends R>> change);

    Stream<T> distinct();

    Stream<T> sorted();

    Stream<T> sorted(Comparator<? super T> order);

    Stream<T> peek(Consumer<? super T> look);

    Stream<T> limit(long count);

    Stream<T> skip(long count);

    default Stream<T> takeWhile(Predicate<? super T> filter) {
        throw new UnsupportedOperationException();
    }

    default Stream<T> dropWhile(Predicate<? super T> filter) {
        throw new UnsupportedOperationException();
    }

    void forEach(Consumer<? super T> action);

    void forEachOrdered(Consumer<? super T> action);

    Object[] toArray();

    <A> A[] toArray(IntFunction<A[]> maker);

    T reduce(T start, BinaryOperator<T> join);

    Optional<T> reduce(BinaryOperator<T> join);

    <U> U reduce(U start, BiFunction<U, ? super T, U> add, BinaryOperator<U> join);

    <R> R collect(Supplier<R> make, BiConsumer<R, ? super T> add, BiConsumer<R, R> join);

    <R, A> R collect(Collector<? super T, A, R> collector);

    default List<T> toList() {
        throw new UnsupportedOperationException();
    }

    Optional<T> min(Comparator<? super T> order);

    Optional<T> max(Comparator<? super T> order);

    long count();

    boolean anyMatch(Predicate<? super T> filter);

    boolean allMatch(Predicate<? super T> filter);

    boolean noneMatch(Predicate<? super T> filter);

    Optional<T> findFirst();

    Optional<T> findAny();

    static <T> Stream<T> empty() {
        return Flow.of(Collections.<T>emptyList());
    }

    static <T> Stream<T> of(T value) {
        return Flow.of(Collections.singletonList(value));
    }

    static <T> Stream<T> ofNullable(T value) {
        return value == null ? empty() : of(value);
    }

    @SafeVarargs
    static <T> Stream<T> of(T... values) {
        return Flow.of(Arrays.asList(values));
    }

    static <T> Stream<T> concat(Stream<? extends T> first, Stream<? extends T> second) {
        Iterator<? extends T> a = first.iterator(), b = second.iterator();
        return Flow.of(new Iterator<T>() {
            public boolean hasNext() {
                return a.hasNext() || b.hasNext();
            }

            public T next() {
                return a.hasNext() ? a.next() : b.next();
            }
        }).onClose(first::close).onClose(second::close);
    }

    static <T> Stream<T> iterate(T start, UnaryOperator<T> next) {
        return iterate(start, value -> true, Objects.requireNonNull(next));
    }

    static <T> Stream<T> iterate(
        T start, Predicate<? super T> filter, UnaryOperator<T> next) {
        Objects.requireNonNull(next);
        Objects.requireNonNull(filter);
        return Flow.of(new Iterator<T>() {
            private T value;
            private boolean isStarted, isReady, isOver;

            public boolean hasNext() {
                if (!isReady && !isOver) {
                    value = isStarted ? next.apply(value) : start;
                    isStarted = isReady = true;
                    isOver = !filter.test(value);
                }
                return !isOver;
            }

            public T next() {
                hasNext();
                isReady = false;
                return value;
            }
        });
    }

    static <T> Stream<T> generate(Supplier<? extends T> make) {
        Objects.requireNonNull(make);
        return Flow.of(new Iterator<T>() {
            public boolean hasNext() {
                return true;
            }

            public T next() {
                return make.get();
            }
        });
    }
}
