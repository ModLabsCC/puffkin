package puffkin;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collection;
import java.util.Collections;
import java.util.Comparator;
import java.util.HashSet;
import java.util.Iterator;
import java.util.List;
import java.util.NoSuchElementException;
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
import java.util.stream.Collector;
import java.util.stream.Stream;

/** A stream that takes its values one by one, when they are asked for. */
public final class Flow<T> implements Stream<T> {
    /** Gives the next value to an action, or tells that there is none. */
    @FunctionalInterface
    interface Source<T> {
        boolean next(Consumer<? super T> action);
    }

    private Source<T> source;
    private boolean isUsed;
    private List<Runnable> closers = new ArrayList<>(0);

    private Flow(Source<T> source) {
        this.source = source;
    }

    public static <T> Stream<T> of(Collection<? extends T> values) {
        return new Flow<>(new Values<>(values));
    }

    public static <T> Stream<T> of(Iterator<? extends T> each) {
        return new Flow<>(action -> {
            if (!each.hasNext()) {
                return false;
            }
            action.accept(each.next());
            return true;
        });
    }

    /** The values of a collection as it is once the first is asked for. */
    private static final class Values<T> implements Source<T> {
        private final Collection<? extends T> values;
        private Iterator<? extends T> each;

        Values(Collection<? extends T> values) {
            this.values = values;
        }

        public boolean next(Consumer<? super T> action) {
            if (each == null) {
                each = values.iterator();
            }
            if (!each.hasNext()) {
                return false;
            }
            action.accept(each.next());
            return true;
        }
    }

    private Source<T> use() {
        if (isUsed) {
            throw new IllegalStateException(
                "stream has already been operated upon or closed");
        }
        isUsed = true;
        return source;
    }

    private <R> Flow<R> then(Source<R> next) {
        Flow<R> flow = new Flow<>(next);
        flow.closers = closers;
        return flow;
    }

    /** All values, once the first one is asked for. */
    private Stream<T> later(Function<List<T>, List<T>> change) {
        Source<T> source = use();
        return then(new Source<>() {
            private Iterator<T> each;

            public boolean next(Consumer<? super T> action) {
                if (each == null) {
                    List<T> values = new ArrayList<>();
                    while (source.next(values::add)) {}
                    each = change.apply(values).iterator();
                }
                if (!each.hasNext()) {
                    return false;
                }
                action.accept(each.next());
                return true;
            }
        });
    }

    public Stream<T> filter(Predicate<? super T> filter) {
        Objects.requireNonNull(filter);
        Source<T> source = use();
        return then(action -> source.next(value -> {
            if (filter.test(value)) {
                action.accept(value);
            }
        }));
    }

    public <R> Stream<R> map(Function<? super T, ? extends R> change) {
        Objects.requireNonNull(change);
        Source<T> source = use();
        return then(action -> source.next(value -> action.accept(change.apply(value))));
    }

    public <R> Stream<R> flatMap(
        Function<? super T, ? extends Stream<? extends R>> change) {
        Objects.requireNonNull(change);
        Source<T> source = use();
        return then(new Source<>() {
            private Iterator<? extends R> inner;
            private Stream<? extends R> open;

            public boolean next(Consumer<? super R> action) {
                while (true) {
                    if (inner != null) {
                        if (inner.hasNext()) {
                            action.accept(inner.next());
                            return true;
                        }
                        inner = null;
                        open.close();
                    }
                    boolean isMore = source.next(value -> {
                        open = change.apply(value);
                        inner = open == null ? null : open.iterator();
                    });
                    if (!isMore) {
                        return false;
                    }
                }
            }
        });
    }

    public Stream<T> peek(Consumer<? super T> look) {
        Objects.requireNonNull(look);
        Source<T> source = use();
        return then(action -> source.next(value -> {
            look.accept(value);
            action.accept(value);
        }));
    }

    public Stream<T> distinct() {
        Source<T> source = use();
        HashSet<T> seen = new HashSet<>();
        return then(action -> source.next(value -> {
            if (seen.add(value)) {
                action.accept(value);
            }
        }));
    }

    public Stream<T> sorted() {
        return sorted(null);
    }

    public Stream<T> sorted(Comparator<? super T> order) {
        return later(values -> {
            values.sort(order);
            return values;
        });
    }

    public Stream<T> limit(long count) {
        if (count < 0) {
            throw new IllegalArgumentException(Long.toString(count));
        }
        Source<T> source = use();
        return then(new Source<>() {
            private long left = count;

            public boolean next(Consumer<? super T> action) {
                return left > 0 && source.next(value -> {
                    left--;
                    action.accept(value);
                });
            }
        });
    }

    public Stream<T> skip(long count) {
        if (count < 0) {
            throw new IllegalArgumentException(Long.toString(count));
        }
        Source<T> source = use();
        return then(new Source<>() {
            private long left = count;

            public boolean next(Consumer<? super T> action) {
                return source.next(value -> {
                    if (left > 0) {
                        left--;
                    } else {
                        action.accept(value);
                    }
                });
            }
        });
    }

