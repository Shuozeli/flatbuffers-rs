<!-- agent-updated: 2026-12-30T20:31:00Z -->
# Swift, Java and Kotlin Code Generation

`--swift`, `--java` (`-j`) and `--kotlin` generate readers and builders for the
official FlatBuffers runtimes, version 26.12.11. API and file layout follow the
official `flatc` of that version, so existing application code keeps compiling.

| Flag | Output | Runtime |
|---|---|---|
| `--swift` | `schema_generated.swift` | `FlatBuffers` Swift package |
| `--java` | one file per type, `My/Namespace/Type.java` | `com.google.flatbuffers:flatbuffers-java` |
| `--kotlin` | one file per type, `My/Namespace/Type.kt` | `flatbuffers-java`; the code is Kotlin for the JVM |

`--gen-mutable` adds mutators, `--gen-all` includes the types of included
schemas, and `--no-includes` leaves out the imports in Swift. `--filename-suffix`
applies to Swift only, because Java and Kotlin files are named after their type.

| Flag | Language | Effect |
|---|---|---|
| `--gen-object-api` | Java | A `*T` class per type with `unpack`, `pack`, `serializeToBinary` and `deserializeFromBinary` |
| `--object-prefix`, `--object-suffix` | Java | Names of these classes, instead of the suffix `T` |
| `--java-package-prefix` | Java | Prefix of every package |
| `--gen-nullable`, `--java-checkerframework`, `--gen-generated` | Java | Annotations; they need their own libraries |
| `--java-primitive-has-method` | Java | `hasX()` for every scalar field |
| `--gen-onefile` | Java, Kotlin | One file per schema. Java does not compile it if it has more than one type, as with upstream |
| `--gen-jvmstatic` | Kotlin | `@JvmStatic` on companion functions |
| `--reflect-names` | Kotlin | `names` and `name()` on enums; Java enums always have them |
| `--kotlin-kmp` | Kotlin Multiplatform | A separate backend, see below |

Swift only:

- `--gen-object-api` adds a class per table, `MonsterT`, with `unpack()`,
  `pack()` and `serialize()`. `--object-prefix` and `--object-suffix` change
  its name.
- `--gen-json-emit` makes the types `Encodable`, for `JSONEncoder`.
- `--swift-implementation-only` imports the runtime with `internal import` and
  makes the types `internal`. Every other file of the module that imports
  `FlatBuffers` must then state an access level too.

## Supported

Scalars and their defaults, optional scalars (`= null`), strings, enums,
structs, fixed-length arrays, tables, vectors, unions, namespaces, required
fields, keys with sorting and lookup, nested FlatBuffers, file identifiers and
size prefixes. For Swift and Java also the Object API.

## Not supported

These stop with an error and write no file:

| Schema | Languages |
|---|---|
| `offset64`, `vector64` | all |
| Two fields whose names become equal, such as `a_b` and `aB` | all |
| Defaults for strings and vectors | Java, Kotlin |
| A type named like a class the generated code uses, such as `Struct` or `String` | Java, Kotlin |
| A type without a namespace used from inside one; neither language can import it | Java without `--java-package-prefix`, Kotlin |
| `bool` keys | Java, Kotlin |
| An enum without members, or with two members of the same value | Swift |
| Struct padding that cannot be expressed in Swift (for example from `force_align`) | Swift |

These print a warning (silenced by `--no-warnings`), and the rest is generated:

- `--gen-object-api` with `--kotlin`, which has no Object API.
- `rpc_service`: only its message types are generated. `--grpc` adds the service
  code for Swift and Java, without a warning.
- Swift, `bit_flags` enums: a Swift enum cannot hold combined flags. In a table
  they read as the field's default; in a struct reading them traps.
- Swift, enum fields whose default is not a member: an absent field reads as the
  first member.
- Swift, code that does not compile or work, the same as that of upstream:
  - enum members called `min` or `max`, and fields called `as`;
  - object API: optional enum fields, and tables called `T`;
  - JSON: vectors of unions, unless the field is called `characters`, and only
    one of them per table.
- Java and Kotlin, union members that are structs or strings: they can be
  written, but the accessor only returns tables.
