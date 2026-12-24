package com.google.common.truth;

import java.lang.reflect.Array;
import java.util.Objects;

/** Stands in for the assertions of Truth. */
public class Truth {
  public static Subject assertThat(Object actual) {
    return new Subject(actual);
  }

  public static class Subject {
    private final Object actual;

    Subject(Object actual) {
      this.actual = actual;
    }

    /** Integers are equal by value, whatever their types are, as in Truth. */
    private static boolean isEqual(Object a, Object b) {
      if (isInteger(a) && isInteger(b)) return integer(a) == integer(b);
      if (a != null && b != null && a.getClass().isArray() && b.getClass().isArray()) {
        int length = Array.getLength(a);
        if (a.getClass() != b.getClass() || length != Array.getLength(b)) return false;
        for (int i = 0; i < length; i++) {
          if (!isEqual(Array.get(a, i), Array.get(b, i))) return false;
        }
        return true;
      }
      return Objects.equals(a, b);
    }

    private static boolean isInteger(Object o) {
      return o instanceof Character
          || o instanceof Byte
          || o instanceof Short
          || o instanceof Integer
          || o instanceof Long;
    }

    private static long integer(Object o) {
      return o instanceof Character ? (Character) o : ((Number) o).longValue();
    }

    public void isEqualTo(Object expected) {
      if (!isEqual(actual, expected)) {
        throw new AssertionError("expected " + expected + ", but was " + actual);
      }
    }

    public void isSameInstanceAs(Object expected) {
      if (actual != expected) {
        throw new AssertionError("expected the same instance as " + expected + ": " + actual);
      }
    }

    public void isNotEqualTo(Object other) {
      if (isEqual(actual, other)) {
        throw new AssertionError("expected something else than " + other);
      }
    }

    public void isGreaterThan(long bound) {
      if (((Number) actual).longValue() <= bound) {
        throw new AssertionError("expected more than " + bound + ", but was " + actual);
      }
    }

    public void isTrue() {
      isEqualTo(true);
    }

    public void isFalse() {
      isEqualTo(false);
    }

    public void isNull() {
      isEqualTo(null);
    }
  }
}
