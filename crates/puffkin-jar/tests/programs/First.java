public class First {
    interface Shape { double area(); default String text() { return getClass().getSimpleName() + " " + area(); } }
    record Circle(double radius) implements Shape { public double area() { return Math.PI * radius * radius; } }
    record Box(int width, int height) implements Shape { public double area() { return width * height; } public String text() { return "box " + Shape.super.text(); } }
    enum Color { RED, GREEN { String more() { return "special"; } }, BLUE; String more() { return "plain"; } }
    static int depth(int n) { return n == 0 ? 0 : 1 + depth(n - 1); }
    static String tried(int n) {
        try {
            if (n == 1) throw new IllegalStateException("one");
            if (n == 2) { Object o = "x"; return "" + (Integer) o; }
            if (n == 3) return "" + new int[2][3][5 - n].length + new int[n][0].length;
            if (n == 4) return "" + 5 / (n - 4);
            if (n == 5) { int[][] a = new int[n][n]; a[n - 1][n] = 1; return "no"; }
            if (n == 6) { String s = null; return s.trim(); }
            return "ok " + n;
        } catch (IllegalStateException | ArithmeticException e) {
            return "caught " + e;
        } catch (ClassCastException e) {
            return "cast";
        } finally {
            Out.line("finally " + n);
        }
    }
    public static void main() {
        Out.line("Hello " + 1 + 'c' + 2L + 3.5 + 4.25f + true + null);
        int sum = 0;
        for (int i = 0; i < 100; i++) { if (i % 3 == 0) continue; if (i > 90) break; sum += i * i; }
        Out.line(sum);
        Shape[] shapes = {new Circle(2), new Box(3, 4)};
        for (Shape s : shapes) Out.line(s.text() + " " + s + " " + s.equals(new Box(3, 4)) + " " + (s instanceof Box(int w, var h) ? w + h : -1));
        for (Color c : Color.values()) Out.line(c + " " + c.ordinal() + " " + c.more() + " " + c.getDeclaringClass() .getSimpleName() + " " + switch (c) { case RED -> 1; case GREEN -> 2; default -> 3; });
        Out.line(Color.valueOf("BLUE"));
        for (int i = 0; i < 8; i++) { try { Out.line(tried(i)); } catch (RuntimeException e) { Out.line("outside " + e.getClass().getName()); } }
        Out.line(depth(5000));
        long big = 1L << 40; big ^= 0x1234567890L; Out.line(big + " " + (int) big + " " + (big >>> 3) + " " + (-big >> 5) + " " + -big % 1000 + " " + (byte) big + " " + (short) big + " " + (char) 97);
        Out.line((int) 1e20 + " " + (long) Double.NaN + " " + (int) -1.9f + " " + 7.5 % 2 + " " + -7.5f % 2 + " " + 1e300 * 1e10 + " " + 0.1f + " " + (double) 0.1f + " " + 100.0 / 3);
        Object o = 42; String kind = switch (o) { case String s -> "text"; case Integer i when i > 50 -> "big"; case Integer i -> "int " + i; default -> "other"; }; Out.line(kind);
        switch ("two") { case "one": Out.line(1); case "two": Out.line(2); case "three": Out.line(3); break; default: Out.line(4); }
        Runnable r = () -> Out.line("lambda " + kind); r.run();
        java.util.function.Function<Integer, String> f = Integer::toHexString; Out.line(f.andThen(String::toUpperCase).apply(48879));
        java.util.function.IntBinaryOperator add = Math::max; Out.line(add.applyAsInt(3, 9));
        Out.line(Integer.MIN_VALUE + " " + Long.MIN_VALUE + " " + Integer.MIN_VALUE / -1 + " " + Integer.MIN_VALUE % -1 + " " + Integer.parseInt("-2147483648") + " " + Long.toHexString(-1));
    }
}
