import com.google.flatbuffers.ByteBufferUtil;
import com.google.flatbuffers.FlatBufferBuilder;
import com.google.flatbuffers.Table;
import RoundTrip.*;
import Common.Types.Level;
import Common.Types.Signed;
import Common.Types.Vec;
import Common.Types.Wide;
import java.io.PrintStream;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.StringJoiner;
import java.util.function.IntFunction;

/** Test driver for generated Java; see runtime_language_round_trip_test.rs. */
public class Driver {
  static final String[] NAMES = {"b", "", "é", "ab", "你好", "z", "😀", "～"};
  static final long[] IDS = {Long.MIN_VALUE + 1, 1, 0, 5};
  static final int[] SEQS = {7, 0, Integer.MIN_VALUE, -5};

  public static void main(String[] args) throws Exception {
    switch (args[0]) {
      case "write": {
        Files.write(Path.of(args[2]), build(args[1]));
        break;
      }
      case "read": {
        ByteBuffer bytes = ByteBuffer.wrap(Files.readAllBytes(Path.of(args[2])));
        if (args[1].equals("prefixed")) bytes = ByteBufferUtil.removeSizePrefix(bytes);
        dump(bytes, new PrintStream(System.out, true, "UTF-8"));
        break;
      }
      case "mutate": {
        byte[] bytes = Files.readAllBytes(Path.of(args[1]));
        Root root = Root.getRootAsRoot(ByteBuffer.wrap(bytes));
        require(root.mutateI32(99));
        require(root.mutateU8(255));
        require(root.mutateLevel(Level.Mid));
        root.packed().mutateSmall(65535);
        root.packed().inner().mutateTag(254);
        require(root.mutateLongs(1, -2L));
        Files.write(Path.of(args[2]), bytes);
        break;
      }
      default:
        throw new IllegalArgumentException(args[0]);
    }
  }

  static void require(boolean condition) {
    if (!condition) throw new IllegalStateException("mutation failed");
  }

  static byte[] build(String name) {
    FlatBufferBuilder b = new FlatBufferBuilder(1);
    switch (name) {
      case "defaults": {
        int title = b.createString("only");
        Root.startRoot(b);
        Root.addTitle(b, title);
        Root.finishRootBuffer(b, Root.endRoot(b));
        break;
      }
      case "missing-required": {
        // A field after the required one: the runtime reports a vtable that
        // ends too early as an index error.
        Root.startRoot(b);
        Root.addClass(b, 1);
        Root.endRoot(b);
        break;
      }
      case "zeros": {
        int title = b.createString("");
        int text = b.createString("");
        int label = Label.createLabel(b, b.createString("tag"));
        int flags = Root.createFlagsVector(b, new boolean[0]);
        int names = Root.createNamesVector(b, new int[0]);
        Root.startRoot(b);
        Root.addB(b, false);
        Root.addI8(b, (byte) 0);
        Root.addU8(b, 0);
        Root.addI16(b, (short) 0);
        Root.addU16(b, 0);
        Root.addI32(b, 0);
        Root.addU32(b, 0);
        Root.addI64(b, 0);
        Root.addU64(b, 0);
        Root.addF32(b, 0);
        Root.addF64(b, 0);
        Root.addLevel(b, Level.Low);
        Root.addSigned(b, Signed.Zero);
        Root.addWide(b, Wide.None);
        Root.addOptBool(b, false);
        Root.addOptI32(b, 0);
        Root.addOptU64(b, 0);
        Root.addOptF64(b, 0);
        Root.addOptLevel(b, Level.Low);
        Root.addTitle(b, title);
        Root.addText(b, text);
        Root.addShapeType(b, Shape.Label);
        Root.addShape(b, label);
        Root.addFlags(b, flags);
        Root.addNames(b, names);
        Root.finishRootBuffer(b, Root.endRoot(b));
        break;
      }
      case "full":
        Root.finishRootBuffer(b, full(b));
        break;
      case "prefixed":
        Root.finishSizePrefixedRootBuffer(b, full(b));
        break;
      default:
        throw new IllegalArgumentException(name);
    }
    return b.sizedByteArray();
  }

