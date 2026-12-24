package puffkin.bukkit;

import java.util.logging.Level;
import org.bukkit.Server;
import org.bukkit.command.ConsoleCommandSender;

public final class Console implements ConsoleCommandSender {
    public static final Console INSTANCE = new Console();

    private Console() {}

    public void sendMessage(String message) {
        Log.print(Level.INFO, String.valueOf(message));
    }

    public void sendMessage(String... messages) {
        for (String message : messages) {
            sendMessage(message);
        }
    }

    public Server getServer() {
        return RunningServer.INSTANCE;
    }

    public String getName() {
        return "CONSOLE";
    }

    public boolean isOp() {
        return true;
    }

    public boolean hasPermission(String name) {
        return true;
    }
}
