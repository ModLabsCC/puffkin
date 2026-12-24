import java.util.*;
import java.util.stream.*;
public class Lists {
    static void attempt(String name, Runnable r) { try { r.run(); Out.line(name + " fine"); } catch (RuntimeException e) { Out.line(name + " " + e); } }
    public static void main() {
        Random r = new Random(7); List<Integer> list = new ArrayList<>(); int digest = 0;
        for (int i = 0; i < 4000; i++) {
            int n = list.size();
            switch (r.nextInt(10)) {
                case 0, 1, 2 -> list.add(r.nextInt(1000)); case 3 -> list.add(r.nextInt(n + 1), i); case 4 -> { if (n > 0) list.remove(r.nextInt(n)); } case 5 -> list.remove((Object) r.nextInt(1000));
                case 6 -> { if (n > 3) { List<Integer> part = list.subList(n / 3, n / 2); Collections.reverse(part); if (r.nextInt(30) == 0) part.clear(); } } case 7 -> { if (r.nextInt(50) == 0) list.sort(r.nextBoolean() ? null : Comparator.reverseOrder()); }
                case 8 -> { if (r.nextInt(60) == 0) list.removeIf(x -> x % 3 == 0); } default -> digest = digest * 31 + list.indexOf(r.nextInt(1000)) + list.hashCode();
            }
        }
        Out.line(list.size() + " " + digest + " " + list);
        Collections.shuffle(list, new Random(3)); Out.line(list); Collections.sort(list); Out.line(list);
        record P(String n, int a) {} List<P> ps = new ArrayList<>(); for (int i = 0; i < 40; i++) ps.add(new P("n" + r.nextInt(5), r.nextInt(6)));
        ps.sort(Comparator.comparing(P::n).thenComparing(P::a, Comparator.reverseOrder())); Out.line(ps); ps.sort(Comparator.comparingInt(P::a).reversed()); Out.line(ps);
        List<Integer> fixed = List.of(1, 2, 3); List<String> none = Collections.emptyList(); List<Integer> array = Arrays.asList(3, 1, 2);
        attempt("get", () -> list.get(-1)); attempt("get2", () -> new ArrayList<>().get(0)); attempt("add", () -> list.add(9999, 1)); attempt("set", () -> list.set(100000, 1)); attempt("fixed add", () -> fixed.add(1)); attempt("fixed get", () -> fixed.get(3)); attempt("of null", () -> List.of(1, null)); attempt("contains null", () -> fixed.contains(null));
        attempt("array add", () -> array.add(1)); attempt("array sort", () -> Collections.sort(array)); Out.line(array); attempt("sub", () -> list.subList(3, 1)); attempt("sub2", () -> list.subList(-1, 1)); attempt("sub3", () -> list.subList(0, 100000)); attempt("walk", () -> { for (Integer i : list) list.add(i); }); attempt("first", () -> none.getFirst()); attempt("next", () -> none.iterator().next()); attempt("each remove", () -> list.iterator().remove());
        attempt("view", () -> Collections.unmodifiableList(list).set(0, 1)); attempt("copies", () -> Out.line(Collections.nCopies(3, "ab"))); attempt("negative", () -> new ArrayList<>(-1)); attempt("min", () -> Collections.min(new ArrayList<Integer>()));
        ListIterator<Integer> each = array.listIterator(); while (each.hasNext()) { int i = each.nextIndex(); each.set(each.next() * 10 + i); } while (each.hasPrevious()) Out.line(each.previous()); Out.line(array.equals(List.of(10, 21, 32)) + " " + array.hashCode() + " " + list.contains(5) + list.containsAll(List.of(list.get(0))));
        Integer[] boxed = list.toArray(new Integer[0]); Out.line(boxed.length + " " + boxed.getClass().getName() + " " + list.toArray().getClass().getSimpleName() + " " + Arrays.toString(Arrays.copyOfRange(boxed, 1, 4)));
        Out.line(IntStreamless.names(list)); Out.line(Stream.of("b", "a", "c", "a").distinct().sorted().map(s -> s + s).collect(Collectors.joining(", ", "[", "]")));
        Out.line(Stream.iterate(1, x -> x * 2).filter(x -> x > 3).limit(5).toList()); Out.line(Stream.of(1, 2, 3, 4).peek(x -> Out.line("see " + x)).map(x -> x * 3).filter(x -> x > 4).findFirst().get()); Out.line(Stream.of(5, 6, 7).reduce(0, Integer::sum) + " " + Stream.of(5, 9, 7).max(Comparator.naturalOrder()) + " " + Stream.of(1, 2, 3).anyMatch(x -> x == 2) + Stream.of(1, 2).allMatch(x -> x == 2) + Stream.empty().count());
        Out.line(ps.stream().collect(Collectors.groupingBy(P::n, Collectors.counting()))); Out.line(ps.stream().collect(Collectors.toMap(P::n, P::a, Integer::sum))); Out.line(Stream.of(List.of(1, 2), List.of(3)).flatMap(List::stream).map(String::valueOf).collect(Collectors.toList())); attempt("dup", () -> Stream.of(1, 1).collect(Collectors.toMap(x -> x, x -> "v" + x))); attempt("twice", () -> { Stream<Integer> s = Stream.of(1); s.count(); s.count(); });
        Out.line(Stream.of(4, 3, 2, 1).sorted().skip(1).takeWhile(x -> x < 4).toList() + " " + Arrays.stream(new String[] {"x", "y"}).toList() + Arrays.asList(Stream.of(1, 2).toArray(Integer[]::new)) + Stream.of(1, 2, 3, 4, 5).dropWhile(x -> x < 3).toList() + Stream.concat(Stream.of(1), Stream.of(2)).toList());
        Optional<String> some = Optional.of("some"); Out.line(some.map(String::length) + " " + some.filter(s -> s.isEmpty()) + some.orElse("x") + Optional.ofNullable(null).isPresent() + Optional.empty().or(() -> Optional.of(3))); attempt("no value", () -> Optional.empty().get()); attempt("throw", () -> Optional.empty().orElseThrow(() -> new IllegalStateException("made")));
        int[] numbers = {5, 3, 9, -1}; Arrays.sort(numbers); Out.line(Arrays.toString(numbers) + Arrays.hashCode(numbers) + Arrays.equals(numbers, numbers.clone())); double[] ds = {2, -0.0, 0.0, Double.NaN, -5, 1 / 0.}; Arrays.sort(ds); Out.line(Arrays.toString(ds)); long[] big = new long[200]; for (int i = 0; i < 200; i++) big[i] = r.nextLong(); Arrays.sort(big); Out.line(Arrays.toString(big)); char[] cs = "hello world".toCharArray(); Arrays.sort(cs); Out.line(new String(cs)); byte[] bytes = new byte[9]; r.nextBytes(bytes); Out.line(Arrays.toString(bytes)); Arrays.fill(bytes, 2, 4, (byte) 200); Out.line(Arrays.toString(bytes)); attempt("fill", () -> Arrays.fill(bytes, 3, 20, (byte) 1)); attempt("store", () -> { Object[] o = new String[1]; o[0] = 1; }); attempt("copy", () -> System.arraycopy(numbers, 0, bytes, 0, 1)); attempt("copy2", () -> System.arraycopy(numbers, 2, numbers, 0, 5)); System.arraycopy(numbers, 0, numbers, 1, 3); Out.line(Arrays.toString(numbers));
        String[][] grid = new String[2][3]; grid[1][2] = "z"; Out.line(Arrays.asList(grid[1]) + " " + grid.length + grid[0].length + grid.getClass().getName() + new int[0].getClass().getSimpleName()); Out.line(Arrays.asList(new StringJoiner("-", "<", ">").add("a").add("b"), new StringJoiner(",").setEmptyValue("none")));
    }
    static class IntStreamless { static String names(List<Integer> l) { return l.stream().map(Integer::toBinaryString).collect(Collectors.joining("/")); } }
}
