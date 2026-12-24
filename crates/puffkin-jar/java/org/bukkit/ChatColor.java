package org.bukkit;

public enum ChatColor {
    BLACK('0'), DARK_BLUE('1'), DARK_GREEN('2'), DARK_AQUA('3'), DARK_RED('4'), DARK_PURPLE('5'),
    GOLD('6'), GRAY('7'), DARK_GRAY('8'), BLUE('9'), GREEN('a'), AQUA('b'), RED('c'),
    LIGHT_PURPLE('d'), YELLOW('e'), WHITE('f'), MAGIC('k'), BOLD('l'), STRIKETHROUGH('m'),
    UNDERLINE('n'), ITALIC('o'), RESET('r');

    public static final char COLOR_CHAR = '\u00A7';
    private static final String CODES = "0123456789AaBbCcDdEeFfKkLlMmNnOoRrXx";

    private final char code;
    private final String text;

    ChatColor(char code) {
        this.code = code;
        this.text = new String(new char[] {COLOR_CHAR, code});
    }

    public char getChar() {
        return code;
    }

    public String toString() {
        return text;
    }

    public boolean isFormat() {
        return code >= 'k' && code <= 'o';
    }

    public boolean isColor() {
        return !isFormat() && this != RESET;
    }

    public static ChatColor getByChar(char code) {
        for (ChatColor color : values()) {
            if (color.code == code) {
                return color;
            }
        }
        return null;
    }

    public static ChatColor getByChar(String code) {
        if (code == null) {
            throw new IllegalArgumentException("Code cannot be null");
        }
        if (code.isEmpty()) {
            throw new IllegalArgumentException("Code must have at least one char");
        }
        return getByChar(code.charAt(0));
    }

    public static String stripColor(String input) {
        if (input == null) {
            return null;
        }
        StringBuilder text = new StringBuilder(input.length());
        for (int i = 0; i < input.length(); i++) {
            if (input.charAt(i) == COLOR_CHAR && i + 1 < input.length()
                && CODES.indexOf(input.charAt(i + 1)) >= 0) {
                i++;
            } else {
                text.append(input.charAt(i));
            }
        }
        return text.toString();
    }

    public static String translateAlternateColorCodes(char mark, String text) {
        if (text == null) {
            throw new IllegalArgumentException("Cannot translate null text");
        }
        char[] letters = text.toCharArray();
        for (int i = 0; i < letters.length - 1; i++) {
            if (letters[i] == mark && CODES.indexOf(letters[i + 1]) > -1) {
                letters[i] = COLOR_CHAR;
                letters[i + 1] = Character.toLowerCase(letters[i + 1]);
            }
        }
        return new String(letters);
    }
}
