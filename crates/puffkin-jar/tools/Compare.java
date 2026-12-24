import java.lang.classfile.*;
import java.lang.reflect.AccessFlag;
import java.nio.file.*;
import java.util.*;
import java.util.zip.ZipFile;

/**
 * Compares the library with the classes it stands for.
 *
 * <p>{@code java Compare.java <library> <out> <jar...>} writes the methods that the library lacks,
 * and prints everything that would make a plugin act differently.
 */
public class Compare {
    static final Map<String, Optional<ClassModel>> REAL = new HashMap<>(), OURS = new HashMap<>();
    static final List<ZipFile> JARS = new ArrayList<>();
    static Path library;
    static int problems;
    /** What the library itself needs in classes that plugins see. */
    static final Set<String> KNOWN = Set.of("java/lang/Class.of(I)Ljava/lang/Class;",
        "org/bukkit/command/PluginCommand.make(Ljava/lang/String;Lorg/bukkit/plugin/Plugin;)"
            + "Lorg/bukkit/command/PluginCommand;",
        "org/bukkit/event/block/BlockPlaceEvent.make(Lorg/bukkit/block/Block;"
            + "Lorg/bukkit/entity/Player;)Lorg/bukkit/event/block/BlockPlaceEvent;",
        "org/bukkit/plugin/PluginDescriptionFile.<init>(Lpuffkin/bukkit/Description;)V",
        "org/bukkit/plugin/java/JavaPlugin.enable(Lorg/bukkit/plugin/java/JavaPlugin;Z)V");

    static ClassModel real(String name) throws Exception {
        if (!REAL.containsKey(name)) {
            byte[] bytes = null;
            for (ZipFile jar : JARS) {
                var entry = jar.getEntry(name + ".class");
                if (entry != null && bytes == null) {
                    bytes = jar.getInputStream(entry).readAllBytes();
                }
            }
            if (bytes == null) {
                try (var in = ClassLoader.getSystemResourceAsStream(name + ".class")) {
                    bytes = in == null ? null : in.readAllBytes();
                }
            }
            REAL.put(name, Optional.ofNullable(bytes).map(ClassFile.of()::parse));
        }
        return REAL.get(name).orElse(null);
    }

    static ClassModel ours(String name) throws Exception {
        if (!OURS.containsKey(name)) {
            Path file = library.resolve(name + ".class");
            OURS.put(name, Files.exists(file)
                ? Optional.of(ClassFile.of().parse(Files.readAllBytes(file))) : Optional.empty());
        }
        return OURS.get(name).orElse(null);
    }

    interface Source {
        ClassModel find(String name) throws Exception;
    }

    /** The class and all it extends and implements. */
    static LinkedHashSet<String> line(String name, Source source) throws Exception {
        LinkedHashSet<String> all = new LinkedHashSet<>();
        Deque<String> open = new ArrayDeque<>(List.of(name));
        while (!open.isEmpty()) {
            String next = open.poll();
            ClassModel model = source.find(next);
            if (all.add(next) && model != null) {
                model.superclass().ifPresent(c -> open.add(c.asInternalName()));
                model.interfaces().forEach(c -> open.add(c.asInternalName()));
            }
        }
        return all;
    }

    static boolean has(int flags, AccessFlag flag) {
        return (flags & flag.mask()) != 0;
    }

    static String key(MethodModel method) {
        return method.methodName().stringValue() + method.methodType().stringValue();
    }

    static Map<String, Integer> methods(String name, Source source) throws Exception {
        Map<String, Integer> all = new LinkedHashMap<>();
        for (String owner : line(name, source)) {
            ClassModel model = source.find(owner);
            if (model != null) {
                for (MethodModel method : model.methods()) {
                    int flags = method.flags().flagsMask();
                    boolean isOwn = owner.equals(name);
                    boolean isInit = method.methodName().stringValue().startsWith("<");
                    if (!has(flags, AccessFlag.PRIVATE) && (isOwn || !isInit)) {
                        // What a class writes comes before what an interface asks for
                        all.merge(key(method), flags, (first, second) ->
                            has(first, AccessFlag.ABSTRACT) && !model.flags().has(AccessFlag.INTERFACE)
                                ? second : first);
                    }
                }
            }
        }
        return all;
    }

    static void problem(String text) {
        problems++;
        System.out.println(text);
    }

