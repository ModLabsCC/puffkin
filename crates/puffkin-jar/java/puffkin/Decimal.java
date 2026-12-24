package puffkin;

/** Exact text of floating point numbers, with whole numbers of any size. */
public final class Decimal {
    private Decimal() {}

    /** Digits and the power of ten of the first one, for 1.5: "15" and 0. */
    public static final class Digits {
        public final char[] digits;
        public final int exponent;

        Digits(char[] digits, int exponent) {
            this.digits = digits;
            this.exponent = exponent;
        }
    }

    public static String toString(double value) {
        if (value != value) {
            return "NaN";
        }
        String sign = Vm.bits(value) < 0 ? "-" : "";
        value = Vm.abs(value);
        if (value == Double.POSITIVE_INFINITY) {
            return sign + "Infinity";
        }
        return sign + (value == 0 ? "0.0" : plain(digits(value)));
    }

    public static String toString(float value) {
        if (value != value) {
            return "NaN";
        }
        String sign = Vm.floatBits(value) < 0 ? "-" : "";
        value = Math.abs(value);
        if (value == Float.POSITIVE_INFINITY) {
            return sign + "Infinity";
        }
        return sign + (value == 0 ? "0.0" : plain(digits(value)));
    }

    private static String plain(Digits number) {
        char[] digits = number.digits;
        int size = digits.length, exponent = number.exponent;
        StringBuilder text = new StringBuilder(size + 8);
        if (exponent >= 7 || exponent < -3) {
            text.append(digits[0]).append('.');
            text.append(size == 1 ? "0" : new String(digits, 1, size - 1));
            return text.append('E').append(exponent).toString();
        }
        if (exponent < 0) {
            text.append("0.");
            for (int i = -1; i > exponent; i--) {
                text.append('0');
            }
            return text.append(digits).toString();
        }
        for (int i = 0; i < Math.max(size, exponent + 2); i++) {
            if (i == exponent + 1) {
                text.append('.');
            }
            text.append(i < size ? digits[i] : '0');
        }
        return text.toString();
    }

    /** The shortest digits that give back a number above zero, the closest of them. */
    public static Digits digits(double value) {
        long bits = Vm.bits(value);
        int power = (int) (bits >>> 52) & 0x7FF;
        long fraction = bits & 0xFFFFFFFFFFFFFL;
        return power == 0
            ? digits(fraction, -1074, false)
            : digits(fraction | 1L << 52, power - 1075, fraction == 0 && power > 1);
    }

    public static Digits digits(float value) {
        int bits = Vm.floatBits(value);
        int power = bits >>> 23 & 0xFF;
        int fraction = bits & 0x7FFFFF;
        return power == 0
            ? digits(fraction, -149, false)
            : digits(fraction | 1 << 23, power - 150, fraction == 0 && power > 1);
    }

