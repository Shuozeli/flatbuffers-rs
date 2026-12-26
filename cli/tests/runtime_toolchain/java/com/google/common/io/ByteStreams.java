package com.google.common.io;

import java.io.IOException;
import java.io.InputStream;

/** Stands in for the class of Guava. */
public class ByteStreams {
  public static byte[] toByteArray(InputStream in) throws IOException {
    return in.readAllBytes();
  }
}
