package dev.soulshale.extractor.golden;

import com.google.gson.JsonParser;
import java.io.BufferedReader;
import java.io.ByteArrayOutputStream;
import java.io.InputStreamReader;
import java.io.PrintStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import net.minecraft.SharedConstants;
import net.minecraft.gametest.framework.GameTestTicker;
import net.minecraft.server.Bootstrap;
import org.jacoco.agent.rt.IAgent;
import org.jacoco.agent.rt.RT;

/**
 * Records scenarios with Soulshale's recorder and saves which of vanilla's code each one ran.
 *
 * <p>Each input line is {@code <scenario.json>\t<trace.json>\t<coverage.exec>} and is answered
 * with {@code @@done} or {@code @@failed <reason>}. A line that starts with an area of {@link
 * WorldSweep} or {@link OwnSweep}, {@code
 * <kind>:<seed>:<x>:<z>:<size>\t<folder>\t<coverage.exec>}, records generated chunks instead.
 * What ran before the first scenario counts for {@code idle.json}. It has to be in this package
 * because {@link ScenarioRecorder#record} is not public.
 */
public final class CoverageRecorder {
  private CoverageRecorder() {}

  public static void main(String[] args) throws Exception {
    // The bootstrap sends System.out to the log, the answers go to the real output.
    PrintStream reply = System.out;
    StaticGuard.start();
    SharedConstants.tryDetectVersion();
    Bootstrap.bootStrap();
    IAgent coverage = RT.getAgent();
    byte[] startup = coverage.getExecutionData(true);
    BufferedReader in =
        new BufferedReader(new InputStreamReader(System.in, StandardCharsets.UTF_8));
    String line;
    while ((line = in.readLine()) != null) {
      String[] paths = line.split("\t");
      String answer = "@@done";
      try {
        // Tests that `/test` started would go on in the world of the next scenario.
        GameTestTicker.SINGLETON.clear();
        coverage.reset();
        if (paths[0].matches("\\w+(:-?\\d+){4}")) {
          if (OwnSweep.records(paths[0])) {
            OwnSweep.record(Path.of(paths[1]), paths[0]);
          } else {
            WorldSweep.main(new String[] {paths[1], paths[0]});
          }
        } else {
          Path scenario = Path.of(paths[0]);
          String trace =
              ScenarioRecorder.record(
                  JsonParser.parseString(Files.readString(scenario)).getAsJsonObject(),
                  scenario.getParent());
          String changed = StaticGuard.check();
          if (changed != null) {
            throw new IllegalStateException(changed);
          }
          Files.writeString(Path.of(paths[1]), trace, StandardCharsets.UTF_8);
        }
        ByteArrayOutputStream ran = new ByteArrayOutputStream();
        if (Path.of(paths[2]).endsWith("idle.exec")) {
          ran.write(startup);
        }
        ran.write(coverage.getExecutionData(true));
        Files.write(Path.of(paths[2]), ran.toByteArray());
      } catch (Exception | AssertionError e) {
        answer = "@@failed " + ScenarioRecorder.describe(e).replaceAll("\\s+", " ");
      }
      reply.println(answer);
      reply.flush();
    }
    // The servers leave worker threads behind.
    System.exit(0);
  }
}