    /**
     * The digits of fraction * 2^power. The number below is only half as far away as the one
     * above if isEdge.
     */
    private static Digits digits(long fraction, int power, boolean isEdge) {
        // Everything is counted in quarters of the distance to the number above:
        // number = left / scale, half the distances = below / scale and above / scale
        int size = Math.max(power, -power) / 32 + 6;
        int[] left = new int[size], scale = new int[size], above = new int[size];
        int more = isEdge ? 2 : 1;
        set(left, fraction);
        set(scale, 1);
        set(above, 1);
        shift(left, more + Math.max(power, 0));
        shift(scale, more + Math.max(-power, 0));
        shift(above, more - 1 + Math.max(power, 0));
        int[] below = new int[size];
        set(below, 1);
        shift(below, Math.max(power, 0));
        boolean isEven = (fraction & 1) == 0;
        // log10(2) = 0.30103, one too low at most
        int length = 64 - Vm.leadingZerosLong(fraction);
        int exponent = (int) Vm.floor((power + length - 1) * 0.30102999566398114);
        for (int i = exponent; i > 0; i--) {
            multiply(scale, 10);
        }
        for (int i = exponent; i < 0; i++) {
            multiply(left, 10);
            multiply(above, 10);
            multiply(below, 10);
        }
        multiply(scale, 10);
        if (compare(left, scale) >= 0) {
            exponent++;
        } else {
            multiply(left, 10);
            multiply(above, 10);
            multiply(below, 10);
        }
        int[] sum = new int[size];
        char[] digits = new char[18];
        int count = 0;
        while (true) {
            int digit = 0;
            while (compare(left, scale) >= 0) {
                subtract(left, scale);
                digit++;
            }
            int order = compare(left, below);
            boolean isLow = order < 0 || order == 0 && isEven;
            copy(left, sum);
            add(sum, above);
            order = compare(sum, scale);
            boolean isHigh = order > 0 || order == 0 && isEven;
            // Java looks for the closest number among those of two digits
            if (count > 0 && (isLow || isHigh)) {
                if (isLow && isHigh) {
                    copy(left, sum);
                    add(sum, left);
                    order = compare(sum, scale);
                    isHigh = order > 0 || order == 0 && (digit & 1) == 1;
                }
                digits[count++] = (char) ('0' + digit + (isHigh ? 1 : 0));
                break;
            }
            digits[count++] = (char) ('0' + digit);
            multiply(left, 10);
            multiply(above, 10);
            multiply(below, 10);
        }
        // Rounding up may leave a ten
        for (int i = count - 1; i > 0 && digits[i] > '9'; i--) {
            digits[i] = '0';
            digits[i - 1]++;
        }
        if (digits[0] > '9') {
            digits[0] = '1';
            exponent++;
        }
        while (count > 1 && digits[count - 1] == '0') {
            count--;
        }
        char[] exact = new char[count];
        Vm.copy(digits, 0, exact, 0, count);
        return new Digits(exact, exponent);
    }

    private static void set(int[] number, long value) {
        number[0] = (int) value;
        number[1] = (int) (value >>> 32);
    }

    private static void copy(int[] from, int[] to) {
        Vm.copy(from, 0, to, 0, to.length);
    }

    private static void shift(int[] number, int by) {
        int whole = by >> 5, part = by & 31;
        for (int i = number.length - 1; i >= 0; i--) {
            long high = i >= whole ? number[i - whole] & 0xFFFFFFFFL : 0;
            long low = i > whole ? number[i - whole - 1] & 0xFFFFFFFFL : 0;
            number[i] = (int) ((high << 32 | low) << part >>> 32);
        }
    }

    private static void multiply(int[] number, int by) {
        long carry = 0;
        for (int i = 0; i < number.length; i++) {
            carry += (number[i] & 0xFFFFFFFFL) * by;
            number[i] = (int) carry;
            carry >>>= 32;
        }
    }

    private static void add(int[] number, int[] other) {
        long carry = 0;
        for (int i = 0; i < number.length; i++) {
            carry += (number[i] & 0xFFFFFFFFL) + (other[i] & 0xFFFFFFFFL);
            number[i] = (int) carry;
            carry >>>= 32;
        }
    }

    private static void subtract(int[] number, int[] other) {
        long carry = 0;
        for (int i = 0; i < number.length; i++) {
            carry += (number[i] & 0xFFFFFFFFL) - (other[i] & 0xFFFFFFFFL);
            number[i] = (int) carry;
            carry >>= 32;
        }
    }

    private static int compare(int[] number, int[] other) {
        for (int i = number.length - 1; i >= 0; i--) {
            if (number[i] != other[i]) {
                return Integer.compareUnsigned(number[i], other[i]);
            }
        }
        return 0;
    }

    private static NumberFormatException wrong(String text) {
        return new NumberFormatException(
            text.isEmpty() ? "empty String" : "For input string: \"" + text + "\"");
    }

