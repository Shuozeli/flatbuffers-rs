<!-- agent-updated: 2026-12-24T16:00:00Z -->
# Languages

All generated code uses the official FlatBuffers 26.12.11 runtime of the
language. Rust and TypeScript have their own generators. The others are ports of
the official generators, and write the same files byte for byte unless this page
or [swift-java-kotlin.md](swift-java-kotlin.md) says otherwise.

## What has been tested

| Language | Same as the official `flatc` | Compiled and run |
|----------|------------------------------|------------------|
| C++ | yes | upstream's C++ tests, with C++14 and C++17 |
| Go | yes | upstream's `go_test.go` |
| Java, Kotlin, Swift | except for documented differences | yes, see [swift-java-kotlin.md](swift-java-kotlin.md#tests) |
| Kotlin Multiplatform | yes | on the JVM only |
| Python | yes | upstream's tests, with and without NumPy |
| Rust, TypeScript | own output | yes |
| C# | yes | upstream's tests on .NET 8, also with `UNSAFE_BYTEBUFFER` and `ENABLE_SPAN_T` |
| Dart, PHP 8.3 | yes | upstream's tests |
| Lua | yes | upstream's tests with LuaJIT and Lua 5.1 to 5.4 |
| Nim 2.2 | yes | upstream's tests |
| Lobster | yes | upstream's test, with the Lobster of December 2025. Newer versions reject the generated `+inf` and upstream's runtime |
| JSON Schema | yes | checked with Python's `jsonschema` |
| gRPC for C++, Java, Python | yes | upstream's client and server tests |
| gRPC for Go, Swift, TypeScript | yes | upstream's greeter example, client and server; for Swift with grpc-swift 2 |

These tests ran on Linux (arm64), on files that upstream's
`scripts/generate_code.py` wrote with this compiler in place of `flatc`. CI does
not run them.

"The same" means that every schema of `testdata/upstream` was compared with
several sets of flags; see [upstream-tests.md](upstream-tests.md).

## What is not supported

These are errors, as in the official compiler:

| Feature | Languages that have it |
|---------|------------------------|
| Fixed-length arrays | C++, C#, Java, JSON Schema, Kotlin (JVM), Python, Rust, Swift, TypeScript |
| Optional scalars | all but Dart, JSON Schema, Lua, PHP |
| Vectors of unions | C++, C#, Java, Kotlin, Kotlin Multiplatform, Nim, PHP, Swift, TypeScript |
| Structs as union members | the same, and Rust |
| Strings as union members | the same as for vectors of unions |
| Defaults for strings and vectors | C++, Nim, Rust, Swift, TypeScript |
| `offset64`, `vector64` | C++ |
| Unions with an underlying type | C++, TypeScript |
| Structs or arrays as `key` | TypeScript has no lookup by key. An error for Java, Kotlin, Rust and Swift; the others do what upstream does |

## Differences from upstream

- Hexadecimal floats such as `0x1.8p3` are written in decimal. Upstream copies
  them, which is not valid in Python, C#, Dart and others.
- Nim: a table `A.B` with a field of a type in the namespace `A.B` is an error;
  upstream does not finish.
- C++, Go, Java, Kotlin: if two values of an enum have the same number, the tables
  of names have only one of them. It is an error for Swift and Nim. Upstream writes
  code that does not compile, or that returns wrong names.
- Nim: the default `-0.0` keeps its sign; upstream writes `0.0`.
- Lua and Nim: all files are written into the directory of `-o`. Upstream makes
  the directories of namespaces in the working directory.
- C++: name collisions in the object API are errors.
- C++, `--grpc-callback-api`: the same as upstream, whose code does not compile
  with gRPC 1.51: it declares `CallbackService` inside `StubInterface` but defines
  it as `MonsterStorage::CallbackService`.
- C++: text from the schema, such as the file identifier, is always a valid
  literal. Upstream does not escape the identifier, and writes control
  characters in a way that does not compile.
- Dart: a type without a namespace can be used from inside one. Upstream writes
  an import that does not compile. Included files are always imported; upstream
  leaves out those that it finds by two different paths.
- Python: a short name in `nested_flatbuffer` is found even if the last namespace
  of the file is a keyword; upstream crashes.
- Rust: structs or arrays as `key` are an error; what upstream writes does not
  compile.

## Known problems, the same as upstream

- Python: the functions that create vectors of tables and strings need the
  26.12 runtime.
- Python, `--python-typing`: tables of different files that refer to each other
  give a circular import. With `--grpc`, the `.pyi` file of a method that only
  the client streams has a syntax error.
- Python: a namespace that is a keyword is imported as `lambda_`, but its
  directory is `lambda`.
- Swift, `--grpc`: see [swift-java-kotlin.md](swift-java-kotlin.md#swift-grpc).
