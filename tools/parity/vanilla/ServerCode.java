import java.io.IOException;
import java.lang.classfile.ClassFile;
import java.lang.classfile.ClassModel;
import java.lang.classfile.CodeElement;
import java.lang.classfile.CodeModel;
import java.lang.classfile.Instruction;
import java.lang.classfile.Label;
import java.lang.classfile.MethodModel;
import java.lang.classfile.Opcode;
import java.lang.classfile.TypeKind;
import java.lang.classfile.instruction.BranchInstruction;
import java.lang.classfile.instruction.ConstantInstruction;
import java.lang.classfile.instruction.ExceptionCatch;
import java.lang.classfile.instruction.FieldInstruction;
import java.lang.classfile.instruction.InvokeDynamicInstruction;
import java.lang.classfile.instruction.InvokeInstruction;
import java.lang.classfile.instruction.LabelTarget;
import java.lang.classfile.instruction.LineNumber;
import java.lang.classfile.instruction.LoadInstruction;
import java.lang.classfile.instruction.LookupSwitchInstruction;
import java.lang.classfile.instruction.NewObjectInstruction;
import java.lang.classfile.instruction.ReturnInstruction;
import java.lang.classfile.instruction.StoreInstruction;
import java.lang.classfile.instruction.SwitchCase;
import java.lang.classfile.instruction.TableSwitchInstruction;
import java.lang.classfile.instruction.ThrowInstruction;
import java.lang.classfile.instruction.TypeCheckInstruction;
import java.lang.constant.ClassDesc;
import java.lang.constant.ConstantDesc;
import java.lang.constant.DirectMethodHandleDesc;
import java.lang.invoke.MethodType;
import java.lang.reflect.AccessFlag;
import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Collections;
import java.util.Deque;
import java.util.HashMap;
import java.util.HashSet;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Optional;
import java.util.Set;
import java.util.jar.JarEntry;
import java.util.jar.JarFile;
import java.util.regex.Pattern;
import java.util.stream.IntStream;

/**
 * Finds the code that a dedicated server can run.
 *
 * <p>The server jar also has code for the client, tooltips, debugging and the data generators.
 * This follows every call from the server's main method. A call on an object can end up in each
 * class that is created somewhere, so the result has too much code rather than too little.
 */
final class ServerCode {
  private static final class Type {
    String parent;
    final List<String> interfaces = new ArrayList<>();
    final Map<String, MethodModel> methods = new HashMap<>();
  }

  /** Crash reports, profiler reports, what a debug client can show and examples of arguments. */
  private static final Pattern FOR_DEVELOPERS =
      Pattern.compile(
          "(lambda\\$)?(fillCrashReportCategory|fillReportDetails|saveDebugReport|registerDebugValues"
              + "|debugFuturesAndCreateReportedException|printFullDetailsToLog|getWatchdogStats"
              + "|getTypeCount|debugInfoBuilder|createDebugStreamCodec|sendDebugInfo"
              + "|debugBlockIntersection|getExamples)(\\$\\d+)?");

  private static final ClassDesc LEVEL = ClassDesc.of("net.minecraft.world.level.Level");

  private final Map<String, Type> types = new HashMap<>();
  private final Map<String, Set<String>> ancestors = new HashMap<>();
  private final Map<String, Set<String>> descendants = new HashMap<>();
  private final Set<String> initialized = new HashSet<>();
  private final Set<String> created = new HashSet<>();
  private final Map<String, Set<String>> called = new HashMap<>();
  private final Map<String, Set<Integer>> lines = new HashMap<>();
  private final Deque<String> waiting = new ArrayDeque<>();

