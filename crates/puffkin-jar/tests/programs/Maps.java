import java.util.*;
public class Maps {
    static int digest = 1;
    static void add(Object o) { digest = digest * 31 + String.valueOf(o).hashCode(); }
    static void random(Map<Object, Integer> map, int seed, boolean words) {
        Random r = new Random(seed);
        for (int i = 0; i < 3000; i++) {
            int n = r.nextInt(400); Object key = words ? "key" + n * 7919 : (Object) (n * 40503 + n % 5); if (n == 0) key = null;
            switch (r.nextInt(12)) {
                case 0, 1, 2, 3 -> add(map.put(key, i));
                case 4 -> add(map.remove(key));
                case 5 -> add(map.get(key));
                case 6 -> add(map.putIfAbsent(key, i));
                case 7 -> { int v = i; add(map.computeIfAbsent(key, k -> v % 3 == 0 ? null : v)); }
                case 8 -> add(map.merge(key, 1, Integer::sum));
                case 9 -> { Integer v = i; add(map.compute(key, (k, old) -> old == null ? v : old % 2 == 0 ? null : Integer.valueOf(old + 1))); }
                case 10 -> add(map.getOrDefault(key, -1) + (map.containsKey(key) ? "y" : "n"));
                default -> { if (r.nextInt(20) == 0) map.entrySet().removeIf(e -> e.getValue() % 4 == 0); if (r.nextInt(300) == 0) map.clear(); }
            }
            if (i % 100 == 0) { add(map); add(map.keySet()); add(map.values()); add(map.hashCode()); }
        }
        Out.line(map.size() + " " + map.hashCode() + " " + digest + " " + map);
    }
    public static void main() {
        random(new HashMap<>(), 1, true); random(new HashMap<>(), 2, false); random(new LinkedHashMap<>(), 3, true); random(new HashMap<>(2), 4, true); random(new HashMap<>(100, 0.5f), 5, true); random(new LinkedHashMap<>(16, .75f, true), 6, false);
        Map<String, Integer> small = new HashMap<>(Map.of("a", 1)); small.put("q", 2); small.put("1", 3); small.putAll(small); Out.line(small);
        Out.line(new HashMap<>(new LinkedHashMap<>(small)).equals(small) + " " + new TreeOrder(small));
        LinkedHashMap<Integer, Integer> cache = new LinkedHashMap<>(16, 0.75f, true) { protected boolean removeEldestEntry(Map.Entry<Integer, Integer> e) { return size() > 3; } };
        for (int i = 0; i < 6; i++) { cache.put(i, i * i); cache.get(3); } Out.line(cache);
        try { for (String s : small.keySet()) small.remove(s); } catch (ConcurrentModificationException e) { Out.line("changed " + e.getMessage()); }
        try { Map.of("a", 1).put("b", 2); } catch (UnsupportedOperationException e) { Out.line(e); }
        try { Map.of("a", 1, "a", 2); } catch (IllegalArgumentException e) { Out.line(e); }
        try { Map.of(null, 1); } catch (NullPointerException e) { Out.line("null"); }
        Set<Object> set = new HashSet<>(Arrays.asList(5, 3, "x", null, 'c', 3L, 2.5, true, 3)); Out.line(set + " " + set.contains(3L) + set.contains(4)); set.retainAll(Arrays.asList(3, "x")); Out.line(set); Out.line(new LinkedHashSet<>(List.of(3, 1, 2)).equals(Set.of(1, 2, 3)));
        for (int n : new int[] {0, 1, 2, 3, 5, 11, 12, 13, 24, 25, 100}) { List<Integer> l = new ArrayList<>(); for (int i = 0; i < n; i++) l.add(i * 1000003); Out.line(new HashSet<>(l)); Map<Integer, Integer> m = new HashMap<>(); for (int i : l) m.put(i, i); Out.line(new HashMap<>(m).keySet()); Map<Integer, Integer> t = new HashMap<>(); t.put(-1, 0); t.putAll(m); Out.line(t.keySet()); }
    }
    record TreeOrder(Map<String, Integer> m) { public String toString() { List<String> k = new ArrayList<>(m.keySet()); Collections.sort(k); return k.toString(); } }
}
