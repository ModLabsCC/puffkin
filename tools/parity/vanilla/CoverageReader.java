import com.google.gson.stream.JsonWriter;
import java.io.ByteArrayInputStream;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.BitSet;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;
import java.util.jar.JarEntry;
import java.util.jar.JarFile;
import java.util.stream.IntStream;
import java.util.stream.Stream;
import org.jacoco.cli.internal.core.analysis.Analyzer;
import org.jacoco.cli.internal.core.analysis.IClassCoverage;
import org.jacoco.cli.internal.core.analysis.IMethodCoverage;
import org.jacoco.cli.internal.core.data.ExecutionData;
import org.jacoco.cli.internal.core.data.ExecutionDataStore;
import org.jacoco.cli.internal.core.internal.data.CRC64;
import org.jacoco.cli.internal.core.tools.ExecFileLoader;

/**
 * Lists for every line of vanilla that a server can run which scenarios ran it.
 *
 * <p>Usage: {@code CoverageReader <server.jar> <folder with <scenario>.exec> <out.json>}. Equal
 * sets of scenarios are written once, as hex numbers whose lowest bit is the first scenario.
 */
public final class CoverageReader {
  private record Line(int number, int instructions, BitSet scenarios) {}

  private record Method(String name, String desc, List<Line> lines) {}

  private record Type(long id, byte[] bytes, List<Method> methods) {}

  private CoverageReader() {}

  public static void main(String[] args) throws Exception {
    Map<String, Type> types = new TreeMap<>();
    ServerCode server;
    try (JarFile jar = new JarFile(args[0])) {
      server = new ServerCode(jar);
      for (JarEntry entry : Collections.list(jar.entries())) {
        if (entry.getName().startsWith("net/minecraft/") && entry.getName().endsWith(".class")) {
          byte[] bytes = jar.getInputStream(entry).readAllBytes();
          for (IClassCoverage type : analyze(new ExecutionDataStore(), entry.getName(), bytes)) {
            types.put(type.getName(), new Type(CRC64.classId(bytes), bytes, methods(type)));
          }
        }
      }
    }
    List<Path> files;
    try (Stream<Path> all = Files.list(Path.of(args[1]))) {
      files = all.filter(file -> file.toString().endsWith(".exec")).sorted().toList();
    }
    IntStream.range(0, files.size()).parallel().forEach(i -> read(files.get(i), i, types));
    types.forEach(
        (name, type) -> {
          type.methods().removeIf(method -> ServerCode.isForDevelopers(method.name()));
          for (Method method : type.methods()) {
            String signature = method.name() + method.desc();
            method.lines().removeIf(
                line -> line.scenarios().isEmpty() && !server.runs(name, signature, line.number()));
          }
        });
    write(Path.of(args[2]), files, types);
  }

  private static List<IClassCoverage> analyze(ExecutionDataStore ran, String name, byte[] bytes)
      throws IOException {
    List<IClassCoverage> found = new ArrayList<>(1);
    try (InputStream in = new ByteArrayInputStream(bytes)) {
      new Analyzer(ran, found::add).analyzeClass(in, name);
    }
    return found;
  }

  private static List<Method> methods(IClassCoverage type) {
    List<Method> methods = new ArrayList<>();
    for (IMethodCoverage method : type.getMethods()) {
      List<Line> lines = new ArrayList<>();
      for (int n = method.getFirstLine(); n >= 0 && n <= method.getLastLine(); n++) {
        int instructions = method.getLine(n).getInstructionCounter().getTotalCount();
        if (instructions > 0) {
          lines.add(new Line(n, instructions, new BitSet()));
        }
      }
      methods.add(new Method(method.getName(), method.getDesc(), lines));
    }
    return methods;
  }

  private static void read(Path file, int scenario, Map<String, Type> types) {
    try {
      ExecFileLoader loader = new ExecFileLoader();
      loader.load(new File(file.toString()));
      ExecutionDataStore store = loader.getExecutionDataStore();
      for (ExecutionData data : store.getContents()) {
        Type type = types.get(data.getName());
        if (type == null || type.id() != data.getId() || !data.hasHits()) {
          continue;
        }
        for (IClassCoverage ran : analyze(store, data.getName(), type.bytes())) {
          int index = 0;
          for (IMethodCoverage method : ran.getMethods()) {
            for (Line line : type.methods().get(index++).lines()) {
              if (method.getLine(line.number()).getInstructionCounter().getCoveredCount() > 0) {
                synchronized (line.scenarios()) {
                  line.scenarios().set(scenario);
                }
              }
            }
          }
        }
      }
    } catch (IOException e) {
      throw new IllegalStateException(file.toString(), e);
    }
  }

  private static void write(Path out, List<Path> files, Map<String, Type> types)
      throws IOException {
    Map<BitSet, Integer> sets = new LinkedHashMap<>();
    try (JsonWriter json = new JsonWriter(Files.newBufferedWriter(out, StandardCharsets.UTF_8))) {
      json.beginObject().name("scenarios").beginArray();
      for (Path file : files) {
        json.value(file.getFileName().toString().replaceFirst("\\.exec$", ""));
      }
      json.endArray().name("classes").beginObject();
      for (Map.Entry<String, Type> type : types.entrySet()) {
        json.name(type.getKey()).beginArray();
        for (Method method : type.getValue().methods()) {
          json.beginArray().value(method.name()).value(method.desc());
          for (Line line : method.lines()) {
            json.value(line.number()).value(line.instructions());
            json.value(sets.computeIfAbsent(line.scenarios(), set -> sets.size()));
          }
          json.endArray();
        }
        json.endArray();
      }
      json.endObject().name("sets").beginArray();
      for (BitSet set : sets.keySet()) {
        byte[] bytes = set.toByteArray();
        StringBuilder hex = new StringBuilder("0");
        for (int i = bytes.length - 1; i >= 0; i--) {
          hex.append(String.format("%02x", bytes[i]));
        }
        json.value(hex.toString());
      }
      json.endArray().endObject();
    }
  }
}
