import FlatBuffers
import Foundation

// Test driver for generated Swift; see runtime_language_round_trip_test.rs.

typealias Root = RoundTrip_Root

let names = ["b", "", "\u{e9}", "ab", "\u{4f60}\u{597d}", "z", "\u{1f600}", "\u{ff5e}"]
let ids: [UInt64] = [9_223_372_036_854_775_809, 1, 0, 5]
let seqs: [Int32] = [7, 0, Int32.min, -5]

func read(_ path: String) throws -> Data { try Data(contentsOf: URL(fileURLWithPath: path)) }

func write(_ data: Data, _ path: String) throws { try data.write(to: URL(fileURLWithPath: path)) }

func build(_ name: String) -> Data {
  var b = FlatBufferBuilder(initialSize: 1)
  switch name {
  case "defaults":
    let title = b.create(string: "only")
    let root = Root.createRoot(&b, titleOffset: title)
    Root.finish(&b, end: root)
  case "missing-required":
    let start = Root.startRoot(&b)
    _ = Root.endRoot(&b, start: start)
  case "zeros":
    let title = b.create(string: "")
    let text = b.create(string: "")
    let tag = b.create(string: "tag")
    let label = RoundTrip_Label.createLabel(&b, textOffset: tag)
    let flags = b.createVector([Bool]())
    let names = b.createVector(ofOffsets: [])
    let root = Root.createRoot(
      &b, b: false, i8: 0, u8: 0, i16: 0, u16: 0, i32: 0, u32: 0, i64: 0, u64: 0, f32: 0, f64: 0,
      level: .low, signed: .zero, wide: .none_, optBool: false, optI32: 0, optU64: 0, optF64: 0,
      optLevel: .low, titleOffset: title, textOffset: text, shapeType: .label, shapeOffset: label,
      flagsVectorOffset: flags, namesVectorOffset: names)
    Root.finish(&b, end: root)
  case "full":
    let root = full(&b)
    Root.finish(&b, end: root)
  case "prefixed":
    let root = full(&b)
    Root.finish(&b, end: root, prefix: true)
  default:
    fatalError("unknown case \(name)")
  }
  return b.data
}

func full(_ b: inout FlatBufferBuilder) -> Offset {
  var inner = FlatBufferBuilder()
  let innerCircle = RoundTrip_Circle.createCircle(&inner, radius: 9.25)
  inner.finish(offset: innerCircle)
  let nested = b.createVector(inner.sizedByteArray)

  let nextTitle = b.create(string: "child")
  let next = Root.createRoot(&b, i32: 77, titleOffset: nextTitle)

  var items = [Offset]()
  for (i, name) in names.enumerated() {
    let offset = b.create(string: name)
    items.append(RoundTrip_Item.createItem(&b, nameOffset: offset, amount: Int32(i)))
  }
  let itemVector = RoundTrip_Item.sortVectorOfItem(offsets: items, &b)
  var counters = [Offset]()
  for (i, id) in ids.enumerated() {
    counters.append(RoundTrip_Counter.createCounter(&b, id: id, value: Int32(i)))
  }
  let counterVector = RoundTrip_Counter.sortVectorOfCounter(offsets: counters, &b)
  var tickets = [Offset]()
  for (i, seq) in seqs.enumerated() {
    tickets.append(RoundTrip_Ticket.createTicket(&b, seq: seq, value: Int32(i)))
  }
  let ticketVector = RoundTrip_Ticket.sortVectorOfTicket(offsets: tickets, &b)

  let points = b.createVector(ofStructs: [
    Common_Types_Vec(x: 1, y: 2), Common_Types_Vec(x: 3, y: 4),
  ])
  let x = b.create(string: "x")
  let u = b.create(string: "\u{fc}")
  let nameVector = b.createVector(ofOffsets: [x, u])
  let levels = b.createVector([Common_Types_Level.high, .mid])
  let doubles = b.createVector([0.1, -1e300])
  let longs = b.createVector([1, UInt64.max])
  let bytes = b.createVector([UInt8]([0, 255, 127]))
  let flags = b.createVector([true, false, true])
  let circle = RoundTrip_Circle.createCircle(&b, radius: 2.5)
  let shape = RoundTrip_Circle.createCircle(&b, radius: 1.5)
  let text = b.create(string: "h\u{e9}llo \u{4e16}\u{754c}")
  let title = b.create(string: "full")
  let packed = RoundTrip_Packed(
    flag: true, tiny: -7, level: .high, inner: RoundTrip_Inner(tag: 201, count: -9), small: 60001,
    grid: [-1, 0, 32767],
    cells: [RoundTrip_Inner(tag: 1, count: -3), RoundTrip_Inner(tag: 202, count: 4)],
    codes: [203, 5])
  return Root.createRoot(
    &b, b: false, i8: Int8.min, u8: 254, i16: Int16.min, u16: 65535, i32: Int32.min,
    u32: UInt32.max, i64: Int64.min, u64: UInt64.max, f32: 1.25, f64: 1e-300, level: .mid,
    signed: .plus, wide: .none_, optBool: true, optI32: -1, optU64: UInt64.max, optF64: 0.5,
    optLevel: .high, titleOffset: title, textOffset: text, class_: 11, func_: 12, object: 13,
    vec: Common_Types_Vec(x: 5, y: 6), packed: packed, circleOffset: circle, shapeType: .circle,
    shapeOffset: shape, flagsVectorOffset: flags, bytesVectorOffset: bytes,
    longsVectorOffset: longs, doublesVectorOffset: doubles, levelsVectorOffset: levels,
    namesVectorOffset: nameVector, pointsVectorOffset: points, itemsVectorOffset: itemVector,
    countersVectorOffset: counterVector, ticketsVectorOffset: ticketVector,
    nestedVectorOffset: nested, nextOffset: next)
}