  static int full(FlatBufferBuilder b) {
    FlatBufferBuilder inner = new FlatBufferBuilder();
    inner.finish(Circle.createCircle(inner, 9.25f));
    int nested = Root.createNestedVector(b, inner.sizedByteArray());

    int nextTitle = b.createString("child");
    Root.startRoot(b);
    Root.addTitle(b, nextTitle);
    Root.addI32(b, 77);
    int next = Root.endRoot(b);

    int[] items = new int[NAMES.length];
    for (int i = 0; i < items.length; i++) items[i] = Item.createItem(b, b.createString(NAMES[i]), i);
    int itemVector = b.createSortedVectorOfTables(new Item(), items);
    int[] counters = new int[IDS.length];
    for (int i = 0; i < counters.length; i++) counters[i] = Counter.createCounter(b, IDS[i], i);
    int counterVector = b.createSortedVectorOfTables(new Counter(), counters);
    int[] tickets = new int[SEQS.length];
    for (int i = 0; i < tickets.length; i++) tickets[i] = Ticket.createTicket(b, SEQS[i], i);
    int ticketVector = b.createSortedVectorOfTables(new Ticket(), tickets);

    Root.startPointsVector(b, 2);
    Vec.createVec(b, 3, 4);
    Vec.createVec(b, 1, 2);
    int points = b.endVector();
    int names = Root.createNamesVector(b, new int[] {b.createString("x"), b.createString("ü")});
    int levels = Root.createLevelsVector(b, new byte[] {(byte) Level.High, Level.Mid});
    int doubles = Root.createDoublesVector(b, new double[] {0.1, -1e300});
    int longs = Root.createLongsVector(b, new long[] {1, -1});
    int bytes = Root.createBytesVector(b, new byte[] {0, (byte) 255, 127});
    int flags = Root.createFlagsVector(b, new boolean[] {true, false, true});
    int circle = Circle.createCircle(b, 2.5f);
    int shape = Circle.createCircle(b, 1.5f);
    int text = b.createString("héllo 世界");
    int title = b.createString("full");

    Root.startRoot(b);
    Root.addB(b, false);
    Root.addI8(b, Byte.MIN_VALUE);
    Root.addU8(b, 254);
    Root.addI16(b, Short.MIN_VALUE);
    Root.addU16(b, 65535);
    Root.addI32(b, Integer.MIN_VALUE);
    Root.addU32(b, 4294967295L);
    Root.addI64(b, Long.MIN_VALUE);
    Root.addU64(b, -1L);
    Root.addF32(b, 1.25f);
    Root.addF64(b, 1e-300);
    Root.addLevel(b, Level.Mid);
    Root.addSigned(b, Signed.Plus);
    Root.addWide(b, Wide.None);
    Root.addOptBool(b, true);
    Root.addOptI32(b, -1);
    Root.addOptU64(b, -1L);
    Root.addOptF64(b, 0.5);
    Root.addOptLevel(b, Level.High);
    Root.addTitle(b, title);
    Root.addText(b, text);
    Root.addClass(b, 11);
    Root.addFunc(b, 12);
    Root.addObject(b, 13);
    Root.addVec(b, Vec.createVec(b, 5, 6));
    Root.addPacked(b, Packed.createPacked(b, true, (byte) -7, Level.High, 201, -9L, 60001,
        new short[] {-1, 0, 32767}, new int[] {1, 202}, new long[] {-3, 4}, new int[] {203, 5}));
    Root.addCircle(b, circle);
    Root.addShapeType(b, Shape.Circle);
    Root.addShape(b, shape);
    Root.addFlags(b, flags);
    Root.addBytes(b, bytes);
    Root.addLongs(b, longs);
    Root.addDoubles(b, doubles);
    Root.addLevels(b, levels);
    Root.addNames(b, names);
    Root.addPoints(b, points);
    Root.addItems(b, itemVector);
    Root.addCounters(b, counterVector);
    Root.addTickets(b, ticketVector);
    Root.addNested(b, nested);
    Root.addNext(b, next);
    return Root.endRoot(b);
  }

  static String bits(float v) {
    return Integer.toUnsignedString(Float.floatToRawIntBits(v));
  }

  static String bits(double v) {
    return Long.toUnsignedString(Double.doubleToRawLongBits(v));
  }

  static String list(int length, IntFunction<Object> at) {
    StringJoiner out = new StringJoiner(",", "[", "]");
    for (int i = 0; i < length; i++) out.add(String.valueOf(at.apply(i)));
    return out.toString();
  }

  static String vec(Vec v) {
    return v == null ? "none" : bits(v.x()) + "/" + bits(v.y());
  }

  static String circle(Circle c) {
    return c == null ? "none" : bits(c.radius());
  }

