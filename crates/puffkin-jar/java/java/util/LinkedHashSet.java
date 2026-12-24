package java.util;

public class LinkedHashSet<E> extends HashSet<E> implements Set<E> {
    public LinkedHashSet() {
        super(new LinkedHashMap<>());
    }

    public LinkedHashSet(int capacity) {
        super(new LinkedHashMap<>(capacity));
    }

    public LinkedHashSet(int capacity, float load) {
        super(new LinkedHashMap<>(capacity, load));
    }

    public LinkedHashSet(Collection<? extends E> values) {
        super(new LinkedHashMap<>(Math.max(2 * values.size(), 11)));
        addAll(values);
    }

    public Object clone() {
        return new LinkedHashSet<>(this);
    }
}