  ServerCode(JarFile jar) throws IOException {
    for (JarEntry entry : Collections.list(jar.entries())) {
      if (entry.getName().endsWith(".class")) {
        ClassModel model = ClassFile.of().parse(jar.getInputStream(entry).readAllBytes());
        Type type = new Type();
        type.parent = model.superclass().map(parent -> parent.asInternalName()).orElse(null);
        model.interfaces().forEach(i -> type.interfaces.add(i.asInternalName()));
        for (MethodModel method : model.methods()) {
          type.methods.put(
              method.methodName().stringValue() + method.methodType().stringValue(), method);
        }
        types.put(model.thisClass().asInternalName(), type);
      }
    }
    for (String name : types.keySet()) {
      for (String ancestor : ancestors(name)) {
        descendants.computeIfAbsent(ancestor, key -> new HashSet<>()).add(name);
      }
    }
    call("net/minecraft/server/Main", "main([Ljava/lang/String;)V", false);
    while (!waiting.isEmpty()) {
      follow(waiting.remove());
    }
  }

  /** Whether the server can run a line of a method, named by its signature. */
  boolean runs(String type, String method, int line) {
    return lines.getOrDefault(type + "." + method, Set.of()).contains(line);
  }

  static boolean isForDevelopers(String method) {
    return FOR_DEVELOPERS.matcher(method).matches();
  }

  private Set<String> ancestors(String name) {
    Set<String> known = ancestors.get(name);
    if (known != null) {
      return known;
    }
    Set<String> found = new LinkedHashSet<>(Set.of(name));
    Type type = types.get(name);
    if (type != null) {
      if (type.parent != null) {
        found.addAll(ancestors(type.parent));
      }
      type.interfaces.forEach(i -> found.addAll(ancestors(i)));
    } else {
      Class<?> library = library(name);
      if (library != null) {
        if (library.getSuperclass() != null) {
          found.addAll(ancestors(library.getSuperclass().getName().replace('.', '/')));
        }
        for (Class<?> i : library.getInterfaces()) {
          found.addAll(ancestors(i.getName().replace('.', '/')));
        }
      }
    }
    ancestors.put(name, found);
    return found;
  }

  private static Class<?> library(String name) {
    try {
      return Class.forName(name.replace('/', '.'), false, ServerCode.class.getClassLoader());
    } catch (ClassNotFoundException | LinkageError e) {
      return null;
    }
  }

  /** The method that a call on an object of this type runs. */
  private String resolve(String name, String method) {
    for (String at = name; types.containsKey(at); at = types.get(at).parent) {
      if (types.get(at).methods.containsKey(method)) {
        return at + "." + method;
      }
    }
    for (String ancestor : ancestors(name)) {
      Type type = types.get(ancestor);
      if (type != null
          && type.methods.containsKey(method)
          && type.methods.get(method).code().isPresent()) {
        return ancestor + "." + method;
      }
    }
    return null;
  }

  private void reach(String method) {
    // The server loads the list of data generators, but only their own program calls them.
    if (method != null
        && !method.contains("Lnet/minecraft/data/worldgen/BootstrapContext;")
        && !isForDevelopers(method.substring(method.indexOf('.') + 1, method.indexOf('(')))
        && lines.putIfAbsent(method, new HashSet<>()) == null) {
      waiting.add(method);
    }
  }

  private void initialize(String name) {
    Type type = types.get(name);
    if (type != null && initialized.add(name)) {
      if (type.methods.containsKey("<clinit>()V")) {
        reach(name + ".<clinit>()V");
      }
      if (type.parent != null) {
        initialize(type.parent);
      }
    }
  }

  private void create(String name) {
    if (!types.containsKey(name) || !created.add(name)) {
      return;
    }
    initialize(name);
    for (String ancestor : ancestors(name)) {
      called.getOrDefault(ancestor, Set.of()).forEach(method -> reach(resolve(name, method)));
      Class<?> library = types.containsKey(ancestor) ? null : library(ancestor);
      if (library != null) {
        // Libraries can call everything that they declare.
        for (Method method : library.getDeclaredMethods()) {
          if ((method.getModifiers() & (Modifier.STATIC | Modifier.PRIVATE)) == 0) {
            MethodType type =
                MethodType.methodType(method.getReturnType(), method.getParameterTypes());
            reach(resolve(name, method.getName() + type.toMethodDescriptorString()));
          }
        }
      }
    }
  }