    /** The number closest to a text, as a float if isFloat. */
    public static double parse(String input, boolean isFloat) {
        String text = input.trim();
        int length = text.length();
        if (length == 0) {
            throw wrong(text);
        }
        int at = 0;
        boolean isNegative = text.charAt(0) == '-';
        if (isNegative || text.charAt(0) == '+') {
            at++;
        }
        double value;
        if (text.startsWith("NaN", at) && length == at + 3) {
            return Double.NaN;
        }
        if (text.startsWith("Infinity", at) && length == at + 8) {
            value = Double.POSITIVE_INFINITY;
        } else {
            if (length > at + 1) {
                char last = text.charAt(length - 1);
                if (last == 'f' || last == 'F' || last == 'd' || last == 'D') {
                    length--;
                }
            }
            boolean isHex = text.startsWith("0x", at) || text.startsWith("0X", at);
            value = isHex
                ? parseHex(text, at + 2, length, isFloat)
                : parsePlain(text, at, length, isFloat);
        }
        return isNegative ? -value : value;
    }

    /** The power after an e or p, from at to the end; limited, but far beyond any number. */
    private static int parsePower(String text, int at, int end) {
        int power = 0;
        boolean isNegative = at < end && text.charAt(at) == '-';
        if (isNegative || at < end && text.charAt(at) == '+') {
            at++;
        }
        if (at == end) {
            throw wrong(text);
        }
        for (; at < end; at++) {
            char letter = text.charAt(at);
            if (letter < '0' || letter > '9') {
                throw wrong(text);
            }
            power = Math.min(power * 10 + letter - '0', 100_000_000);
        }
        return isNegative ? -power : power;
    }

    private static double parsePlain(String text, int at, int end, boolean isFloat) {
        // More digits than any border between two numbers has decide nothing but its side
        char[] digits = new char[800];
        int count = 0, power = 0, seen = 0;
        boolean isAfter = false, isMore = false;
        for (; at < end; at++) {
            char letter = text.charAt(at);
            if (letter == '.' && !isAfter) {
                isAfter = true;
                continue;
            }
            if (letter < '0' || letter > '9') {
                break;
            }
            seen++;
            if (isAfter) {
                power--;
            }
            if (count == 0 && letter == '0') {
                continue;
            }
            if (count < digits.length) {
                digits[count++] = letter;
            } else {
                isMore |= letter != '0';
                power++;
            }
        }
        if (seen == 0) {
            throw wrong(text);
        }
        if (at < end) {
            char letter = text.charAt(at);
            if (letter != 'e' && letter != 'E') {
                throw wrong(text);
            }
            power += parsePower(text, at + 1, end);
        }
        if (count == 0 || count + power < -330) {
            return 0;
        }
        if (count + power > 310) {
            return Double.POSITIVE_INFINITY;
        }
        while (count > 1 && digits[count - 1] == '0' && !isMore) {
            count--;
            power++;
        }
        if (count <= 15 && power >= -22 && power <= 22 && !isFloat) {
            // Both are exact, so that only the result is rounded
            long whole = 0;
            for (int i = 0; i < count; i++) {
                whole = whole * 10 + digits[i] - '0';
            }
            double ten = 1;
            for (int i = Math.abs(power); i > 0; i--) {
                ten *= 10;
            }
            return power < 0 ? whole / ten : whole * ten;
        }
        // number = top / bottom
        int size = (count + Math.abs(power)) * 4 / 32 + 40;
        int[] top = new int[size], bottom = new int[size];
        for (int i = 0; i < count; i++) {
            multiply(top, 10);
            addSmall(top, digits[i] - '0');
        }
        set(bottom, 1);
        for (int i = 0; i < power; i++) {
            multiply(top, 10);
        }
        for (int i = power; i < 0; i++) {
            multiply(bottom, 10);
        }
        return divide(top, bottom, isMore, isFloat);
    }

    private static void addSmall(int[] number, int value) {
        long carry = value;
        for (int i = 0; carry != 0; i++) {
            carry += number[i] & 0xFFFFFFFFL;
            number[i] = (int) carry;
            carry >>>= 32;
        }
    }

    private static int bits(int[] number) {
        for (int i = number.length - 1; i >= 0; i--) {
            if (number[i] != 0) {
                return i * 32 + 32 - Vm.leadingZeros(number[i]);
            }
        }
        return 0;
    }

