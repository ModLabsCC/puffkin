package java.util;

import java.util.function.Predicate;
import java.util.function.UnaryOperator;

public final class Collections {
    private Collections() {}

    enum Natural implements Comparator<Comparable<Object>> {
        INSTANCE;

        public int compare(Comparable<Object> a, Comparable<Object> b) {
            return a.compareTo(b);
        }

        public Comparator<Comparable<Object>> reversed() {
            return Backwards.INSTANCE;
        }
    }

    enum Backwards implements Comparator<Comparable<Object>> {
        INSTANCE;

        public int compare(Comparable<Object> a, Comparable<Object> b) {
            return b.compareTo(a);
        }

        public Comparator<Comparable<Object>> reversed() {
            return Natural.INSTANCE;
        }
    }

    private record Reverse<T>(Comparator<T> order) implements Comparator<T> {
        public int compare(T a, T b) {
            return order.compare(b, a);
        }

        public Comparator<T> reversed() {
            return order;
        }
    }

    @SuppressWarnings("unchecked")
    public static <T> Comparator<T> reverseOrder() {
        return (Comparator<T>) (Comparator<?>) Backwards.INSTANCE;
    }

    @SuppressWarnings("unchecked")
    public static <T> Comparator<T> reverseOrder(Comparator<T> order) {
        if (order == null || order == (Comparator<?>) Natural.INSTANCE) {
            return reverseOrder();
        }
        if (order == (Comparator<?>) Backwards.INSTANCE) {
            return (Comparator<T>) (Comparator<?>) Natural.INSTANCE;
        }
        return order instanceof Reverse<T>(Comparator<T> own) ? own : new Reverse<>(order);
    }

    public static <T extends Comparable<? super T>> void sort(List<T> list) {
        list.sort(null);
    }

    public static <T> void sort(List<T> list, Comparator<? super T> order) {
        list.sort(order);
    }

    public static void reverse(List<?> list) {
        for (int i = 0, j = list.size() - 1; i < j; i++, j--) {
            swap(list, i, j);
        }
    }

    @SuppressWarnings("unchecked")
    public static void swap(List<?> list, int i, int j) {
        List<Object> values = (List<Object>) list;
        values.set(i, values.set(j, values.get(i)));
    }

    public static void shuffle(List<?> list) {
        shuffle(list, new Random());
    }

    public static void shuffle(List<?> list, Random random) {
        for (int i = list.size(); i > 1; i--) {
            swap(list, i - 1, random.nextInt(i));
        }
    }

    public static <T extends Object & Comparable<? super T>> T min(Collection<? extends T> values) {
        return min(values, null);
    }

    @SuppressWarnings("unchecked")
    public static <T> T min(Collection<? extends T> values, Comparator<? super T> order) {
        Comparator<Object> by = order == null
            ? (Comparator<Object>) (Comparator<?>) Natural.INSTANCE : (Comparator<Object>) order;
        Iterator<? extends T> each = values.iterator();
        T found = each.next();
        while (each.hasNext()) {
            T next = each.next();
            if (by.compare(next, found) < 0) {
                found = next;
            }
        }
        return found;
    }

    public static <T extends Object & Comparable<? super T>> T max(Collection<? extends T> values) {
        return max(values, null);
    }

    @SuppressWarnings("unchecked")
    public static <T> T max(Collection<? extends T> values, Comparator<? super T> order) {
        Comparator<Object> by = order == null
            ? (Comparator<Object>) (Comparator<?>) Natural.INSTANCE : (Comparator<Object>) order;
        Iterator<? extends T> each = values.iterator();
        T found = each.next();
        while (each.hasNext()) {
            T next = each.next();
            if (by.compare(next, found) > 0) {
                found = next;
            }
        }
        return found;
    }

    @SafeVarargs
    public static <T> boolean addAll(Collection<? super T> to, T... values) {
        boolean changed = false;
        for (T value : values) {
            changed |= to.add(value);
        }
        return changed;
    }

    public static int frequency(Collection<?> values, Object wanted) {
        int count = 0;
        for (Object value : values) {
            if (Objects.equals(wanted, value)) {
                count++;
            }
        }
        return count;
    }

    private static class View<E> implements Collection<E> {
        final Collection<? extends E> values;

        View(Collection<? extends E> values) {
            this.values = Objects.requireNonNull(values);
        }

        public int size() {
            return values.size();
        }

        public boolean isEmpty() {
            return values.isEmpty();
        }

        public boolean contains(Object value) {
            return values.contains(value);
        }

        public Object[] toArray() {
            return values.toArray();
        }

        public <T> T[] toArray(T[] array) {
            return values.toArray(array);
        }