  private void call(String owner, String method, boolean virtual) {
    initialize(owner);
    if (!virtual) {
      reach(resolve(owner, method));
    } else if (called.computeIfAbsent(owner, key -> new HashSet<>()).add(method)) {
      for (String type : descendants.getOrDefault(owner, Set.of())) {
        if (created.contains(type)) {
          reach(resolve(type, method));
        }
      }
    }
  }

  private void follow(String name) {
    int dot = name.indexOf('.');
    MethodModel method = types.get(name.substring(0, dot)).methods.get(name.substring(dot + 1));
    if (method == null || method.code().isEmpty()) {
      return;
    }
    for (CodeElement element : onServer(method, lines.get(name))) {
      switch (element) {
        case InvokeInstruction i ->
            call(
                name(i.owner().asSymbol()),
                i.name().stringValue() + i.type().stringValue(),
                i.opcode() == Opcode.INVOKEVIRTUAL || i.opcode() == Opcode.INVOKEINTERFACE);
        case NewObjectInstruction i -> create(i.className().asInternalName());
        case FieldInstruction i -> initialize(i.owner().asInternalName());
        case InvokeDynamicInstruction i -> {
          create(name(i.typeSymbol().returnType()));
          for (ConstantDesc argument : i.bootstrapArgs()) {
            if (argument instanceof DirectMethodHandleDesc handle) {
              follow(handle);
            }
          }
        }
        case ConstantInstruction i when i.constantValue() instanceof ClassDesc type ->
            reflect(name(type));
        default -> {}
      }
    }
  }

  private void follow(DirectMethodHandleDesc handle) {
    String owner = name(handle.owner());
    String method = handle.methodName() + handle.lookupDescriptor();
    switch (handle.kind()) {
      case CONSTRUCTOR -> {
        create(owner);
        call(owner, "<init>" + handle.lookupDescriptor(), false);
      }
      case VIRTUAL, INTERFACE_VIRTUAL -> {
        call(owner, method, true);
        call(owner, method, false);
      }
      case STATIC, INTERFACE_STATIC, SPECIAL, INTERFACE_SPECIAL -> call(owner, method, false);
      default -> initialize(owner);
    }
  }

  /** The phases of the dragon are only created from their class. */
  private void reflect(String name) {
    initialize(name);
    if (ancestors(name).contains(
        "net/minecraft/world/entity/boss/enderdragon/phases/DragonPhaseInstance")) {
      create(name);
      for (String method : types.get(name).methods.keySet()) {
        if (method.startsWith("<init>")) {
          reach(name + "." + method);
        }
      }
    }
  }

  private static String name(ClassDesc type) {
    String descriptor = type.descriptorString().replace("[", "");
    return descriptor.startsWith("L")
        ? descriptor.substring(1, descriptor.length() - 1)
        : descriptor;
  }

  /** The code of a method that can run on a server. Adds its lines to {@code lines}. */
  private static List<CodeElement> onServer(MethodModel method, Set<Integer> lines) {
    CodeModel code = method.code().orElseThrow();
    List<CodeElement> all = code.elementList();
    Map<Label, Integer> places = new HashMap<>();
    for (int i = 0; i < all.size(); i++) {
      if (all.get(i) instanceof LabelTarget target) {
        places.put(target.label(), i);
      }
    }
    boolean[] runs = new boolean[all.size()];
    Deque<Integer> next = new ArrayDeque<>(List.of(0));
    while (true) {
      if (next.isEmpty()) {
        next.addAll(handlers(code, places, runs));
      }
      if (next.isEmpty()) {
        break;
      }
      int at = next.remove();
      if (at >= runs.length || runs[at]) {
        continue;
      }
      runs[at] = true;
      switch (all.get(at)) {
        case BranchInstruction branch -> {
          boolean always = branch.opcode() == Opcode.GOTO || branch.opcode() == Opcode.GOTO_W;
          Optional<Boolean> answer = always ? Optional.of(true) : answer(method, all, at);
          boolean jumps = always || answer.isPresent() && answer.get() == (branch.opcode() == Opcode.IFNE);
          if (jumps || answer.isEmpty()) {
            next.add(places.get(branch.target()));
          }
          if (!jumps) {
            next.add(at + 1);
          }
        }
        case TableSwitchInstruction s -> jump(next, places, s.defaultTarget(), s.cases());
        case LookupSwitchInstruction s -> jump(next, places, s.defaultTarget(), s.cases());
        case ReturnInstruction _, ThrowInstruction _ -> {}
        default -> next.add(at + 1);
      }
    }
    List<CodeElement> found = new ArrayList<>();
    int line = -1;
    for (int i = 0; i < runs.length; i++) {
      if (all.get(i) instanceof LineNumber number) {
        line = number.line();
      }
      if (runs[i]) {
        found.add(all.get(i));
        if (all.get(i) instanceof Instruction) {
          lines.add(line);
        }
      }
    }
    return found;
  }

