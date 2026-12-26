import com.google.flatbuffers.ByteBufferUtil
import com.google.flatbuffers.FlatBufferBuilder
import RoundTrip.*
import Common.Types.Level
import Common.Types.Signed
import Common.Types.Vec
import Common.Types.Wide
import java.io.File
import java.io.PrintStream
import java.nio.ByteBuffer

// Test driver for generated Kotlin; see runtime_language_round_trip_test.rs.

val NAMES = arrayOf("b", "", "é", "ab", "你好", "z", "😀", "～")
val IDS = ulongArrayOf(9223372036854775809u, 1u, 0u, 5u)
val SEQS = intArrayOf(7, 0, Int.MIN_VALUE, -5)

fun main(args: Array<String>) {
    when (args[0]) {
        "write" -> File(args[2]).writeBytes(build(args[1]))
        "read" -> {
            var bytes = ByteBuffer.wrap(File(args[2]).readBytes())
            if (args[1] == "prefixed") bytes = ByteBufferUtil.removeSizePrefix(bytes)
            dump(bytes, PrintStream(System.out, true, "UTF-8"))
        }
        "mutate" -> {
            val bytes = File(args[1]).readBytes()
            val root = Root.getRootAsRoot(ByteBuffer.wrap(bytes))
            check(root.mutateI32(99))
            check(root.mutateU8(255u))
            check(root.mutateLevel(Level.Mid))
            root.packed!!.mutateSmall(65535u)
            root.packed!!.inner!!.mutateTag(254u)
            check(root.mutateLongs(1, 18446744073709551614u))
            File(args[2]).writeBytes(bytes)
        }
        else -> throw IllegalArgumentException(args[0])
    }
}

fun build(name: String): ByteArray {
    val b = FlatBufferBuilder(1)
    when (name) {
        "defaults" -> {
            val title = b.createString("only")
            Root.startRoot(b)
            Root.addTitle(b, title)
            Root.finishRootBuffer(b, Root.endRoot(b))
        }
        "missing-required" -> {
            // A field after the required one: the runtime reports a vtable
            // that ends too early as an index error.
            Root.startRoot(b)
            Root.addClass_(b, 1)
            Root.endRoot(b)
        }
        "zeros" -> {
            val title = b.createString("")
            val text = b.createString("")
            val label = Label.createLabel(b, b.createString("tag"))
            val flags = Root.createFlagsVector(b, booleanArrayOf())
            val names = Root.createNamesVector(b, intArrayOf())
            Root.startRoot(b)
            Root.addB(b, false)
            Root.addI8(b, 0)
            Root.addU8(b, 0u)
            Root.addI16(b, 0)
            Root.addU16(b, 0u)
            Root.addI32(b, 0)
            Root.addU32(b, 0u)
            Root.addI64(b, 0)
            Root.addU64(b, 0u)
            Root.addF32(b, 0f)
            Root.addF64(b, 0.0)
            Root.addLevel(b, Level.Low)
            Root.addSigned(b, Signed.Zero)
            Root.addWide(b, Wide.None)
            Root.addOptBool(b, false)
            Root.addOptI32(b, 0)
            Root.addOptU64(b, 0u)
            Root.addOptF64(b, 0.0)
            Root.addOptLevel(b, Level.Low)
            Root.addTitle(b, title)
            Root.addText(b, text)
            Root.addShapeType(b, Shape.Label)
            Root.addShape(b, label)
            Root.addFlags(b, flags)
            Root.addNames(b, names)
            Root.finishRootBuffer(b, Root.endRoot(b))
        }
        "full" -> Root.finishRootBuffer(b, full(b))
        "prefixed" -> Root.finishSizePrefixedRootBuffer(b, full(b))
        else -> throw IllegalArgumentException(name)
    }
    return b.sizedByteArray()
}