func opt<T>(_ value: T?) -> String { value.map { "\($0)" } ?? "none" }

func list<S: Sequence>(_ values: S, _ show: (S.Element) -> String) -> String {
  "[" + values.map(show).joined(separator: ",") + "]"
}

func show(_ v: Common_Types_Vec) -> String { "\(v.x.bitPattern)/\(v.y.bitPattern)" }

func show(_ p: RoundTrip_Packed) -> String {
  let grid = list(0..<3) { "\(p.grid[$0])" }
  let cells = list(0..<2) { "\(p.cells[$0].tag)/\(p.cells[$0].count)" }
  let codes = list(0..<2) { "\(p.codes[$0])" }
  return "\(p.flag) \(p.tiny) \(p.level.rawValue) \(p.inner.tag) \(p.inner.count) \(p.small) "
    + "\(grid) \(cells) \(codes)"
}

func show(shapeOf r: Root) -> String {
  switch r.shapeType {
  case .none_: return "none"
  case .circle: return "Circle \(r.shape(type: RoundTrip_Circle.self)!.radius.bitPattern)"
  case .label: return "Label \(r.shape(type: RoundTrip_Label.self)!.text!)"
  }
}

func dump(_ data: Data, prefixed: Bool) throws {
  var buffer = ByteBuffer(data: data)
  let r: Root
  if prefixed {
    // The checked variants of the runtime look for the identifier, and start
    // verifying, at offsets that ignore the prefix.
    r = getPrefixedSizeRoot(byteBuffer: &buffer)
    print("identifier=\(data[8..<12].elementsEqual(Root.id.utf8))")
  } else {
    do {
      r = try getCheckedRoot(byteBuffer: &buffer, fileId: Root.id)
    } catch FlatbuffersErrors.bufferIdDidntMatchPassedId {
      print("identifier=false")
      return
    }
    print("identifier=true")
  }
  print("b=\(r.b)")
  print("i8=\(r.i8)")
  print("u8=\(r.u8)")
  print("i16=\(r.i16)")
  print("u16=\(r.u16)")
  print("i32=\(r.i32)")
  print("u32=\(r.u32)")
  print("i64=\(r.i64)")
  print("u64=\(r.u64)")
  print("f32=\(r.f32.bitPattern)")
  print("f64=\(r.f64.bitPattern)")
  print("level=\(r.level.rawValue)")
  print("signed=\(r.signed.rawValue)")
  print("wide=\(r.wide.rawValue)")
  print("opt_bool=\(opt(r.optBool))")
  print("opt_i32=\(opt(r.optI32))")
  print("opt_u64=\(opt(r.optU64))")
  print("opt_f64=\(opt(r.optF64?.bitPattern))")
  print("opt_level=\(opt(r.optLevel?.rawValue))")
  print("title=\(r.title!)")
  print("text=\(opt(r.text.map { "'\($0)'" }))")
  print("class=\(r.class_)")
  print("func=\(r.func_)")
  print("object=\(r.object)")
  print("vec=\(opt(r.vec.map { show($0) }))")
  print("packed=\(opt(r.packed.map { show($0) }))")
  print("circle=\(opt(r.circle?.radius.bitPattern))")
  print("shape=\(show(shapeOf: r))")
  print("flags=\(list(r.flags) { "\($0)" })")
  print("bytes=\(list(r.bytes) { "\($0)" })")
  print("longs=\(list(r.longs) { "\($0)" })")
  print("doubles=\(list(r.doubles) { "\($0.bitPattern)" })")
  print("levels=\(list(r.levels) { "\($0.rawValue)" })")
  print("names=\(list(r.names) { $0! })")
  print("points=\(list(r.points) { show($0) })")
  print("items=\(list(r.items) { "\($0.name!):\($0.amount)" })")
  print("counters=\(list(r.counters) { "\($0.id):\($0.value)" })")
  print("tickets=\(list(r.tickets) { "\($0.seq):\($0.value)" })")
  print("item_by_key=\(list(names) { opt(r.itemsBy(key: $0)?.amount) })")
  print("counter_by_key=\(list(ids) { opt(r.countersBy(key: $0)?.value) })")
  print("ticket_by_key=\(list(seqs) { opt(r.ticketsBy(key: $0)?.value) })")
  print(
    "missing_keys=\(r.itemsBy(key: "absent") == nil)"
      + "\(r.countersBy(key: 4) == nil)\(r.ticketsBy(key: 4) == nil)")
  if r.nested.isEmpty {
    print("nested=none")
  } else {
    var nested = ByteBuffer(bytes: Array(r.nested))
    let circle: RoundTrip_Circle = getRoot(byteBuffer: &nested)
    print("nested=\(circle.radius.bitPattern)")
  }
  print("next=\(opt(r.next.map { "\($0.title!):\($0.i32)" }))")
}

func mutate(_ data: Data) -> Data {
  var buffer = ByteBuffer(data: data)
  let root: Root = getRoot(byteBuffer: &buffer)
  precondition(root.mutate(i32: 99))
  precondition(root.mutate(u8: 255))
  precondition(root.mutate(level: .mid))
  precondition(root.mutablePacked!.mutate(small: 65535))
  precondition(root.mutablePacked!.inner.mutate(tag: 254))
  precondition(root.mutate(longs: UInt64.max - 1, at: 1))
  return buffer.withUnsafeBytes { Data($0) }
}

let arguments = CommandLine.arguments
switch arguments[1] {
case "write": try write(build(arguments[2]), arguments[3])
case "read": try dump(read(arguments[3]), prefixed: arguments[2] == "prefixed")
case "mutate": try write(mutate(read(arguments[2])), arguments[3])
default: fatalError("unknown command \(arguments[1])")
}