  /** The handlers that don't run yet, although code that they guard does. */
  private static List<Integer> handlers(
      CodeModel code, Map<Label, Integer> places, boolean[] runs) {
    List<Integer> found = new ArrayList<>();
    for (ExceptionCatch handler : code.exceptionHandlers()) {
      int start = places.get(handler.handler());
      IntStream guarded = IntStream.range(places.get(handler.tryStart()), places.get(handler.tryEnd()));
      if (!runs[start] && guarded.anyMatch(i -> runs[i])) {
        found.add(start);
      }
    }
    return found;
  }

  private static void jump(
      Deque<Integer> next, Map<Label, Integer> places, Label other, List<SwitchCase> cases) {
    next.add(places.get(other));
    cases.forEach(c -> next.add(places.get(c.target())));
  }

  /** What a branch checks, as far as a server always gives the same answer. */
  private static Optional<Boolean> answer(MethodModel method, List<CodeElement> all, int branch) {
    Opcode opcode = ((BranchInstruction) all.get(branch)).opcode();
    int before = previous(all, branch);
    if (before < 0 || opcode != Opcode.IFEQ && opcode != Opcode.IFNE) {
      return Optional.empty();
    }
    boolean client =
        switch (all.get(before)) {
          case InvokeInstruction call -> call.name().equalsString("isClientSide");
          case FieldInstruction field ->
              field.owner().asInternalName().equals("net/minecraft/SharedConstants")
                  && field.name().stringValue().toUpperCase(Locale.ROOT).startsWith("DEBUG");
          default -> false;
        };
    boolean server =
        all.get(before) instanceof TypeCheckInstruction check
            && check.opcode() == Opcode.INSTANCEOF
            && check.type().asInternalName().equals("net/minecraft/server/level/ServerLevel")
            && isLevel(method, all, previous(all, before));
    return client || server ? Optional.of(server) : Optional.empty();
  }

  /** Whether an instruction gives a {@code Level}, which is a {@code ServerLevel} on a server. */
  private static boolean isLevel(MethodModel method, List<CodeElement> all, int at) {
    if (at < 0) {
      return false;
    }
    return switch (all.get(at)) {
      case InvokeInstruction call -> call.typeSymbol().returnType().equals(LEVEL);
      case FieldInstruction field -> field.typeSymbol().equals(LEVEL);
      case LoadInstruction load -> {
        int stored = previous(all, at);
        if (stored >= 0
            && all.get(stored) instanceof StoreInstruction store
            && store.slot() == load.slot()) {
          yield isLevel(method, all, previous(all, stored));
        }
        int slot = method.flags().has(AccessFlag.STATIC) ? 0 : 1;
        for (ClassDesc parameter : method.methodTypeSymbol().parameterList()) {
          if (slot == load.slot()) {
            yield parameter.equals(LEVEL);
          }
          slot += TypeKind.from(parameter).slotSize();
        }
        yield false;
      }
      default -> false;
    };
  }

  private static int previous(List<CodeElement> all, int at) {
    do {
      at--;
    } while (at >= 0 && !(all.get(at) instanceof Instruction));
    return at;
  }
}