fun full(b: FlatBufferBuilder): Int {
    val inner = FlatBufferBuilder()
    inner.finish(Circle.createCircle(inner, 9.25f))
    val nested = Root.createNestedVector(b, inner.sizedByteArray().toUByteArray())

    val nextTitle = b.createString("child")
    Root.startRoot(b)
    Root.addTitle(b, nextTitle)
    Root.addI32(b, 77)
    val next = Root.endRoot(b)

    val items = IntArray(NAMES.size) { Item.createItem(b, b.createString(NAMES[it]), it) }
    val itemVector = b.createSortedVectorOfTables(Item(), items)
    val counters = IntArray(IDS.size) { Counter.createCounter(b, IDS[it], it) }
    val counterVector = b.createSortedVectorOfTables(Counter(), counters)
    val tickets = IntArray(SEQS.size) { Ticket.createTicket(b, SEQS[it], it) }
    val ticketVector = b.createSortedVectorOfTables(Ticket(), tickets)

    Root.startPointsVector(b, 2)
    Vec.createVec(b, 3f, 4.0)
    Vec.createVec(b, 1f, 2.0)
    val points = b.endVector()
    val names = Root.createNamesVector(b, intArrayOf(b.createString("x"), b.createString("ü")))
    val levels = Root.createLevelsVector(b, ubyteArrayOf(Level.High, Level.Mid))
    val doubles = Root.createDoublesVector(b, doubleArrayOf(0.1, -1e300))
    val longs = Root.createLongsVector(b, ulongArrayOf(1u, ULong.MAX_VALUE))
    val bytes = Root.createBytesVector(b, ubyteArrayOf(0u, 255u, 127u))
    val flags = Root.createFlagsVector(b, booleanArrayOf(true, false, true))
    val circle = Circle.createCircle(b, 2.5f)
    val shape = Circle.createCircle(b, 1.5f)
    val text = b.createString("héllo 世界")
    val title = b.createString("full")

    Root.startRoot(b)
    Root.addB(b, false)
    Root.addI8(b, Byte.MIN_VALUE)
    Root.addU8(b, 254u)
    Root.addI16(b, Short.MIN_VALUE)
    Root.addU16(b, 65535u)
    Root.addI32(b, Int.MIN_VALUE)
    Root.addU32(b, 4294967295u)
    Root.addI64(b, Long.MIN_VALUE)
    Root.addU64(b, ULong.MAX_VALUE)
    Root.addF32(b, 1.25f)
    Root.addF64(b, 1e-300)
    Root.addLevel(b, Level.Mid)
    Root.addSigned(b, Signed.Plus)
    Root.addWide(b, Wide.None)
    Root.addOptBool(b, true)
    Root.addOptI32(b, -1)
    Root.addOptU64(b, ULong.MAX_VALUE)
    Root.addOptF64(b, 0.5)
    Root.addOptLevel(b, Level.High)
    Root.addTitle(b, title)
    Root.addText(b, text)
    Root.addClass_(b, 11)
    Root.addFunc(b, 12)
    Root.addObject_(b, 13)
    Root.addVec(b, Vec.createVec(b, 5f, 6.0))
    Root.addPacked(b, Packed.createPacked(b, true, -7, Level.High, 201u, -9, 60001u,
        shortArrayOf(-1, 0, 32767), ubyteArrayOf(1u, 202u), longArrayOf(-3, 4), ubyteArrayOf(203u, 5u)))
    Root.addCircle(b, circle)
    Root.addShapeType(b, Shape.Circle)
    Root.addShape(b, shape)
    Root.addFlags(b, flags)
    Root.addBytes(b, bytes)
    Root.addLongs(b, longs)
    Root.addDoubles(b, doubles)
    Root.addLevels(b, levels)
    Root.addNames(b, names)
    Root.addPoints(b, points)
    Root.addItems(b, itemVector)
    Root.addCounters(b, counterVector)
    Root.addTickets(b, ticketVector)
    Root.addNested(b, nested)
    Root.addNext(b, next)
    return Root.endRoot(b)
}

fun bits(v: Float) = v.toRawBits().toUInt().toString()

fun bits(v: Double) = v.toRawBits().toULong().toString()

fun list(length: Int, at: (Int) -> Any?) = (0 until length).joinToString(",", "[", "]") { at(it).toString() }

fun vec(v: Vec?) = if (v == null) "none" else "${bits(v.x)}/${bits(v.y)}"

