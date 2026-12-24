package java.util;

public abstract class AbstractList<E> extends AbstractCollection<E> implements List<E> {
    protected transient int modCount = 0;

    protected AbstractList() {}

    public boolean add(E value) {
        add(size(), value);
        return true;
    }

    public E set(int index, E value) {
        throw new UnsupportedOperationException();
    }

    public void add(int index, E value) {
        throw new UnsupportedOperationException();
    }

    public E remove(int index) {
        throw new UnsupportedOperationException();
    }

    public int indexOf(Object value) {
        for (ListIterator<E> each = listIterator(); each.hasNext();) {
            if (Objects.equals(value, each.next())) {
                return each.previousIndex();
            }
        }
        return -1;
    }

    public int lastIndexOf(Object value) {
        for (ListIterator<E> each = listIterator(size()); each.hasPrevious();) {
            if (Objects.equals(value, each.previous())) {
                return each.nextIndex();
            }
        }
        return -1;
    }

    public void clear() {
        removeRange(0, size());
    }

    protected void removeRange(int start, int end) {
        ListIterator<E> each = listIterator(start);
        for (int i = start; i < end; i++) {
            each.next();
            each.remove();
        }
    }

    public boolean addAll(int index, Collection<? extends E> values) {
        checkPlace(index, size());
        boolean changed = false;
        for (E value : values) {
            add(index++, value);
            changed = true;
        }
        return changed;
    }

    static void checkPlace(int index, int size) {
        if (index < 0 || index > size) {
            throw new IndexOutOfBoundsException("Index: " + index + ", Size: " + size);
        }
    }

    public Iterator<E> iterator() {
        return new Walk(0);
    }

    public ListIterator<E> listIterator() {
        return listIterator(0);
    }

    public ListIterator<E> listIterator(int index) {
        checkPlace(index, size());
        return new Walk(index);
    }

    private final class Walk implements ListIterator<E> {
        private int next;
        private int last = -1;
        private int known = modCount;

        Walk(int next) {
            this.next = next;
        }

        private void check() {
            if (modCount != known) {
                throw new ConcurrentModificationException();
            }
        }

        public boolean hasNext() {
            return next != size();
        }

        public E next() {
            check();
            if (next >= size()) {
                throw new NoSuchElementException();
            }
            E value = get(next);
            last = next++;
            return value;
        }

        public void remove() {
            if (last < 0) {
                throw new IllegalStateException();
            }
            check();
            AbstractList.this.remove(last);
            if (last < next) {
                next--;
            }
            last = -1;
            known = modCount;
        }

        public boolean hasPrevious() {
            return next != 0;
        }

        public E previous() {
            check();
            if (next == 0) {
                throw new NoSuchElementException();
            }
            E value = get(next - 1);
            last = --next;
            return value;
        }

        public int nextIndex() {
            return next;
        }

        public int previousIndex() {
            return next - 1;
        }

        public void set(E value) {
            if (last < 0) {
                throw new IllegalStateException();
            }
            check();
            AbstractList.this.set(last, value);
            known = modCount;
        }

        public void add(E value) {
            check();
            AbstractList.this.add(next++, value);
            last = -1;
            known = modCount;
        }
    }

    public List<E> subList(int start, int end) {
        Part.check(start, end, size());
        return this instanceof RandomAccess
            ? new QuickPart<>(this, start, end) : new Part<>(this, start, end);
    }

    private static class Part<E> extends AbstractList<E> {
        private final AbstractList<E> whole;
        private final int start;
        private int size;

        Part(AbstractList<E> whole, int start, int end) {
            this.whole = whole;
            this.start = start;
            size = end - start;
            modCount = whole.modCount;
        }

        static void check(int start, int end, int size) {
            if (start < 0) {
                throw new IndexOutOfBoundsException("fromIndex = " + start);
            }
            if (end > size) {
                throw new IndexOutOfBoundsException("toIndex = " + end);
            }
            if (start > end) {
                throw new IllegalArgumentException(
                    "fromIndex(" + start + ") > toIndex(" + end + ")");
            }
        }

        private void check() {
            if (modCount != whole.modCount) {
                throw new ConcurrentModificationException();
            }
        }

        private void changed(int by) {
            size += by;
            modCount = whole.modCount;
        }

        public E get(int index) {
            Objects.checkIndex(index, size);
            check();
            return whole.get(start + index);
        }

        public E set(int index, E value) {
            Objects.checkIndex(index, size);
            check();
            return whole.set(start + index, value);
        }

        public int size() {
            check();
            return size;
        }

        public void add(int index, E value) {
            checkPlace(index, size);
            check();
            whole.add(start + index, value);
            changed(1);
        }

        public E remove(int index) {
            Objects.checkIndex(index, size);
            check();
            E value = whole.remove(start + index);
            changed(-1);
            return value;
        }

        protected void removeRange(int from, int to) {
            check();
            whole.removeRange(start + from, start + to);
            changed(from - to);
        }

        public boolean addAll(Collection<? extends E> values) {
            return addAll(size, values);
        }

        public boolean addAll(int index, Collection<? extends E> values) {
            checkPlace(index, size);
            int count = values.size();
            if (count == 0) {
                return false;
            }
            check();
            whole.addAll(start + index, values);
            changed(count);
            return true;
        }
    }

    private static final class QuickPart<E> extends Part<E> implements RandomAccess {
        QuickPart(AbstractList<E> whole, int start, int end) {
            super(whole, start, end);
        }
    }

    public boolean equals(Object other) {
        if (other == this) {
            return true;
        }
        if (!(other instanceof List<?> list)) {
            return false;
        }
        Iterator<E> own = iterator();
        Iterator<?> each = list.iterator();
        while (own.hasNext() && each.hasNext()) {
            if (!Objects.equals(own.next(), each.next())) {
                return false;
            }
        }
        return !own.hasNext() && !each.hasNext();
    }

    public int hashCode() {
        int hash = 1;
        for (E value : this) {
            hash = 31 * hash + Objects.hashCode(value);
        }
        return hash;
    }
}
