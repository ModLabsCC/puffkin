package java.util.stream;

import java.util.ArrayList;
import java.util.Collection;
import java.util.Collections;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Set;
import java.util.StringJoiner;
import java.util.function.BiConsumer;
import java.util.function.BinaryOperator;
import java.util.function.Function;
import java.util.function.Predicate;
import java.util.function.Supplier;

public final class Collectors {
    private Collectors() {}

    private record Made<T, A, R>(
        Supplier<A> supplier, BiConsumer<A, T> accumulator, BinaryOperator<A> combiner,
        Function<A, R> finisher) implements Collector<T, A, R> {}

    public static <T, C extends Collection<T>> Collector<T, ?, C> toCollection(Supplier<C> make) {
        return new Made<T, C, C>(make, Collection::add, (a, b) -> {
            a.addAll(b);
            return a;
        }, Function.identity());
    }

    public static <T> Collector<T, ?, List<T>> toList() {
        return toCollection(ArrayList::new);
    }

    public static <T> Collector<T, ?, Set<T>> toSet() {
        return toCollection(HashSet::new);
    }

    @SuppressWarnings("unchecked")
    public static <T> Collector<T, ?, List<T>> toUnmodifiableList() {
        return collectingAndThen(toList(), values -> (List<T>) List.of(values.toArray()));
    }

    public static <T> Collector<T, ?, Set<T>> toUnmodifiableSet() {
        return collectingAndThen(toSet(), Set::copyOf);
    }

    public static Collector<CharSequence, ?, String> joining() {
        return joining("", "", "");
    }

    public static Collector<CharSequence, ?, String> joining(CharSequence between) {
        return joining(between, "", "");
    }

    public static Collector<CharSequence, ?, String> joining(
        CharSequence between, CharSequence start, CharSequence end) {
        return new Made<CharSequence, StringJoiner, String>(
            () -> new StringJoiner(between, start, end), StringJoiner::add,
            (a, b) -> a.add(b.toString()), StringJoiner::toString);
    }

    private static <T, U, A, R> Collector<T, ?, R> before(
        Collector<? super U, A, R> next, Function<BiConsumer<A, ? super U>, BiConsumer<A, T>> make) {
        return new Made<T, A, R>(
            next.supplier(), make.apply(next.accumulator()), next.combiner(), next.finisher());
    }

    public static <T, U, A, R> Collector<T, ?, R> mapping(
        Function<? super T, ? extends U> change, Collector<? super U, A, R> next) {
        return Collectors.<T, U, A, R>before(
            next, add -> (result, value) -> add.accept(result, change.apply(value)));
    }

    public static <T, A, R> Collector<T, ?, R> filtering(
        Predicate<? super T> filter, Collector<? super T, A, R> next) {
        return Collectors.<T, T, A, R>before(next, add -> (result, value) -> {
            if (filter.test(value)) {
                add.accept(result, value);
            }
        });
    }

    public static <T, A, R, S> Collector<T, A, S> collectingAndThen(
        Collector<T, A, R> next, Function<R, S> finish) {
        return new Made<>(next.supplier(), next.accumulator(), next.combiner(),
            next.finisher().andThen(finish));
    }

    public static <T> Collector<T, ?, Long> counting() {
        return new Made<T, long[], Long>(() -> new long[1], (count, value) -> count[0]++, (a, b) -> {
            a[0] += b[0];
            return a;
        }, count -> count[0]);
    }

    public static <T, K> Collector<T, ?, Map<K, List<T>>> groupingBy(
        Function<? super T, ? extends K> key) {
        return groupingBy(key, toList());
    }

    public static <T, K, A, D> Collector<T, ?, Map<K, D>> groupingBy(
        Function<? super T, ? extends K> key, Collector<? super T, A, D> next) {
        return groupingBy(key, HashMap::new, next);
    }

    @SuppressWarnings("unchecked")
    public static <T, K, D, A, M extends Map<K, D>> Collector<T, ?, M> groupingBy(
        Function<? super T, ? extends K> key, Supplier<M> make,
        Collector<? super T, A, D> next) {
        Supplier<A> start = next.supplier();
        BiConsumer<A, ? super T> add = next.accumulator();
        Function<Object, Object> finish = (Function<Object, Object>) (Function<?, ?>) next.finisher();
        return new Made<T, Map<K, Object>, M>(
            (Supplier<Map<K, Object>>) (Supplier<?>) make,
            (map, value) -> {
                K group = Objects.requireNonNull(
                    key.apply(value), "element cannot be mapped to a null key");
                add.accept((A) map.computeIfAbsent(group, unused -> start.get()), value);
            },
            (a, b) -> a,
            map -> {
                map.replaceAll((group, value) -> finish.apply(value));
                return (M) map;
            });
    }

    public static <T, K, U> Collector<T, ?, Map<K, U>> toMap(
        Function<? super T, ? extends K> key, Function<? super T, ? extends U> value) {
        return new Made<T, Map<K, U>, Map<K, U>>(HashMap::new, (map, each) -> {
            K made = key.apply(each);
            U added = Objects.requireNonNull(value.apply(each));
            U old = map.putIfAbsent(made, added);
            if (old != null) {
                throw new IllegalStateException("Duplicate key " + made
                    + " (attempted merging values " + old + " and " + added + ")");
            }
        }, (a, b) -> a, Function.identity());
    }

    public static <T, K, U> Collector<T, ?, Map<K, U>> toMap(
        Function<? super T, ? extends K> key, Function<? super T, ? extends U> value,
        BinaryOperator<U> join) {
        return toMap(key, value, join, HashMap::new);
    }

    public static <T, K, U, M extends Map<K, U>> Collector<T, ?, M> toMap(
        Function<? super T, ? extends K> key, Function<? super T, ? extends U> value,
        BinaryOperator<U> join, Supplier<M> make) {
        return new Made<T, M, M>(
            make, (map, each) -> map.merge(key.apply(each), value.apply(each), join),
            (a, b) -> a, Function.identity());
    }
}
