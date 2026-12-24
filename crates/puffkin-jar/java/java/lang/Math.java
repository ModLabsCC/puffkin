package java.lang;

import puffkin.Vm;

public final class Math {
    public static final double E = 2.718281828459045;
    public static final double PI = 3.141592653589793;

    private Math() {}

    public static int abs(int value) {
        return value < 0 ? -value : value;
    }

    public static long abs(long value) {
        return value < 0 ? -value : value;
    }

    public static float abs(float value) {
        return Vm.floatOfBits(Vm.floatBits(value) & 0x7FFFFFFF);
    }

    public static double abs(double value) {
        return Vm.abs(value);
    }

    public static int max(int a, int b) {
        return a >= b ? a : b;
    }

    public static long max(long a, long b) {
        return a >= b ? a : b;
    }

    public static float max(float a, float b) {
        if (a != a) {
            return a;
        }
        if (a == 0 && b == 0) {
            return Vm.floatOfBits(Vm.floatBits(a) & Vm.floatBits(b));
        }
        return a >= b ? a : b;
    }

    public static double max(double a, double b) {
        if (a != a) {
            return a;
        }
        if (a == 0 && b == 0) {
            return Vm.ofBits(Vm.bits(a) & Vm.bits(b));
        }
        return a >= b ? a : b;
    }

    public static int min(int a, int b) {
        return a <= b ? a : b;
    }

    public static long min(long a, long b) {
        return a <= b ? a : b;
    }

    public static float min(float a, float b) {
        if (a != a) {
            return a;
        }
        if (a == 0 && b == 0) {
            return Vm.floatOfBits(Vm.floatBits(a) | Vm.floatBits(b));
        }
        return a <= b ? a : b;
    }

    public static double min(double a, double b) {
        if (a != a) {
            return a;
        }
        if (a == 0 && b == 0) {
            return Vm.ofBits(Vm.bits(a) | Vm.bits(b));
        }
        return a <= b ? a : b;
    }

    public static int clamp(long value, int min, int max) {
        if (min > max) {
            throw new IllegalArgumentException(min + " > " + max);
        }
        return (int) min(max, max(value, min));
    }

    public static double clamp(double value, double min, double max) {
        if (!(min < max)) {
            if (min != min) {
                throw new IllegalArgumentException("min is NaN");
            }
            if (max != max) {
                throw new IllegalArgumentException("max is NaN");
            }
            if (Double.compare(min, max) > 0) {
                throw new IllegalArgumentException(min + " > " + max);
            }
        }
        return min(max, max(value, min));
    }

    public static double sqrt(double value) {
        return Vm.sqrt(value);
    }

    public static double floor(double value) {
        return Vm.floor(value);
    }

    public static double ceil(double value) {
        return Vm.ceil(value);
    }

    public static double rint(double value) {
        return Vm.rint(value);
    }

    public static long round(double value) {
        double down = Vm.floor(value);
        return (long) (value - down >= 0.5 ? down + 1 : down);
    }

    public static int round(float value) {
        double down = Vm.floor(value);
        return (int) (value - down >= 0.5 ? down + 1 : down);
    }

    public static double signum(double value) {
        return value == 0 || value != value ? value : Vm.copySign(1, value);
    }

    public static float signum(float value) {
        return (float) signum((double) value);
    }

    public static double copySign(double value, double sign) {
        return Vm.copySign(value, sign);
    }

    public static double toRadians(double degrees) {
        return degrees * 0.017453292519943295;
    }

    public static double toDegrees(double radians) {
        return radians * 57.29577951308232;
    }

    public static int floorDiv(int x, int y) {
        int result = x / y;
        return (x ^ y) < 0 && result * y != x ? result - 1 : result;
    }

    public static long floorDiv(long x, long y) {
        long result = x / y;
        return (x ^ y) < 0 && result * y != x ? result - 1 : result;
    }

    public static long floorDiv(long x, int y) {
        return floorDiv(x, (long) y);
    }

    public static int floorMod(int x, int y) {
        int result = x % y;
        return (result ^ y) < 0 && result != 0 ? result + y : result;
    }

    public static long floorMod(long x, long y) {
        long result = x % y;
        return (result ^ y) < 0 && result != 0 ? result + y : result;
    }

    public static int floorMod(long x, int y) {
        return (int) floorMod(x, (long) y);
    }

    public static int addExact(int x, int y) {
        int result = x + y;
        if (((x ^ result) & (y ^ result)) < 0) {
            throw new ArithmeticException("integer overflow");
        }
        return result;
    }

    public static long addExact(long x, long y) {
        long result = x + y;
        if (((x ^ result) & (y ^ result)) < 0) {
            throw new ArithmeticException("long overflow");
        }
        return result;
    }

    public static int multiplyExact(int x, int y) {
        long result = (long) x * y;
        if ((int) result != result) {
            throw new ArithmeticException("integer overflow");
        }
        return (int) result;
    }

    public static int toIntExact(long value) {
        if ((int) value != value) {
            throw new ArithmeticException("integer overflow");
        }
        return (int) value;
    }
}
