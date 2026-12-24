package java.lang;

import puffkin.Vm;

public class Object {
    public Object() {}

    public final Class<?> getClass() {
        return Class.of(Vm.number(this));
    }

    public int hashCode() {
        return Vm.identity(this);
    }

    public boolean equals(Object other) {
        return this == other;
    }

    public String toString() {
        return getClass().getName() + "@" + Integer.toHexString(hashCode());
    }
}