- Kotlin Multiplatform, tables with a key: see
  [Kotlin Multiplatform](#kotlin-multiplatform).

Kotlin ignores the `private` attribute, as upstream does.

## Swift gRPC

`--swift --grpc` writes `schema.grpc.swift` for grpc-swift 2, which needs
Swift 6. The code is the same as that of upstream, with its limits. Both print a
warning:

- A request has the type of the response. It only works if both tables have the
  same layout.
- A file with more than one service does not compile.

## Differences from upstream

The output is otherwise the same as that of the official `flatc`, byte for byte.
These differences fix wrong results:

| Languages | Difference | Reason |
|---|---|---|
| all | String keys compare as unsigned UTF-8 bytes, `ulong` keys as unsigned | Vectors sorted by one language must be searchable in every other |
| Kotlin | Number keys are compared, not subtracted | Upstream misplaces unsigned keys above the signed range and keys far apart |
| Swift | Lookup reads scalar keys through the accessor; they are always written | Upstream reads an absent key from the wrong place |
| Java, Kotlin | Lookup finds entries whose key is absent because it is the default | Upstream reads the key from the wrong place |
| Java, Kotlin | Optional scalars are always written | Upstream drops an optional 0, which then reads as absent |
| Java | `createX` of a table with optional scalars therefore sets them all | Use `startX`, `addX` and `endX` to leave one out |
| Java | Unsigned values in fixed-length arrays read as unsigned | Upstream returns negative numbers |
| Java, Kotlin | An enum without members has no `NONE` constant | The schema does not declare one |
| Swift | The object API packs vectors of structs in order | Upstream writes them reversed |
| Swift | `{{` and a final `\` in comments stay as they are | Upstream changes them or joins the next line |
| Kotlin | Unsigned defaults in builders are printed as signed numbers | Upstream never matches such a default, so it is always written, or does not compile |

These fix code that does not compile, or that upstream rejects:

| Languages | Difference |
|---|---|
| Java | Files are named after the escaped type, `class_.java`; packages and parameters of mutators avoid keywords |
| Java | `ulong` enum values above the signed range are printed as the signed number with the same bits |
| Java, Kotlin | Documentation comments cannot end or open a comment early |
| Kotlin | Types and packages named like a keyword are escaped wherever they are used |
| Kotlin | Import aliases where a field hides a package of the same name |
| Kotlin | The smallest `long` is printed as `Long.MIN_VALUE` |
| Kotlin | `float` and `double` keys can be compared; the accessor of a required union throws instead of returning null |
| Kotlin | Fixed-length arrays are supported |
| Swift | Enum fixed-length arrays name their storage type; availability checks on every file with arrays |
| Swift | Enum keys |
| Swift | String defaults keep characters outside of ASCII, and float defaults such as `.5` and `5.` get a zero |

The Java Object API is that of upstream, with its limits:

- It does not compile for structs with arrays of enums, `ubyte` or `ushort`, and
  for a field that converts to the name of a local variable, such as `_o` or
  `_e`.
- `pack` throws a `NullPointerException` for an optional scalar that is null,
  unless the table has a struct field or more than 126 fields.
- It turns absent vectors into empty ones.

## Kotlin Multiplatform

`--kotlin-kmp` writes `my/namespace/Type.kt` for the `flatbuffers-kotlin`
runtime, always byte for byte as upstream. Upstream has no fixed-length arrays
there, and its code does not compile for enum keys and for structs with a nested
struct whose name has an underscore.

Keys have limits there that `--kotlin` does not have, each with a warning:
string keys with bytes above 0x7F, `int`, `uint`, `long` and `ulong` keys that
are 2^31 or more apart, and floating point keys less than 1 apart are sorted
differently than in other languages; and a lookup does not find an entry whose
scalar key is the default and was left out by its writer. Optional scalars are
written correctly.

## Runtime behavior to know about

These come from the official 26.12.11 runtimes, whichever compiler generated the
code:

- Swift checks required fields with `assert`, so builds with `-O` do not check
  them.
- The Swift verifier crashes when the runtime is built file by file with Swift
  6.3. Whole-module builds (`-wmo`, the default for release builds in SwiftPM)
  work.
- Fixed-length arrays in Swift use `InlineArray`: Swift 6.2 and, on Apple
  platforms, OS version 26.

## Tests

Snapshots and command-line tests run with every `cargo test`. The tests that
compile and run generated code need real toolchains, are ignored by default and
fail if something is missing. The Swift ones need `swiftc` and `swift` 6.2, the
upstream Go test `go`, and the Python ones `python3` with NumPy:

```bash
export FLATBUFFERS_SOURCE=/path/to/flatbuffers   # official source, v26.12.11
export JAVA_HOME=/path/to/jdk
export KOTLINC=/path/to/kotlinc
export KOTLIN_STDLIB=/path/to/kotlin-stdlib.jar
export OFFICIAL_FLATC=/path/to/flatc             # official binary, v26.12.11
CARGO_INCREMENTAL=0 cargo test --release --locked -p flatc-rs \
  --test runtime_language_codegen_test --test runtime_language_round_trip_test \
  --test upstream_runtime_language_test --test swift_object_api_test \
  -- --ignored
```

They cover:

- compiling every snapshot schema with `swiftc`, `javac` and `kotlinc`;
- writing the same messages in Rust and in each language, reading every buffer
  on both sides and comparing all fields; Rust also verifies each buffer;
- in Swift, reading buffers into the object API and packing them again, and the
  output of `JSONEncoder`;
- in-place mutation, wrong file identifiers and missing required fields;
- a message from JSON through the Java Object API and back;
- comparing the output with the official `flatc`, see also
  `cli/tests/official_output_test.rs`;
- the tests of upstream itself, see [upstream-tests.md](upstream-tests.md).

`official_output_test` compares the output byte for byte, except for the
differences above. For Java and Kotlin it skips the bodies of the key functions.

Last run on Linux (arm64) with Swift 6.2.4, OpenJDK 17 and Kotlin 2.0.20. Not
tested with this version: macOS, Windows, x86-64, Android, iOS devices, Kotlin Multiplatform on
JavaScript and native targets, big-endian
machines and older compiler versions. CI does not run these tests.
