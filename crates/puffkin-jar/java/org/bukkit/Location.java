package org.bukkit;

import org.bukkit.block.Block;
import puffkin.bukkit.LoadedWorld;

public class Location implements Cloneable {
    private World world;
    private double x, y, z;
    private float pitch, yaw;

    public Location(World world, double x, double y, double z) {
        this(world, x, y, z, 0, 0);
    }

    public Location(World world, double x, double y, double z, float yaw, float pitch) {
        this.world = world;
        this.x = x;
        this.y = y;
        this.z = z;
        this.pitch = pitch;
        this.yaw = yaw;
    }

    public void setWorld(World world) {
        this.world = world;
    }

    public boolean isWorldLoaded() {
        return world != null && Bukkit.getWorld(world.getUID()) != null;
    }

    public World getWorld() {
        if (world != null && !isWorldLoaded()) {
            throw new IllegalArgumentException("World unloaded");
        }
        return world;
    }

    public Block getBlock() {
        return getWorld().getBlockAt(this);
    }

    public void setX(double x) {
        this.x = x;
    }

    public double getX() {
        return x;
    }

    public int getBlockX() {
        return locToBlock(x);
    }

    public void setY(double y) {
        this.y = y;
    }

    public double getY() {
        return y;
    }

    public int getBlockY() {
        return locToBlock(y);
    }

    public void setZ(double z) {
        this.z = z;
    }

    public double getZ() {
        return z;
    }

    public int getBlockZ() {
        return locToBlock(z);
    }

    public void setYaw(float yaw) {
        this.yaw = yaw;
    }

    public float getYaw() {
        return yaw;
    }

    public void setPitch(float pitch) {
        this.pitch = pitch;
    }

    public float getPitch() {
        return pitch;
    }

    public Location add(Location other) {
        checkWorld(other, "add");
        return add(other.x, other.y, other.z);
    }

    public Location add(double x, double y, double z) {
        this.x += x;
        this.y += y;
        this.z += z;
        return this;
    }

    public Location subtract(Location other) {
        checkWorld(other, "add");
        return subtract(other.x, other.y, other.z);
    }

    private void checkWorld(Location other, String use) {
        if (other == null || other.getWorld() != getWorld()) {
            throw new IllegalArgumentException("Cannot " + use + " Locations of differing worlds");
        }
    }

    public Location subtract(double x, double y, double z) {
        this.x -= x;
        this.y -= y;
        this.z -= z;
        return this;
    }

    public double length() {
        return Math.sqrt(lengthSquared());
    }

    public double lengthSquared() {
        return x * x + y * y + z * z;
    }

    public double distance(Location other) {
        return Math.sqrt(distanceSquared(other));
    }

    public double distanceSquared(Location other) {
        if (other == null) {
            throw new IllegalArgumentException("Cannot measure distance to a null location");
        }
        World here = getWorld(), there = other.getWorld();
        if (here == null || there == null) {
            throw new IllegalArgumentException("Cannot measure distance to a null world");
        }
        if (here != there) {
            throw new IllegalArgumentException("Cannot measure distance between "
                + LoadedWorld.key(here) + " and " + LoadedWorld.key(there));
        }
        double x = this.x - other.x, y = this.y - other.y, z = this.z - other.z;
        return x * x + y * y + z * z;
    }

    public Location multiply(double factor) {
        x *= factor;
        y *= factor;
        z *= factor;
        return this;
    }

    public Location zero() {
        x = 0;
        y = 0;
        z = 0;
        return this;
    }

    public boolean equals(Object object) {
        return object != null && getClass() == object.getClass() && object instanceof Location other
            && java.util.Objects.equals(world, other.world)
            && Double.doubleToLongBits(x) == Double.doubleToLongBits(other.x)
            && Double.doubleToLongBits(y) == Double.doubleToLongBits(other.y)
            && Double.doubleToLongBits(z) == Double.doubleToLongBits(other.z)
            && Float.floatToIntBits(pitch) == Float.floatToIntBits(other.pitch)
            && Float.floatToIntBits(yaw) == Float.floatToIntBits(other.yaw);
    }

    public int hashCode() {
        int hash = 19 * 3 + (world != null ? world.hashCode() : 0);
        hash = 19 * hash + bits(x);
        hash = 19 * hash + bits(y);
        hash = 19 * hash + bits(z);
        hash = 19 * hash + Float.floatToIntBits(pitch);
        return 19 * hash + Float.floatToIntBits(yaw);
    }

    private static int bits(double value) {
        long bits = Double.doubleToLongBits(value);
        return (int) (bits ^ bits >>> 32);
    }

    public String toString() {
        return "Location{world=" + world + ",x=" + x + ",y=" + y + ",z=" + z + ",pitch=" + pitch
            + ",yaw=" + yaw + '}';
    }

    public Location clone() {
        return new Location(world, x, y, z, yaw, pitch);
    }

    public static int locToBlock(double place) {
        int cut = (int) place;
        return cut == place ? cut : cut - (int) (Double.doubleToRawLongBits(place) >>> 63);
    }

    public static float normalizeYaw(float yaw) {
        yaw %= 360.0f;
        if (yaw >= 180.0f) {
            yaw -= 360.0f;
        } else if (yaw < -180.0f) {
            yaw += 360.0f;
        }
        return yaw;
    }

    public static float normalizePitch(float pitch) {
        return pitch > 90.0f ? 90.0f : pitch < -90.0f ? -90.0f : pitch;
    }
}