        public String toString() {
            return values.toString();
        }

        public Iterator<E> iterator() {
            return new Fixed.FixedIterator<>(values.iterator());
        }

        public boolean containsAll(Collection<?> other) {
            return values.containsAll(other);
        }

        public boolean add(E value) {
            throw Fixed.refused();
        }

        public boolean remove(Object value) {
            throw Fixed.refused();
        }

        public boolean addAll(Collection<? extends E> other) {
            throw Fixed.refused();
        }

        public boolean removeAll(Collection<?> other) {
            throw Fixed.refused();
        }

        public boolean removeIf(Predicate<? super E> filter) {
            throw Fixed.refused();
        }

        public boolean retainAll(Collection<?> other) {
            throw Fixed.refused();
        }

        public void clear() {
            throw Fixed.refused();
        }
    }

    private static final class SetView<E> extends View<E> implements Set<E> {
        SetView(Set<? extends E> values) {
            super(values);
        }

        public boolean equals(Object other) {
            return other == this || values.equals(other);
        }

        public int hashCode() {
            return values.hashCode();
        }
    }

    private static final class ListView<E> extends View<E> implements List<E> {
        private final List<? extends E> list;

        ListView(List<? extends E> list) {
            super(list);
            this.list = list;
        }

        public boolean equals(Object other) {
            return other == this || list.equals(other);
        }

        public int hashCode() {
            return list.hashCode();
        }

        public E get(int index) {
            return list.get(index);
        }

        public E set(int index, E value) {
            throw Fixed.refused();
        }

        public void add(int index, E value) {
            throw Fixed.refused();
        }

        public E remove(int index) {
            throw Fixed.refused();
        }

        public int indexOf(Object value) {
            return list.indexOf(value);
        }

        public int lastIndexOf(Object value) {
            return list.lastIndexOf(value);
        }

        public boolean addAll(int index, Collection<? extends E> other) {
            throw Fixed.refused();
        }

        public void replaceAll(UnaryOperator<E> change) {
            throw Fixed.refused();
        }

        public void sort(Comparator<? super E> order) {
            throw Fixed.refused();
        }

        public ListIterator<E> listIterator() {
            return listIterator(0);
        }

        public ListIterator<E> listIterator(int index) {
            ListIterator<? extends E> each = list.listIterator(index);
            return new ListIterator<>() {
                public boolean hasNext() {
                    return each.hasNext();
                }

                public E next() {
                    return each.next();
                }

                public boolean hasPrevious() {
                    return each.hasPrevious();
                }

                public E previous() {
                    return each.previous();
                }

                public int nextIndex() {
                    return each.nextIndex();
                }

                public int previousIndex() {
                    return each.previousIndex();
                }

                public void remove() {
                    throw Fixed.refused();
                }

                public void set(E value) {
                    throw Fixed.refused();
                }

                public void add(E value) {
                    throw Fixed.refused();
                }
            };
        }

        public List<E> subList(int start, int end) {
            return new ListView<>(list.subList(start, end));
        }
    }

    public static <T> Collection<T> unmodifiableCollection(Collection<? extends T> values) {
        return new View<>(values);
    }

    public static <T> Set<T> unmodifiableSet(Set<? extends T> values) {
        return new SetView<>(values);
    }

    public static <T> List<T> unmodifiableList(List<? extends T> values) {
        return new ListView<>(values);
    }

    private static final class MapView<K, V> implements Map<K, V> {
        private final Map<? extends K, ? extends V> map;

        MapView(Map<? extends K, ? extends V> map) {
            this.map = Objects.requireNonNull(map);
        }

        public int size() {
            return map.size();
        }

        public boolean isEmpty() {
            return map.isEmpty();
        }

        public boolean containsKey(Object key) {
            return map.containsKey(key);
        }

        public boolean containsValue(Object value) {
            return map.containsValue(value);
        }

        public V get(Object key) {
            return map.get(key);
        }

        public Set<K> keySet() {
            return new SetView<>(map.keySet());
        }

        public Collection<V> values() {
            return new View<>(map.values());
        }

        public Set<Map.Entry<K, V>> entrySet() {
            return new EntriesView<>(map);
        }

        public boolean equals(Object other) {
            return other == this || map.equals(other);
        }

        public int hashCode() {
            return map.hashCode();
        }

        public String toString() {
            return map.toString();
        }

        public V put(K key, V value) {
            throw Fixed.refused();
        }

        public V remove(Object key) {
            throw Fixed.refused();
        }

        public void putAll(Map<? extends K, ? extends V> other) {
            throw Fixed.refused();
        }

