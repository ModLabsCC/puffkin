package java.util;

import java.util.function.BiConsumer;
import java.util.function.BiFunction;
import java.util.function.Function;

public class HashMap<K, V> extends AbstractMap<K, V>
    implements Map<K, V>, Cloneable, java.io.Serializable {
    static class Node<K, V> extends AnyEntry<K, V> {
        final int hash;
        final K key;
        V value;
        Node<K, V> next;
        // Only a LinkedHashMap has an order
        Node<K, V> before, after;

        Node(int hash, K key, V value) {
            this.hash = hash;
            this.key = key;
            this.value = value;
        }

        public K getKey() {
            return key;
        }

        public V getValue() {
            return value;
        }

        public V setValue(V value) {
            V old = this.value;
            this.value = value;
            return old;
        }
    }

    private Node<K, V>[] table;
    private int size;
    /** The size of the first table; 0 for the usual one. */
    private int first;
    private final float load;
    int changes;

    public HashMap() {
        load = 0.75f;
    }

    public HashMap(int capacity) {
        this(capacity, 0.75f);
    }

    public HashMap(int capacity, float load) {
        if (capacity < 0) {
            throw new IllegalArgumentException("Illegal initial capacity: " + capacity);
        }
        if (!(load > 0)) {
            throw new IllegalArgumentException("Illegal load factor: " + load);
        }
        first = powerOver(capacity);
        this.load = load;
    }

    public HashMap(Map<? extends K, ? extends V> map) {
        this();
        putAll(map);
    }

    public static <K, V> HashMap<K, V> newHashMap(int count) {
        if (count < 0) {
            throw new IllegalArgumentException("Negative number of mappings: " + count);
        }
        return new HashMap<>((int) Math.ceil(count / 0.75));
    }

    private static int powerOver(int size) {
        int power = size <= 1 ? 1 : 1 << 32 - Integer.numberOfLeadingZeros(size - 1);
        return power <= 0 || power > 1 << 30 ? 1 << 30 : power;
    }

    private static int hash(Object key) {
        int hash = key == null ? 0 : key.hashCode();
        return hash ^ hash >>> 16;
    }

    private Node<K, V> find(Object key) {
        if (table == null) {
            return null;
        }
        int hash = hash(key);
        Node<K, V> node = table[hash & table.length - 1];
        while (node != null && !isKey(node, hash, key)) {
            node = node.next;
        }
        return node;
    }

    private static boolean isKey(Node<?, ?> node, int hash, Object key) {
        return node.hash == hash && (node.key == key || key != null && key.equals(node.key));
    }

    @SuppressWarnings("unchecked")
    private void grow() {
        if (table == null) {
            table = new Node[first == 0 ? 16 : first];
            return;
        }
        Node<K, V>[] old = table;
        if (old.length >= 1 << 30) {
            return;
        }
        Node<K, V>[] larger = new Node[old.length * 2], ends = new Node[old.length * 2];
        for (Node<K, V> node : old) {
            while (node != null) {
                Node<K, V> next = node.next;
                node.next = null;
                int place = node.hash & larger.length - 1;
                if (ends[place] == null) {
                    larger[place] = node;
                } else {
                    ends[place].next = node;
                }
                ends[place] = node;
                node = next;
            }
        }
        table = larger;
    }

    // What a LinkedHashMap does in addition

    void added(Node<K, V> node) {}

    void removed(Node<K, V> node) {}

    void used(Node<K, V> node) {}

    void afterAdding() {}

    private boolean isFull() {
        return table == null || size > (int) (table.length * load);
    }

    private void add(K key, V value) {
        if (table == null) {
            grow();
        }
        int hash = hash(key);
        Node<K, V> node = new Node<>(hash, key, value);
        int place = hash & table.length - 1;
        Node<K, V> last = table[place];
        if (last == null) {
            table[place] = node;
        } else {
            while (last.next != null) {
                last = last.next;
            }
            last.next = node;
        }
        added(node);
        changes++;
        size++;
        if (isFull()) {
            grow();
        }
        afterAdding();
    }

    /** For compute and merge, where a new value goes before the others in its place. */
    private void addFirst(K key, V value) {
        int hash = hash(key);
        Node<K, V> node = new Node<>(hash, key, value);
        int place = hash & table.length - 1;
        node.next = table[place];
        table[place] = node;
        added(node);
        changes++;
        size++;
        afterAdding();
    }

    void drop(Node<K, V> node) {
        int place = node.hash & table.length - 1;
        if (table[place] == node) {
            table[place] = node.next;
        } else {
            Node<K, V> before = table[place];
            while (before.next != node) {
                before = before.next;
            }
            before.next = node.next;
        }
        changes++;
        size--;
        removed(node);
    }

    public int size() {
        return size;
    }

    public boolean isEmpty() {
        return size == 0;
    }

    public V get(Object key) {
        Node<K, V> node = find(key);
        if (node == null) {
            return null;
        }
        used(node);
        return node.value;
    }

    public V getOrDefault(Object key, V other) {
        Node<K, V> node = find(key);
        if (node == null) {
            return other;
        }
        used(node);
        return node.value;
    }

    public boolean containsKey(Object key) {
        return find(key) != null;
    }

    public V put(K key, V value) {
        Node<K, V> node = find(key);
        if (node == null) {
            add(key, value);
            return null;
        }
        V old = node.value;
        node.value = value;
        used(node);
        return old;
    }

    public V putIfAbsent(K key, V value) {
        Node<K, V> node = find(key);
        if (node == null) {
            add(key, value);
            return null;
        }
        V old = node.value;
        if (old == null) {
            node.value = value;
        }
        used(node);
        return old;
    }

    public void putAll(Map<? extends K, ? extends V> map) {
        int count = map.size();
        if (count > 0) {
            if (table == null) {
                int room = (int) Math.ceil(count / (double) load);
                if (room > first) {
                    first = powerOver(room);
                }
            } else {
                while (count > (int) (table.length * load) && table.length < 1 << 30) {
                    grow();
                }
            }
        }
        for (Map.Entry<? extends K, ? extends V> entry : map.entrySet()) {
            put(entry.getKey(), entry.getValue());
        }
    }

    public V remove(Object key) {
        Node<K, V> node = find(key);
        if (node == null) {
            return null;
        }
        drop(node);
        return node.value;
    }

    public boolean remove(Object key, Object value) {
        Node<K, V> node = find(key);
        if (node == null || !Objects.equals(value, node.value)) {
            return false;
        }
        drop(node);
        return true;
    }

    public boolean replace(K key, V old, V value) {
        Node<K, V> node = find(key);
        if (node == null || !Objects.equals(old, node.value)) {
            return false;
        }
        node.value = value;
        used(node);
        return true;
    }

    public V replace(K key, V value) {
        Node<K, V> node = find(key);
        if (node == null) {
            return null;
        }
        V old = node.value;
        node.value = value;
        used(node);
        return old;
    }

    public void clear() {
        changes++;
        size = 0;
        if (table != null) {
            for (int i = 0; i < table.length; i++) {
                table[i] = null;
            }
        }
    }

    private void check(int known) {
        if (changes != known) {
            throw new ConcurrentModificationException();
        }
    }

    public V computeIfAbsent(K key, Function<? super K, ? extends V> make) {
        Objects.requireNonNull(make);
        if (isFull()) {
            grow();
        }
        Node<K, V> node = find(key);
        if (node != null && node.value != null) {
            used(node);
            return node.value;
        }
        int known = changes;
        V value = make.apply(key);
        check(known);
        if (value != null) {
            if (node == null) {
                addFirst(key, value);
            } else {
                node.value = value;
                used(node);
            }
        }
        return value;
    }

    public V computeIfPresent(K key, BiFunction<? super K, ? super V, ? extends V> make) {
        Objects.requireNonNull(make);
        Node<K, V> node = find(key);
        if (node == null || node.value == null) {
            return null;
        }
        int known = changes;
        V value = make.apply(key, node.value);
        check(known);
        return changed(key, node, value);
    }

    public V compute(K key, BiFunction<? super K, ? super V, ? extends V> make) {
        Objects.requireNonNull(make);
        if (isFull()) {
            grow();
        }
        Node<K, V> node = find(key);
        int known = changes;
        V value = make.apply(key, node == null ? null : node.value);
        check(known);
        return changed(key, node, value);
    }

    public V merge(K key, V value, BiFunction<? super V, ? super V, ? extends V> join) {
        if (value == null || join == null) {
            throw new NullPointerException();
        }
        if (isFull()) {
            grow();
        }
        Node<K, V> node = find(key);
        if (node != null && node.value != null) {
            int known = changes;
            value = join.apply(node.value, value);
            check(known);
        }
        return changed(key, node, value);
    }

    private V changed(K key, Node<K, V> node, V value) {
        if (node == null) {
            if (value != null) {
                addFirst(key, value);
            }
        } else if (value == null) {
            drop(node);
        } else {
            node.value = value;
            used(node);
        }
        return value;
    }

    /** The node a walk through the map starts with. */
    Node<K, V> start() {
        return size == 0 ? null : from(0);
    }

    private Node<K, V> from(int place) {
        for (; place < table.length; place++) {
            if (table[place] != null) {
                return table[place];
            }
        }
        return null;
    }

    Node<K, V> following(Node<K, V> node) {
        return node.next != null ? node.next : from((node.hash & table.length - 1) + 1);
    }

    public void forEach(BiConsumer<? super K, ? super V> action) {
        Objects.requireNonNull(action);
        int known = changes;
        for (Node<K, V> node = start(); node != null; node = following(node)) {
            action.accept(node.key, node.value);
        }
        check(known);
    }

    public void replaceAll(BiFunction<? super K, ? super V, ? extends V> change) {
        Objects.requireNonNull(change);
        int known = changes;
        for (Node<K, V> node = start(); node != null; node = following(node)) {
            node.value = change.apply(node.key, node.value);
        }
        check(known);
    }

    public Object clone() {
        return new HashMap<>(this);
    }

    public Set<Map.Entry<K, V>> entrySet() {
        return new Entries();
    }

    private final class Entries extends AbstractSet<Map.Entry<K, V>> {
        public Iterator<Map.Entry<K, V>> iterator() {
            return new Walk();
        }

        public int size() {
            return size;
        }

        public boolean contains(Object value) {
            return value instanceof Map.Entry<?, ?> entry && entry.equals(find(entry.getKey()));
        }

        public boolean remove(Object value) {
            return value instanceof Map.Entry<?, ?> entry
                && HashMap.this.remove(entry.getKey(), entry.getValue());
        }

        public void clear() {
            HashMap.this.clear();
        }
    }

    private final class Walk implements Iterator<Map.Entry<K, V>> {
        private Node<K, V> next = start();
        private Node<K, V> last;
        private int known = changes;

        public boolean hasNext() {
            return next != null;
        }

        public Map.Entry<K, V> next() {
            check(known);
            if (next == null) {
                throw new NoSuchElementException();
            }
            last = next;
            next = following(last);
            return last;
        }

        public void remove() {
            if (last == null) {
                throw new IllegalStateException();
            }
            check(known);
            drop(last);
            last = null;
            known = changes;
        }
    }
}
