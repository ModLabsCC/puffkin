package org.bukkit.command;

import java.util.ArrayList;
import java.util.List;
import puffkin.bukkit.Completions;

public abstract class Command {
    private final String name;
    private String label;
    private List<String> aliases = new ArrayList<>();
    private String permission;
    protected String description = "";
    protected String usageMessage;

    protected Command(String name) {
        this.name = name;
        this.label = name;
        this.usageMessage = "/" + name;
    }

    public List<String> tabComplete(CommandSender sender, String alias, String[] args) {
        if (sender == null || alias == null || args == null) {
            throw new IllegalArgumentException(
                sender == null ? "Sender cannot be null" : alias == null ? "Alias cannot be null"
                    : "Arguments cannot be null");
        }
        return args.length == 0 ? List.of() : Completions.players(sender, args[args.length - 1]);
    }

    public abstract boolean execute(CommandSender sender, String label, String[] args);

    public String getName() {
        return name;
    }

    public String getLabel() {
        return label;
    }

    public List<String> getAliases() {
        return aliases;
    }

    public Command setAliases(List<String> aliases) {
        this.aliases = aliases;
        return this;
    }

    public String getDescription() {
        return description;
    }

    public Command setDescription(String description) {
        this.description = description == null ? "" : description;
        return this;
    }

    public String getUsage() {
        return usageMessage;
    }

    public Command setUsage(String usage) {
        this.usageMessage = usage == null ? "" : usage;
        return this;
    }

    public String getPermission() {
        return permission;
    }

    public void setPermission(String permission) {
        this.permission = permission;
    }

    public boolean testPermissionSilent(CommandSender target) {
        if (permission == null || permission.isEmpty()) {
            return true;
        }
        for (int start = 0; start <= permission.length();) {
            int end = permission.indexOf(';', start);
            end = end < 0 ? permission.length() : end;
            if (target.hasPermission(permission.substring(start, end))) {
                return true;
            }
            start = end + 1;
        }
        return false;
    }

    public boolean testPermission(CommandSender target) {
        if (testPermissionSilent(target)) {
            return true;
        }
        target.sendMessage("\u00A7cI'm sorry, but you do not have permission to perform this"
            + " command. Please contact the server administrators if you believe that this is in"
            + " error.");
        return false;
    }

    public String toString() {
        return getClass().getName() + '(' + name + ')';
    }
}
