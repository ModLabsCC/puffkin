import java.nio.file.*;
import java.util.*;
import java.util.function.*;

/** Writes LetterData.java from what this Java knows. */
public class MakeLetters {
    static void put(StringBuilder out, int number) {
        if (number >= 0x8000) { out.append((char) (0x8000 | number >> 15)); number &= 0x7FFF; }
        out.append((char) number);
    }
    static String set(IntPredicate test) {
        var out = new StringBuilder();
        for (int c = 0; c <= 0x10FFFF; c++) if (test.test(c)) {
            int start = c; while (c <= 0x10FFFF && test.test(c)) c++;
            put(out, start); put(out, c - start);
        }
        return out.toString();
    }
    static String map(IntUnaryOperator f) {
        var points = new ArrayList<Integer>();
        for (int c = 128; c <= 0x10FFFF; c++) if (f.applyAsInt(c) != c) points.add(c);
        var out = new StringBuilder();
        for (int i = 0; i < points.size();) {
            int start = points.get(i), change = f.applyAsInt(start) - start, count = 1, step = 1;
            if (i + 1 < points.size() && f.applyAsInt(points.get(i + 1)) - points.get(i + 1) == change && points.get(i + 1) - start <= 2) step = points.get(i + 1) - start;
            while (i + count < points.size() && points.get(i + count) == start + count * step && f.applyAsInt(points.get(i + count)) - points.get(i + count) == change) count++;
            put(out, start); put(out, count); put(out, step); put(out, change << 1 ^ change >> 31);
            i += count;
        }
        return out.toString();
    }
    static String quote(String s) {
        var out = new StringBuilder("\"");
        for (char c : s.toCharArray()) out.append(c >= 32 && c < 127 && c != '"' && c != '\\' ? "" + c : c < 128 && c != '"' && c != '\\' ? String.format("\\%03o", (int) c) : String.format("\\u%04x", (int) c).replace("\\u0022", "\\\"").replace("\\u005c", "\\\\"));
        String text = out.append('"').toString();
        return text;
    }
    static String cp(int c) { return new String(Character.toChars(c)); }
    public static void main(String[] a) throws Exception {
        var types = new StringBuilder();
        for (int c = 0; c <= 0x10FFFF;) { int s = c, t = Character.getType(c); while (c <= 0x10FFFF && Character.getType(c) == t && (t != 9 || (c - s) % 10 == Character.digit(c, 10))) c++; put(types, c - s << 5 | t); }
        var special = new StringBuilder("\0");
        for (int c = 128; c < 0x10000; c++) { if (Character.isSurrogate((char) c)) continue; String u = cp(c).toUpperCase(Locale.ROOT); if (!u.equals(cp(Character.toUpperCase(c)))) special.append((char) c).append(u).append('\0'); }
        IntPredicate cased = c -> !(c >= 0xD800 && c < 0xE000) && (cp(c) + "\u03A3").toLowerCase(Locale.ROOT).endsWith("\u03C2");
        IntPredicate ignored = c -> !(c >= 0xD800 && c < 0xE000) && !(cp(c) + "\u03A3").toLowerCase(Locale.ROOT).endsWith("\u03C2") && ("a" + cp(c) + "\u03A3").toLowerCase(Locale.ROOT).endsWith("\u03C2");
        var out = new StringBuilder("package puffkin;\n\n/** Made by tools/MakeLetters.java. */\nfinal class LetterData {\n");
        var all = new LinkedHashMap<String, String>();
        all.put("TYPES", types.toString()); all.put("UPPER", map(Character::toUpperCase)); all.put("LOWER", map(Character::toLowerCase));
        all.put("OTHER_UPPER", set(c -> Character.isUpperCase(c) && Character.getType(c) != 1)); all.put("OTHER_LOWER", set(c -> Character.isLowerCase(c) && Character.getType(c) != 2));
        all.put("CASED", set(cased)); all.put("IGNORED", set(ignored)); all.put("SPECIAL", special.toString());
        all.forEach((k, v) -> { out.append("    static final String " + k + " = " + quote(v) + ";\n"); System.out.println(k + " " + v.length()); });
        Files.writeString(Path.of(a[0]), out.append("}\n").toString());
    }
}