        public void clear() {
            throw Fixed.refused();
        }

        public V putIfAbsent(K key, V value) {
            throw Fixed.refused();
        }

        public boolean remove(Object key, Object value) {
            throw Fixed.refused();
        }

        public V replace(K key, V value) {
            throw Fixed.refused();
        }

        public boolean replace(K key, V old, V value) {
            throw Fixed.refused();
        }

        public V computeIfAbsent(K key, java.util.function.Function<? super K, ? extends V> make) {
            throw Fixed.refused();
        }

        public V computeIfPresent(
            K key, java.util.function.BiFunction<? super K, ? super V, ? extends V> make) {
            throw Fixed.refused();
        }

        public V compute(
            K key, java.util.function.BiFunction<? super K, ? super V, ? extends V> make) {
            throw Fixed.refused();
        }

        public V merge(
            K key, V value, java.util.function.BiFunction<? super V, ? super V, ? extends V> join) {
            throw Fixed.refused();
        }

        public void replaceAll(
            java.util.function.BiFunction<? super K, ? super V, ? extends V> change) {
            throw Fixed.refused();
        }
    }

    private static final class EntriesView<K, V> extends AbstractSet<Map.Entry<K, V>> {
        private final Map<? extends K, ? extends V> map;

        EntriesView(Map<? extends K, ? extends V> map) {
            this.map = map;
        }

        public int size() {
            return map.size();
        }

        public Iterator<Map.Entry<K, V>> iterator() {
            Iterator<? extends Map.Entry<? extends K, ? extends V>> each =
                map.entrySet().iterator();
            return new Iterator<>() {
                public boolean hasNext() {
                    return each.hasNext();
                }

                public Map.Entry<K, V> next() {
                    Map.Entry<? extends K, ? extends V> entry = each.next();
                    return new AbstractMap.FixedEntry<>(entry.getKey(), entry.getValue());
                }
            };
        }

        public boolean remove(Object value) {
            throw Fixed.refused();
        }

        public boolean removeAll(Collection<?> values) {
            throw Fixed.refused();
        }

        public boolean retainAll(Collection<?> values) {
            throw Fixed.refused();
        }

        public boolean removeIf(Predicate<? super Map.Entry<K, V>> filter) {
            throw Fixed.refused();
        }

        public void clear() {
            throw Fixed.refused();
        }
    }

    public static <K, V> Map<K, V> unmodifiableMap(Map<? extends K, ? extends V> map) {
        return new MapView<>(map);
    }

    private static final class Nothing<E> extends AbstractList<E> implements RandomAccess {
        public int size() {
            return 0;
        }

        public E get(int index) {
            throw new IndexOutOfBoundsException("Index: " + index);
        }

        public void sort(Comparator<? super E> order) {}
    }

    private static final class NoSet<E> extends AbstractSet<E> {
        public int size() {
            return 0;
        }

        public Iterator<E> iterator() {
            return new Fixed.FixedIterator<E>(new Nothing<E>().iterator());
        }
    }

    private static final class NoMap<K, V> extends AbstractMap<K, V> {
        public int size() {
            return 0;
        }

        public Set<Map.Entry<K, V>> entrySet() {
            return new NoSet<>();
        }
    }

    private static final List<?> NO_LIST = new Nothing<>();
    private static final Set<?> NO_SET = new NoSet<>();
    private static final Map<?, ?> NO_MAP = new NoMap<>();

    @SuppressWarnings("unchecked")
    public static <T> List<T> emptyList() {
        return (List<T>) NO_LIST;
    }

    @SuppressWarnings("unchecked")
    public static <T> Set<T> emptySet() {
        return (Set<T>) NO_SET;
    }

    @SuppressWarnings("unchecked")
    public static <K, V> Map<K, V> emptyMap() {
        return (Map<K, V>) NO_MAP;
    }

    public static <T> List<T> singletonList(T value) {
        return unmodifiableList(Arrays.asList(value));
    }

    public static <T> Set<T> singleton(T value) {
        HashSet<T> set = new HashSet<>();
        set.add(value);
        return unmodifiableSet(set);
    }

    public static <K, V> Map<K, V> singletonMap(K key, V value) {
        HashMap<K, V> map = new HashMap<>();
        map.put(key, value);
        return unmodifiableMap(map);
    }

    public static <T> List<T> nCopies(int count, T value) {
        if (count < 0) {
            throw new IllegalArgumentException("List length = " + count);
        }
        ArrayList<T> list = new ArrayList<>(count);
        for (int i = 0; i < count; i++) {
            list.add(value);
        }
        return unmodifiableList(list);
    }
}