    private static double divide(int[] top, int[] bottom, boolean isMore, boolean isFloat) {
        int precision = isFloat ? 24 : 53, lowest = isFloat ? -149 : -1074;
        // The power of the last bit that fits, so that the quotient has that many bits
        int power = Math.max(bits(top) - bits(bottom) - precision, lowest);
        while (true) {
            int[] left = new int[Math.max(top.length, bottom.length) + 40];
            int[] by = left.clone();
            Vm.copy(top, 0, left, 0, top.length);
            Vm.copy(bottom, 0, by, 0, bottom.length);
            shift(left, Math.max(-power, 0));
            shift(by, Math.max(power, 0));
            long quotient = 0;
            shift(by, precision + 1);
            for (int i = 0; i <= precision + 1; i++) {
                quotient <<= 1;
                if (compare(left, by) >= 0) {
                    subtract(left, by);
                    quotient |= 1;
                }
                if (i <= precision) {
                    halve(by);
                }
            }
            if (quotient >>> precision != 0) {
                power++;
                continue;
            }
            shift(left, 1);
            int order = compare(left, by);
            if (order > 0 || order == 0 && (isMore || (quotient & 1) == 1)) {
                quotient++;
            }
            return assemble(quotient, power, isFloat);
        }
    }

    private static void halve(int[] number) {
        for (int i = 0; i < number.length; i++) {
            int next = i + 1 < number.length ? number[i + 1] : 0;
            number[i] = number[i] >>> 1 | next << 31;
        }
    }

    /** fraction * 2^power, where only the last step may leave the range. */
    private static double assemble(long fraction, int power, boolean isFloat) {
        double value = fraction;
        if (isFloat && fraction != 0 && 64 - Vm.leadingZerosLong(fraction) + power > 128) {
            return Double.POSITIVE_INFINITY;
        }
        for (; power > 0; power -= Math.min(power, 1000)) {
            value *= Vm.ofBits(1023L + Math.min(power, 1000) << 52);
        }
        for (; power < -1000; power += 100) {
            // Stays exact, since the fraction ends at the last bit there is
            value *= Vm.ofBits(1023L - 100 << 52);
        }
        return power < 0 ? value * Vm.ofBits(1023L + power << 52) : value;
    }

    private static double parseHex(String text, int at, int end, boolean isFloat) {
        long fraction = 0;
        int power = 0, seen = 0;
        boolean isAfter = false, isMore = false;
        for (; at < end; at++) {
            char letter = text.charAt(at);
            if (letter == '.' && !isAfter) {
                isAfter = true;
                continue;
            }
            int digit = letter < 128 ? Character.digit(letter, 16) : -1;
            if (digit < 0) {
                break;
            }
            seen++;
            if (isAfter) {
                power -= 4;
            }
            if (fraction >>> 58 == 0) {
                fraction = fraction << 4 | digit;
            } else {
                isMore |= digit != 0;
                power += 4;
            }
        }
        if (seen == 0 || at >= end || Character.toLowerCase(text.charAt(at)) != 'p') {
            throw wrong(text);
        }
        power += parsePower(text, at + 1, end);
        if (fraction == 0) {
            return 0;
        }
        int length = 64 - Vm.leadingZerosLong(fraction);
        if (length + power > 1100) {
            return Double.POSITIVE_INFINITY;
        }
        if (length + power < -1200) {
            return 0;
        }
        int precision = isFloat ? 24 : 53, lowest = isFloat ? -149 : -1074;
        int extra = Math.max(length - precision, lowest - power);
        if (extra > 0) {
            long kept = extra > 63 ? 0 : fraction >>> extra;
            long rest = extra > 63 ? fraction : fraction - (kept << extra);
            long half = extra > 64 ? 0 : 1L << extra - 1;
            boolean isAbove = half != 0 && Long.compareUnsigned(rest, half) > 0;
            if (isAbove || rest == half && (isMore || (kept & 1) == 1)) {
                kept++;
            }
            fraction = kept;
            power += extra;
        }
        return assemble(fraction, power, isFloat);
    }
}