    public Stream<T> takeWhile(Predicate<? super T> filter) {
        Objects.requireNonNull(filter);
        Source<T> source = use();
        return then(new Source<>() {
            private boolean isOver;

            public boolean next(Consumer<? super T> action) {
                return !isOver && source.next(value -> {
                    if (filter.test(value)) {
                        action.accept(value);
                    } else {
                        isOver = true;
                    }
                }) && !isOver;
            }
        });
    }

    public Stream<T> dropWhile(Predicate<? super T> filter) {
        Objects.requireNonNull(filter);
        Source<T> source = use();
        return then(new Source<>() {
            private boolean isStarted;

            public boolean next(Consumer<? super T> action) {
                return source.next(value -> {
                    if (isStarted || !filter.test(value)) {
                        isStarted = true;
                        action.accept(value);
                    }
                });
            }
        });
    }

    public void forEach(Consumer<? super T> action) {
        Objects.requireNonNull(action);
        Source<T> source = use();
        while (source.next(action)) {}
    }

    public void forEachOrdered(Consumer<? super T> action) {
        forEach(action);
    }

    private List<T> all() {
        List<T> values = new ArrayList<>();
        forEach(values::add);
        return values;
    }

    public Object[] toArray() {
        return all().toArray();
    }

    public <A> A[] toArray(IntFunction<A[]> maker) {
        List<T> values = all();
        A[] array = maker.apply(values.size());
        for (int i = 0; i < array.length; i++) {
            @SuppressWarnings("unchecked")
            A value = (A) values.get(i);
            array[i] = value;
        }
        return array;
    }

    public List<T> toList() {
        return Collections.unmodifiableList(all());
    }

    public T reduce(T start, BinaryOperator<T> join) {
        Objects.requireNonNull(join);
        return this.<T>reduce(start, join, join);
    }

    public Optional<T> reduce(BinaryOperator<T> join) {
        Objects.requireNonNull(join);
        Iterator<T> each = iterator();
        if (!each.hasNext()) {
            return Optional.empty();
        }
        T result = each.next();
        while (each.hasNext()) {
            result = join.apply(result, each.next());
        }
        return Optional.of(result);
    }

    public <U> U reduce(U start, BiFunction<U, ? super T, U> add, BinaryOperator<U> join) {
        Iterator<T> each = iterator();
        while (each.hasNext()) {
            start = add.apply(start, each.next());
        }
        return start;
    }

    public <R> R collect(
        Supplier<R> make, BiConsumer<R, ? super T> add, BiConsumer<R, R> join) {
        R result = make.get();
        forEach(value -> add.accept(result, value));
        return result;
    }

    public <R, A> R collect(Collector<? super T, A, R> collector) {
        A result = collector.supplier().get();
        BiConsumer<A, ? super T> add = collector.accumulator();
        forEach(value -> add.accept(result, value));
        return collector.finisher().apply(result);
    }

    public Optional<T> min(Comparator<? super T> order) {
        Objects.requireNonNull(order);
        return reduce((a, b) -> order.compare(a, b) <= 0 ? a : b);
    }

    public Optional<T> max(Comparator<? super T> order) {
        Objects.requireNonNull(order);
        return reduce((a, b) -> order.compare(a, b) >= 0 ? a : b);
    }

    public long count() {
        if (source instanceof Values<T> values) {
            use();
            return values.values.size();
        }
        long count = 0;
        for (Iterator<T> each = iterator(); each.hasNext(); count++) {
            each.next();
        }
        return count;
    }

    public boolean anyMatch(Predicate<? super T> filter) {
        Objects.requireNonNull(filter);
        for (Iterator<T> each = iterator(); each.hasNext();) {
            if (filter.test(each.next())) {
                return true;
            }
        }
        return false;
    }

    public boolean allMatch(Predicate<? super T> filter) {
        Objects.requireNonNull(filter);
        for (Iterator<T> each = iterator(); each.hasNext();) {
            if (!filter.test(each.next())) {
                return false;
            }
        }
        return true;
    }

    public boolean noneMatch(Predicate<? super T> filter) {
        return !anyMatch(filter);
    }

    public Optional<T> findFirst() {
        Iterator<T> each = iterator();
        return each.hasNext() ? Optional.of(each.next()) : Optional.empty();
    }

    public Optional<T> findAny() {
        return findFirst();
    }

    public Iterator<T> iterator() {
        Source<T> source = use();
        return new Iterator<>() {
            private T value;
            private boolean isReady;

            public boolean hasNext() {
                while (!isReady) {
                    boolean isMore = source.next(next -> {
                        value = next;
                        isReady = true;
                    });
                    if (!isMore) {
                        return false;
                    }
                }
                return true;
            }

            public T next() {
                if (!hasNext()) {
                    throw new NoSuchElementException();
                }
                isReady = false;
                T next = value;
                value = null;
                return next;
            }
        };
    }

    public Stream<T> onClose(Runnable action) {
        Objects.requireNonNull(action);
        closers.add(action);
        return this;
    }

    public void close() {
        isUsed = true;
        List<Runnable> all = closers;
        closers = new ArrayList<>(0);
        for (Runnable action : all) {
            action.run();
        }
    }
}