    public static void main(String[] args) throws Exception {
        library = Path.of(args[0]);
        for (int i = 2; i < args.length; i++) {
            JARS.add(new ZipFile(args[i]));
        }
        List<String> names;
        try (var files = Files.walk(library)) {
            names = files.filter(f -> f.toString().endsWith(".class"))
                .map(f -> library.relativize(f).toString().replace('\\', '/').replace(".class", ""))
                .filter(n -> !n.startsWith("wit/") && !n.startsWith("puffkin/")).sorted().toList();
        }
        List<String> absent = new ArrayList<>();
        for (String name : names) {
            ClassModel real = real(name), ours = ours(name);
            int mine = ours.flags().flagsMask();
            if (real == null) {
                // A plugin cannot name what is not public
                if (has(mine, AccessFlag.PUBLIC)) {
                    problem("not in Java: " + name);
                }
                continue;
            }
            int theirs = real.flags().flagsMask();
            if (!has(theirs, AccessFlag.PUBLIC)) {
                continue;
            }
            int kind = AccessFlag.ABSTRACT.mask() | AccessFlag.FINAL.mask()
                | AccessFlag.INTERFACE.mask() | AccessFlag.PUBLIC.mask() | AccessFlag.ENUM.mask();
            if (has(mine, AccessFlag.ENUM)) {
                kind &= ~AccessFlag.FINAL.mask();
            }
            if (((mine ^ theirs) & kind) != 0) {
                problem("modifiers of " + name);
            }
            Set<String> expected = line(name, Compare::real), found = line(name, Compare::ours);
            for (String type : expected) {
                if (!found.contains(type) && ours(type) != null) {
                    problem(name + " is a " + type);
                }
            }
            for (String type : found) {
                ClassModel other = ours(type);
                if (!expected.contains(type) && other != null
                    && has(other.flags().flagsMask(), AccessFlag.PUBLIC)
                    && !type.startsWith("puffkin/")) {
                    problem(name + " is no " + type);
                }
            }
            Map<String, Integer> has = methods(name, Compare::ours);
            Map<String, Integer> needs = methods(name, Compare::real);
            for (var method : needs.entrySet()) {
                Integer flags = has.get(method.getKey());
                int wanted = method.getValue();
                boolean isBridge = has(wanted, AccessFlag.SYNTHETIC);
                if (flags == null) {
                    absent.add(name + "." + method.getKey());
                    if (has(theirs, AccessFlag.INTERFACE) && has(wanted, AccessFlag.ABSTRACT)
                        && has(mine, AccessFlag.INTERFACE) && real.methods().stream()
                            .filter(m -> m.flags().has(AccessFlag.ABSTRACT)).count() == 1) {
                        problem("the only method of " + name + " is missing");
                    }
                    continue;
                }
                int same = AccessFlag.STATIC.mask() | (isBridge ? 0 : AccessFlag.FINAL.mask());
                boolean isEnumOrFinal = has(theirs, AccessFlag.FINAL);
                if (((flags ^ wanted) & (isEnumOrFinal ? AccessFlag.STATIC.mask() : same)) != 0) {
                    problem("modifiers of " + name + "." + method.getKey());
                }
                boolean mustWrite = has(flags, AccessFlag.ABSTRACT);
                if (mustWrite != has(wanted, AccessFlag.ABSTRACT)
                    && !has(theirs, AccessFlag.FINAL) && !isBridge) {
                    problem((mustWrite ? "abstract here: " : "abstract in Java: ") + name + "."
                        + method.getKey());
                }
            }
            for (String method : has.keySet()) {
                boolean isOwn = ours.methods().stream().anyMatch(m -> key(m).equals(method));
                int flags = has.get(method);
                if (isOwn && !KNOWN.contains(name + "." + method) && !method.startsWith("puffkin$")
                    && !needs.containsKey(method) && !has(flags, AccessFlag.SYNTHETIC)
                    && (has(flags, AccessFlag.PUBLIC) || has(flags, AccessFlag.PROTECTED))) {
                    problem("only here: " + name + "." + method);
                }
            }
            Map<String, FieldModel> fields = new HashMap<>();
            real.fields().forEach(f -> fields.put(f.fieldName().stringValue(), f));
            for (FieldModel field : ours.fields()) {
                int flags = field.flags().flagsMask();
                FieldModel other = fields.get(field.fieldName().stringValue());
                boolean isSeen = has(flags, AccessFlag.PUBLIC) || has(flags, AccessFlag.PROTECTED);
                if (isSeen && (other == null
                    || !other.fieldType().stringValue().equals(field.fieldType().stringValue())
                    || other.flags().flagsMask() != flags)) {
                    problem("field " + name + "." + field.fieldName().stringValue());
                }
            }
        }
        Files.write(Path.of(args[1]), absent);
        System.out.println(names.size() + " classes, " + absent.size() + " methods absent, "
            + problems + " problems");
        System.exit(problems == 0 ? 0 : 1);
    }
}