fun circle(c: Circle?) = if (c == null) "none" else bits(c.radius)

fun packed(p: Packed?): String {
    if (p == null) return "none"
    val cells = list(2) { "${p.cells(Inner(), it)!!.tag}/${p.cells(Inner(), it)!!.count}" }
    return "${p.flag} ${p.tiny} ${p.level} ${p.inner!!.tag} ${p.inner!!.count} ${p.small} " +
        "${list(3) { p.grid(it) }} $cells ${list(2) { p.codes(it) }}"
}

fun shape(r: Root): String = when (r.shapeType) {
    Shape.NONE -> "none"
    Shape.Circle -> "Circle ${bits((r.shape(Circle()) as Circle).radius)}"
    Shape.Label -> "Label ${(r.shape(Label()) as Label).text}"
    else -> throw IllegalStateException("unknown shape ${r.shapeType}")
}

fun dump(bytes: ByteBuffer, out: PrintStream) {
    out.println("identifier=${Root.RootBufferHasIdentifier(bytes)}")
    val r = Root.getRootAsRoot(bytes)
    out.println("b=${r.b}")
    out.println("i8=${r.i8}")
    out.println("u8=${r.u8}")
    out.println("i16=${r.i16}")
    out.println("u16=${r.u16}")
    out.println("i32=${r.i32}")
    out.println("u32=${r.u32}")
    out.println("i64=${r.i64}")
    out.println("u64=${r.u64}")
    out.println("f32=${bits(r.f32)}")
    out.println("f64=${bits(r.f64)}")
    out.println("level=${r.level}")
    out.println("signed=${r.signed}")
    out.println("wide=${r.wide}")
    out.println("opt_bool=${r.optBool ?: "none"}")
    out.println("opt_i32=${r.optI32 ?: "none"}")
    out.println("opt_u64=${r.optU64 ?: "none"}")
    out.println("opt_f64=${r.optF64?.let { bits(it) } ?: "none"}")
    out.println("opt_level=${r.optLevel ?: "none"}")
    out.println("title=${r.title}")
    out.println("text=${r.text?.let { "'$it'" } ?: "none"}")
    out.println("class=${r.class_}")
    out.println("func=${r.func}")
    out.println("object=${r.object_}")
    out.println("vec=${vec(r.vec)}")
    out.println("packed=${packed(r.packed)}")
    out.println("circle=${circle(r.circle)}")
    out.println("shape=${shape(r)}")
    out.println("flags=${list(r.flagsLength) { r.flags(it) }}")
    out.println("bytes=${list(r.bytesLength) { r.bytes(it) }}")
    out.println("longs=${list(r.longsLength) { r.longs(it) }}")
    out.println("doubles=${list(r.doublesLength) { bits(r.doubles(it)) }}")
    out.println("levels=${list(r.levelsLength) { r.levels(it) }}")
    out.println("names=${list(r.namesLength) { r.names(it) }}")
    out.println("points=${list(r.pointsLength) { vec(r.points(it)) }}")
    out.println("items=${list(r.itemsLength) { "${r.items(it)!!.name}:${r.items(it)!!.amount}" }}")
    out.println("counters=${list(r.countersLength) { "${r.counters(it)!!.id}:${r.counters(it)!!.value}" }}")
    out.println("tickets=${list(r.ticketsLength) { "${r.tickets(it)!!.seq}:${r.tickets(it)!!.value}" }}")
    out.println("item_by_key=${list(NAMES.size) { r.itemsByKey(NAMES[it])?.amount ?: "none" }}")
    out.println("counter_by_key=${list(IDS.size) { r.countersByKey(IDS[it])?.value ?: "none" }}")
    out.println("ticket_by_key=${list(SEQS.size) { r.ticketsByKey(SEQS[it])?.value ?: "none" }}")
    out.println("missing_keys=${r.itemsByKey("absent") == null}" +
        "${r.countersByKey(4u) == null}${r.ticketsByKey(4) == null}")
    out.println("nested=${circle(r.nestedAsCircle)}")
    out.println("next=${r.next?.let { "${it.title}:${it.i32}" } ?: "none"}")
}
