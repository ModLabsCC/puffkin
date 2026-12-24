package java.util;

public abstract class AbstractCollection<E> implements Collection<E> {
    protected AbstractCollection() {}

    public abstract Iterator<E> iterator();

    public abstract int size();

    public boolean isEmpty() {
        return size() == 0;
    }

    public boolean contains(Object value) {
        for (E own : this) {
            if (Objects.equals(value, own)) {
                return true;
            }
        }
        return false;
    }

    public Object[] toArray() {
        Object[] result = new Object[size()];
        int at = 0;
        for (E value : this) {
            result[at++] = value;
        }
        return result;
    }

    @SuppressWarnings("unchecked")
    public <T> T[] toArray(T[] array) {
        int size = size(), at = 0;
        T[] result = array.length >= size ? array : Arrays.copyOf(array, size);
        for (E value : this) {
            result[at++] = (T) value;
        }
        if (result.length > size) {
            result[size] = null;
        }
        return result;
    }

    public boolean add(E value) {
        throw new UnsupportedOperationException();
    }

    public boolean remove(Object value) {
        for (Iterator<E> each = iterator(); each.hasNext();) {
            if (Objects.equals(value, each.next())) {
                each.remove();
                return true;
            }
        }
        return false;
    }

    public boolean containsAll(Collection<?> values) {
        for (Object value : values) {
            if (!contains(value)) {
                return false;
            }
        }
        return true;
    }

    public boolean addAll(Collection<? extends E> values) {
        boolean changed = false;
        for (E value : values) {
            changed |= add(value);
        }
        return changed;
    }

    private boolean keep(Collection<?> values, boolean known) {
        Objects.requireNonNull(values);
        boolean changed = false;
        for (Iterator<E> each = iterator(); each.hasNext();) {
            if (values.contains(each.next()) != known) {
                each.remove();
                changed = true;
            }
        }
        return changed;
    }

    public boolean removeAll(Collection<?> values) {
        return keep(values, false);
    }

    public boolean retainAll(Collection<?> values) {
        return keep(values, true);
    }

    public void clear() {
        for (Iterator<E> each = iterator(); each.hasNext();) {
            each.next();
            each.remove();
        }
    }

    public String toString() {
        Iterator<E> each = iterator();
        if (!each.hasNext()) {
            return "[]";
        }
        StringBuilder text = new StringBuilder("[");
        while (true) {
            E value = each.next();
            text.append(value == this ? "(this Collection)" : value);
            if (!each.hasNext()) {
                return text.append(']').toString();
            }
            text.append(", ");
        }
    }
}
