package java.util;

public abstract class AbstractSet<E> extends AbstractCollection<E> implements Set<E> {
    protected AbstractSet() {}

    public boolean equals(Object other) {
        return other == this
            || other instanceof Set<?> set && set.size() == size() && containsAll(set);
    }

    public int hashCode() {
        int hash = 0;
        for (E value : this) {
            hash += Objects.hashCode(value);
        }
        return hash;
    }

    public boolean removeAll(Collection<?> values) {
        boolean changed = false;
        if (size() > values.size()) {
            for (Object value : values) {
                changed |= remove(value);
            }
            return changed;
        }
        return super.removeAll(values);
    }
}
