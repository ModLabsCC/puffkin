package java.util;

public class LinkedHashMap<K, V> extends HashMap<K, V> implements Map<K, V> {
    private Node<K, V> head, tail;
    private final boolean byUse;

    public LinkedHashMap() {
        byUse = false;
    }

    public LinkedHashMap(int capacity) {
        super(capacity);
        byUse = false;
    }

    public LinkedHashMap(int capacity, float load) {
        super(capacity, load);
        byUse = false;
    }

    public LinkedHashMap(int capacity, float load, boolean byUse) {
        super(capacity, load);
        this.byUse = byUse;
    }

    public LinkedHashMap(Map<? extends K, ? extends V> map) {
        byUse = false;
        putAll(map);
    }

    protected boolean removeEldestEntry(Map.Entry<K, V> eldest) {
        return false;
    }

    void added(Node<K, V> node) {
        node.before = tail;
        node.after = null;
        if (tail == null) {
            head = node;
        } else {
            tail.after = node;
        }
        tail = node;
    }

    void removed(Node<K, V> node) {
        if (node.before == null) {
            head = node.after;
        } else {
            node.before.after = node.after;
        }
        if (node.after == null) {
            tail = node.before;
        } else {
            node.after.before = node.before;
        }
    }

    void used(Node<K, V> node) {
        if (byUse && tail != node) {
            removed(node);
            added(node);
            changes++;
        }
    }

    void afterAdding() {
        if (head != null && removeEldestEntry(head)) {
            remove(head.key);
        }
    }

    Node<K, V> start() {
        return head;
    }

    Node<K, V> following(Node<K, V> node) {
        return node.after;
    }

    public void clear() {
        super.clear();
        head = tail = null;
    }

    public Object clone() {
        LinkedHashMap<K, V> copy = new LinkedHashMap<>(16, 0.75f, byUse);
        copy.putAll(this);
        return copy;
    }
}
