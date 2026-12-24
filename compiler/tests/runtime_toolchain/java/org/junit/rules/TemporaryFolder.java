package org.junit.rules;

import java.io.File;
import java.io.IOException;
import java.nio.file.Files;

/** Stands in for the rule of JUnit. */
public class TemporaryFolder {
  private File folder;

  public File newFile(String name) throws IOException {
    if (folder == null) {
      folder = Files.createTempDirectory("flatbuffers").toFile();
      folder.deleteOnExit();
    }
    File file = new File(folder, name);
    if (!file.createNewFile()) throw new IOException(file + " exists");
    file.deleteOnExit();
    return file;
  }
}
