import Objects.OTreeX;
import Objects.Tree;
import com.google.flatbuffers.FlatBufferBuilder;
import java.nio.ByteBuffer;
import java.nio.file.Files;
import java.nio.file.Path;

/** Reads a buffer into objects and writes them again. */
public class Repack {
  public static void main(String[] args) throws Exception {
    ByteBuffer bytes = ByteBuffer.wrap(Files.readAllBytes(Path.of(args[0])));
    OTreeX tree = Tree.getRootAsTree(bytes).unpack();
    FlatBufferBuilder builder = new FlatBufferBuilder();
    builder.finish(Tree.pack(builder, tree));
    Files.write(Path.of(args[1]), builder.sizedByteArray());
  }
}
