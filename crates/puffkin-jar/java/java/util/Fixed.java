package java.util;

import java.util.function.Predicate;
import java.util.function.UnaryOperator;

/** The collections nobody can change. */
final class Fixed {
    private Fixed() {}

    static UnsupportedOperationException refused() {
        return new UnsupportedOperationException();
    }

    @SafeVarargs
    static <E> List<E> list(E... values) {
        for (E value : values) {
            Objects.requireNonNull(value);
        }
        return new FixedList<>(values, false);
    }

    @SafeVarargs
    static <E> Set<E> set(E... values) {
        LinkedHashSet<E> set = new LinkedHashSet<>();
        for (E value : values) {
            if (!set.add(Objects.requireNonNull(value))) {
                throw new IllegalArgumentException("duplicate element: " + value);
            }
        }
        return new FixedSet<>(set);
    }

    static <K, V> Map<K, V> map(Object... pairs) {
        LinkedHashMap<K, V> map = new LinkedHashMap<>();
        for (int i = 0; i < pairs.length; i += 2) {
            @SuppressWarnings("unchecked")
            K key = (K) Objects.requireNonNull(pairs[i]);
            @SuppressWarnings("unchecked")
            V value = (V) Objects.requireNonNull(pairs[i + 1]);
            if (map.put(key, value) != null) {
                throw new IllegalArgumentException("duplicate key: " + key);
            }
        }
        return new FixedMap<>(map);
    }

    static final class FixedList<E> extends AbstractList<E> implements RandomAccess {
        private final E[] values;
        /** Only lists of streams may hold null. */
        final boolean hasNull;

        FixedList(E[] values, boolean hasNull) {
            this.values = values;
            this.hasNull = hasNull;
        }

        public E get(int index) {
            // Java has a class of its own for one or two values
            if ((index < 0 || index >= values.length) && !hasNull
                && (values.length == 1 || values.length == 2)) {
                throw new IndexOutOfBoundsException("Index: " + index + " Size: " + values.length);
            }
            return values[index];
        }

        public int size() {
            return values.length;
        }

        public boolean contains(Object value) {
            return indexOf(value) >= 0;
        }

        public int indexOf(Object value) {
            return super.indexOf(hasNull ? value : Objects.requireNonNull(value));
        }

        public int lastIndexOf(Object value) {
            return super.lastIndexOf(hasNull ? value : Objects.requireNonNull(value));
        }

        public boolean add(E value) {
            throw refused();
        }

        public boolean addAll(Collection<? extends E> values) {
            throw refused();
        }

        public boolean addAll(int index, Collection<? extends E> values) {
            throw refused();
        }

        public void clear() {
            throw refused();
        }

        public boolean remove(Object value) {
            throw refused();
        }

        public boolean removeAll(Collection<?> values) {
            throw refused();
        }

        public boolean removeIf(Predicate<? super E> filter) {
            throw refused();
        }

        public boolean retainAll(Collection<?> values) {
            throw refused();
        }

        public void replaceAll(UnaryOperator<E> change) {
            throw refused();
        }

        public void sort(Comparator<? super E> order) {
            throw refused();
        }
    }

    static final class FixedSet<E> extends AbstractSet<E> {
        private final LinkedHashSet<E> values;

        FixedSet(LinkedHashSet<E> values) {
            this.values = values;
        }

        public Iterator<E> iterator() {
            return new FixedIterator<>(values.iterator());
        }

        public int size() {
            return values.size();
        }

        public boolean contains(Object value) {
            return values.contains(Objects.requireNonNull(value));
        }

        public boolean add(E value) {
            throw refused();
        }

        public boolean addAll(Collection<? extends E> values) {
            throw refused();
        }

        public void clear() {
            throw refused();
        }

        public boolean remove(Object value) {
            throw refused();
        }

        public boolean removeAll(Collection<?> values) {
            throw refused();
        }

        public boolean removeIf(Predicate<? super E> filter) {
            throw refused();
        }

        public boolean retainAll(Collection<?> values) {
            throw refused();
        }
    }

    record FixedIterator<E>(Iterator<? extends E> each) implements Iterator<E> {
        public boolean hasNext() {
            return each.hasNext();
        }

        public E next() {
            return each.next();
        }
    }

    static final class FixedMap<K, V> extends AbstractMap<K, V> {
        private final LinkedHashMap<K, V> values;

        FixedMap(LinkedHashMap<K, V> values) {
            this.values = values;
        }

        public V get(Object key) {
            return values.get(Objects.requireNonNull(key));
        }

        public boolean containsKey(Object key) {
            return values.containsKey(Objects.requireNonNull(key));
        }

        public boolean containsValue(Object value) {
            return values.containsValue(Objects.requireNonNull(value));
        }

        public int size() {
            return values.size();
        }

        public Set<Map.Entry<K, V>> entrySet() {
            LinkedHashSet<Map.Entry<K, V>> entries = new LinkedHashSet<>();
            for (Map.Entry<K, V> entry : values.entrySet()) {
                entries.add(Map.entry(entry.getKey(), entry.getValue()));
            }
            return new FixedSet<>(entries);
        }

        public V put(K key, V value) {
            throw refused();
        }

        public V remove(Object key) {
            throw refused();
        }

        public void putAll(Map<? extends K, ? extends V> map) {
            throw refused();
        }

        public void clear() {
            throw refused();
        }

        public V putIfAbsent(K key, V value) {
            throw refused();
        }

        public boolean remove(Object key, Object value) {
            throw refused();
        }

        public V replace(K key, V value) {
            throw refused();
        }

        public boolean replace(K key, V old, V value) {
            throw refused();
        }

        public V computeIfAbsent(K key, java.util.function.Function<? super K, ? extends V> make) {
            throw refused();
        }

        public V computeIfPresent(
            K key, java.util.function.BiFunction<? super K, ? super V, ? extends V> make) {
            throw refused();
        }

        public V compute(
            K key, java.util.function.BiFunction<? super K, ? super V, ? extends V> make) {
            throw refused();
        }

        public V merge(
            K key, V value, java.util.function.BiFunction<? super V, ? super V, ? extends V> join) {
            throw refused();
        }

        public void replaceAll(
            java.util.function.BiFunction<? super K, ? super V, ? extends V> change) {
            throw refused();
        }
    }
}