  static String packed(Packed p) {
    if (p == null) return "none";
    return p.flag() + " " + p.tiny() + " " + p.level() + " " + p.inner().tag() + " " + p.inner().count()
        + " " + p.small() + " " + list(3, p::grid)
        + " " + list(2, i -> p.cells(new Inner(), i).tag() + "/" + p.cells(new Inner(), i).count())
        + " " + list(2, p::codes);
  }

  static String shape(Root r) {
    switch (r.shapeType()) {
      case Shape.NONE:
        return "none";
      case Shape.Circle:
        return "Circle " + bits(((Circle) r.shape(new Circle())).radius());
      case Shape.Label:
        return "Label " + ((Label) r.shape(new Label())).text();
      default:
        throw new IllegalStateException("unknown shape " + r.shapeType());
    }
  }

  static void dump(ByteBuffer bytes, PrintStream out) {
    out.println("identifier=" + Root.RootBufferHasIdentifier(bytes));
    Root r = Root.getRootAsRoot(bytes);
    out.println("b=" + r.b());
    out.println("i8=" + r.i8());
    out.println("u8=" + r.u8());
    out.println("i16=" + r.i16());
    out.println("u16=" + r.u16());
    out.println("i32=" + r.i32());
    out.println("u32=" + r.u32());
    out.println("i64=" + r.i64());
    out.println("u64=" + Long.toUnsignedString(r.u64()));
    out.println("f32=" + bits(r.f32()));
    out.println("f64=" + bits(r.f64()));
    out.println("level=" + r.level());
    out.println("signed=" + r.signed());
    out.println("wide=" + Long.toUnsignedString(r.wide()));
    out.println("opt_bool=" + (r.hasOptBool() ? "" + r.optBool() : "none"));
    out.println("opt_i32=" + (r.hasOptI32() ? "" + r.optI32() : "none"));
    out.println("opt_u64=" + (r.hasOptU64() ? Long.toUnsignedString(r.optU64()) : "none"));
    out.println("opt_f64=" + (r.hasOptF64() ? bits(r.optF64()) : "none"));
    out.println("opt_level=" + (r.hasOptLevel() ? "" + r.optLevel() : "none"));
    out.println("title=" + r.title());
    out.println("text=" + (r.text() == null ? "none" : "'" + r.text() + "'"));
    out.println("class=" + r.class_());
    out.println("func=" + r.func());
    out.println("object=" + r.object());
    out.println("vec=" + vec(r.vec()));
    out.println("packed=" + packed(r.packed()));
    out.println("circle=" + circle(r.circle()));
    out.println("shape=" + shape(r));
    out.println("flags=" + list(r.flagsLength(), r::flags));
    out.println("bytes=" + list(r.bytesLength(), r::bytes));
    out.println("longs=" + list(r.longsLength(), i -> Long.toUnsignedString(r.longs(i))));
    out.println("doubles=" + list(r.doublesLength(), i -> bits(r.doubles(i))));
    out.println("levels=" + list(r.levelsLength(), r::levels));
    out.println("names=" + list(r.namesLength(), r::names));
    out.println("points=" + list(r.pointsLength(), i -> vec(r.points(i))));
    out.println("items=" + list(r.itemsLength(), i -> r.items(i).name() + ":" + r.items(i).amount()));
    out.println("counters=" + list(r.countersLength(),
        i -> Long.toUnsignedString(r.counters(i).id()) + ":" + r.counters(i).value()));
    out.println("tickets=" + list(r.ticketsLength(), i -> r.tickets(i).seq() + ":" + r.tickets(i).value()));
    out.println("item_by_key=" + list(NAMES.length, i -> {
      Item found = r.itemsByKey(NAMES[i]);
      return found == null ? "none" : found.amount();
    }));
    out.println("counter_by_key=" + list(IDS.length, i -> {
      Counter found = r.countersByKey(IDS[i]);
      return found == null ? "none" : found.value();
    }));
    out.println("ticket_by_key=" + list(SEQS.length, i -> {
      Ticket found = r.ticketsByKey(SEQS[i]);
      return found == null ? "none" : found.value();
    }));
    out.println("missing_keys=" + (r.itemsByKey("absent") == null)
        + (r.countersByKey(4) == null) + (r.ticketsByKey(4) == null));
    out.println("nested=" + circle(r.nestedAsCircle()));
    out.println("next=" + (r.next() == null ? "none" : r.next().title() + ":" + r.next().i32()));
  }
}
