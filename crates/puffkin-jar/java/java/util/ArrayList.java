package java.util;

import java.util.function.Consumer;
import java.util.function.Predicate;
import java.util.function.UnaryOperator;

public class ArrayList<E> extends AbstractList<E>
    implements List<E>, RandomAccess, Cloneable, java.io.Serializable {
    private Object[] values;
    private int size;

    public ArrayList() {
        values = new Object[0];
    }

    public ArrayList(int capacity) {
        if (capacity < 0) {
            throw new IllegalArgumentException("Illegal Capacity: " + capacity);
        }
        values = new Object[capacity];
    }

    public ArrayList(Collection<? extends E> other) {
        values = other.toArray();
        size = values.length;
    }

    public void trimToSize() {
        modCount++;
        values = Arrays.copyOf(values, size);
    }

    public void ensureCapacity(int capacity) {
        modCount++;
        reserve(capacity);
    }

    private void reserve(int capacity) {
        if (capacity > values.length) {
            int more = Math.max(capacity, Math.max(10, values.length + (values.length >> 1)));
            Object[] larger = new Object[more];
            System.arraycopy(values, 0, larger, 0, size);
            values = larger;
        }
    }

    public int size() {
        return size;
    }

    public boolean isEmpty() {
        return size == 0;
    }

    public boolean contains(Object value) {
        return indexOf(value) >= 0;
    }

    public int indexOf(Object value) {
        for (int i = 0; i < size; i++) {
            if (value == null ? values[i] == null : value.equals(values[i])) {
                return i;
            }
        }
        return -1;
    }

    public int lastIndexOf(Object value) {
        for (int i = size - 1; i >= 0; i--) {
            if (value == null ? values[i] == null : value.equals(values[i])) {
                return i;
            }
        }
        return -1;
    }

    public Object clone() {
        return new ArrayList<>(this);
    }

    public Object[] toArray() {
        Object[] result = new Object[size];
        System.arraycopy(values, 0, result, 0, size);
        return result;
    }

    @SuppressWarnings("unchecked")
    public E get(int index) {
        Objects.checkIndex(index, size);
        return (E) values[index];
    }

    @SuppressWarnings("unchecked")
    public E set(int index, E value) {
        Objects.checkIndex(index, size);
        E old = (E) values[index];
        values[index] = value;
        return old;
    }

    public boolean add(E value) {
        modCount++;
        reserve(size + 1);
        values[size++] = value;
        return true;
    }

    public void add(int index, E value) {
        checkPlace(index, size);
        modCount++;
        reserve(size + 1);
        System.arraycopy(values, index, values, index + 1, size - index);
        values[index] = value;
        size++;
    }

    public E remove(int index) {
        E old = get(index);
        removeRange(index, index + 1);
        return old;
    }

    public boolean remove(Object value) {
        int index = indexOf(value);
        if (index >= 0) {
            removeRange(index, index + 1);
        }
        return index >= 0;
    }

    public void clear() {
        removeRange(0, size);
    }

    protected void removeRange(int start, int end) {
        if (start > end) {
            throw new IndexOutOfBoundsException("From Index: " + start + " > To Index: " + end);
        }
        modCount++;
        System.arraycopy(values, end, values, start, size - end);
        int left = size - (end - start);
        while (size > left) {
            values[--size] = null;
        }
    }

    public boolean addAll(Collection<? extends E> more) {
        return addAll(size, more);
    }

    public boolean addAll(int index, Collection<? extends E> more) {
        checkPlace(index, size);
        Object[] added = more.toArray();
        modCount++;
        reserve(size + added.length);
        System.arraycopy(values, index, values, index + added.length, size - index);
        System.arraycopy(added, 0, values, index, added.length);
        size += added.length;
        return added.length > 0;
    }

    public boolean removeAll(Collection<?> other) {
        Objects.requireNonNull(other);
        return removeWhere(value -> other.contains(value));
    }

    public boolean retainAll(Collection<?> other) {
        Objects.requireNonNull(other);
        return removeWhere(value -> !other.contains(value));
    }

    public boolean removeIf(Predicate<? super E> filter) {
        return removeWhere(Objects.requireNonNull(filter));
    }

    @SuppressWarnings("unchecked")
    private boolean removeWhere(Predicate<? super E> filter) {
        // Everything is asked before anything changes
        int known = modCount, kept = 0;
        Object[] left = new Object[size];
        for (int i = 0, end = size; i < end; i++) {
            Object value = values[i];
            if (!filter.test((E) value)) {
                left[kept++] = value;
            }
        }
        if (modCount != known) {
            throw new ConcurrentModificationException();
        }
        if (kept == size) {
            return false;
        }
        modCount++;
        values = left;
        size = kept;
        return true;
    }

    @SuppressWarnings("unchecked")
    public void forEach(Consumer<? super E> action) {
        Objects.requireNonNull(action);
        int known = modCount;
        for (int i = 0, end = size; modCount == known && i < end; i++) {
            action.accept((E) values[i]);
        }
        if (modCount != known) {
            throw new ConcurrentModificationException();
        }
    }

    @SuppressWarnings("unchecked")
    public void replaceAll(UnaryOperator<E> change) {
        Objects.requireNonNull(change);
        int known = modCount;
        for (int i = 0, end = size; modCount == known && i < end; i++) {
            values[i] = change.apply((E) values[i]);
        }
        if (modCount != known) {
            throw new ConcurrentModificationException();
        }
    }

    @SuppressWarnings("unchecked")
    public void sort(Comparator<? super E> order) {
        int known = modCount;
        Arrays.sort((E[]) values, 0, size, order);
        if (modCount != known) {
            throw new ConcurrentModificationException();
        }
        modCount++;
    }
}
