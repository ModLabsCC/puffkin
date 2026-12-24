package java.util;

public class HashSet<E> extends AbstractSet<E>
    implements Set<E>, Cloneable, java.io.Serializable {
    private static final Object KNOWN = new Object();

    private final HashMap<E, Object> map;

    public HashSet() {
        map = new HashMap<>();
    }

    public HashSet(int capacity) {
        map = new HashMap<>(capacity);
    }

    public HashSet(int capacity, float load) {
        map = new HashMap<>(capacity, load);
    }

    public HashSet(Collection<? extends E> values) {
        map = HashMap.newHashMap(Math.max(values.size(), 12));
        addAll(values);
    }

    /** For a LinkedHashSet. */
    HashSet(LinkedHashMap<E, Object> map) {
        this.map = map;
    }

    public Iterator<E> iterator() {
        return map.keySet().iterator();
    }

    public int size() {
        return map.size();
    }

    public boolean isEmpty() {
        return map.isEmpty();
    }

    public boolean contains(Object value) {
        return map.containsKey(value);
    }

    public boolean add(E value) {
        return map.put(value, KNOWN) == null;
    }

    public boolean remove(Object value) {
        return map.remove(value) == KNOWN;
    }

    public void clear() {
        map.clear();
    }

    public Object clone() {
        return new HashSet<>(this);
    }
}
