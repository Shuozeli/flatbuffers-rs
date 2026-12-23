<!-- agent-updated: 2026-12-23T14:00:28Z -->
# Swift, Java and Kotlin Code Generation

`--swift`, `--java` (`-j`) and `--kotlin` generate readers and builders for the
official FlatBuffers runtimes, version 25.12.19. API and file layout follow the
official `flatc` of that version, so existing application code keeps compiling.

| Flag | Output | Runtime |
|---|---|---|
| `--swift` | `schema_generated.swift` | `FlatBuffers` Swift package |
| `--java` | one file per type, `My/Namespace/Type.java` | `com.google.flatbuffers:flatbuffers-java` |
| `--kotlin` | one file per type, `My/Namespace/Type.kt` | `flatbuffers-java`; the code is Kotlin for the JVM |

`--gen-mutable` adds mutators, `--gen-all` includes the types of included
schemas, and `--no-includes` leaves out the imports in Swift.
`--filename-suffix` and `--filename-ext` apply to Swift only, because Java and
Kotlin files are named after their type.

## Supported

Scalars and their defaults, optional scalars (`= null`), strings, enums,
structs, fixed-length arrays, tables, vectors, unions, namespaces, required
fields, keys with sorting and lookup, nested FlatBuffers, file identifiers and
size prefixes.

## Not supported

These stop with an error and write no file:

| Schema or option | Languages |
|---|---|
| `--gen-object-api` | all |
| `offset64`, `vector64` | all |
| Two fields whose names become equal, such as `a_b` and `aB` | all |
| Defaults for strings and vectors | Java, Kotlin |
| A type named like a class the generated code uses, such as `Struct` or `String` | Java, Kotlin |
| A type without a namespace used from inside one; neither language can import it | Java, Kotlin |
| An enum without members | Swift |

These print a warning (silenced by `--no-warnings`), and the rest is generated:

- `rpc_service`: only its message types are generated.
- Swift, `bit_flags` enums: a Swift enum cannot hold combined flags. In a table
  they read as the field's default; in a struct reading them traps.
- Swift, enum fields whose default is not a member: an absent field reads as the
  first member.
- Java and Kotlin, union members that are structs or strings: they can be
  written, but the accessor only returns tables.

Kotlin ignores the `private` attribute, as upstream does.

## Differences from upstream

The output is otherwise the same as that of the official `flatc`. These
differences fix wrong results or code that does not compile:

| Languages | Difference | Reason |
|---|---|---|
| all | String keys compare as unsigned UTF-8 bytes, `ulong` keys as unsigned | Vectors sorted by one language must be searchable in every other |
| Swift | Sorting and lookup read the key itself; scalar keys are always written | Upstream compares field positions, and an absent key cannot be sorted |
| Java, Kotlin | Lookup finds entries whose key is absent because it is the default | Upstream reads the key from the wrong place |
| Java, Kotlin | Optional scalars are always written | Upstream drops an optional 0, which then reads as absent |
| Java | `createX` of a table with optional scalars therefore sets them all | Use `startX`, `addX` and `endX` to leave one out |
| Java | Unsigned values in fixed-length arrays read as unsigned | Upstream returns negative numbers |
| Java | Parameters of mutators avoid keywords | Upstream does not compile |
| Java | Files are named after the escaped type, `class_.java` | A public class must match its file name |
| Java, Kotlin | An enum without members has no `NONE` constant | The schema does not declare one |
| Kotlin | Unsigned defaults in builders are printed as signed numbers | Upstream never matches such a default, so it is always written |
| Kotlin | Fixed-length arrays are supported | Upstream rejects them |
| Kotlin | Import aliases where a field hides a package of the same name | Upstream does not compile |
| Swift | Enum fixed-length arrays name their storage type; availability checks on every file with arrays | Upstream does not compile |

## Runtime behavior to know about

These come from the official 25.12.19 runtimes, whichever compiler generated the
code:

- Swift checks required fields with `assert`, so builds with `-O` do not check
  them.
- The Swift verifier crashes when the runtime is built file by file with Swift
  6.3. Whole-module builds (`-wmo`, the default for release builds in SwiftPM)
  work.
- In Swift, the checked readers for size-prefixed buffers look for the file
  identifier in the wrong place.
- Fixed-length arrays in Swift use `InlineArray`: Swift 6.2 and, on Apple
  platforms, OS version 26.

## Tests

Snapshots and command-line tests run with every `cargo test`. The tests that
compile and run generated code need real toolchains, are ignored by default and
fail if something is missing:

```bash
export FLATBUFFERS_SOURCE=/path/to/flatbuffers   # official source, v25.12.19
export JAVA_HOME=/path/to/jdk
export KOTLINC=/path/to/kotlinc
export KOTLIN_STDLIB=/path/to/kotlin-stdlib.jar
export OFFICIAL_FLATC=/path/to/flatc             # official binary, v25.12.19
CARGO_INCREMENTAL=0 cargo test --release --locked -p flatc-rs-compiler --features cli \
  --test runtime_language_codegen_test --test runtime_language_round_trip_test \
  -- --ignored
```

They cover:

- compiling every snapshot schema with `swiftc`, `javac` and `kotlinc`;
- writing the same messages in Rust and in each language, reading every buffer
  on both sides and comparing all fields; Rust also verifies each buffer;
- in-place mutation, wrong file identifiers and missing required fields;
- comparing the output with the official `flatc`.

Last run on macOS (arm64) with Swift 6.3.3, OpenJDK 17 and Kotlin 2.0.20. Not
tested: Linux and Windows, Android, iOS devices, Kotlin Multiplatform, big-endian
machines and older compiler versions. CI does not run these tests.
