<!-- agent-updated: 2026-12-30T20:31:00Z -->
# Languages

All generated code uses the official FlatBuffers 26.12.11 runtime of the
language. The generators are ports of the official ones, and write the same files
byte for byte unless this page or [swift-java-kotlin.md](swift-java-kotlin.md)
says otherwise. Only `--rust-pluggable-buffer` and `--python-models` have a
generator of their own.

## What has been tested

| Language | Same as the official `flatc` | Compiled and run |
|----------|------------------------------|------------------|
| C++ | yes | upstream's C++ tests, with C++14 and C++17 |
| Go | yes | upstream's `go_test.go` |
| Java, Kotlin, Swift | except for documented differences | yes, see [swift-java-kotlin.md](swift-java-kotlin.md#tests) |
| Kotlin Multiplatform | yes | on the JVM only |
| Python | yes | upstream's tests, with and without NumPy |
| Rust | except for [documented differences](#rust) | yes, upstream's tests |
| TypeScript | except for [documented differences](#typescript) | yes, upstream's tests |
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
| Structs as union members | the same, and Rust with `--rust-pluggable-buffer` |
| Strings as union members | the same as for vectors of unions |
| Defaults for strings and vectors | C++, Nim, Rust, Swift, TypeScript |
| `offset64`, `vector64` | C++ |
| Unions with an underlying type | C++, TypeScript (up to 32 bits) |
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
- C++, C#, TypeScript: in a `bit_flags` union (`NONE = 1`), `NONE` is treated as
  an empty value instead of falling through to the next member or referencing a
  nonexistent `NONE` type (upstream's C++ Object API does not compile, and its
  C# and TypeScript switch statements fall through).

In Rust and TypeScript, a string field with the default `"0"` keeps it, and in
TypeScript also one with `"null"`; upstream takes these for no default.

### Rust

In each of these cases, what upstream writes does not compile:

- Keywords of the editions 2018 and 2024 (`async`, `await`, `dyn`, `gen`, `try`)
  get the suffix `_`, like the others. So do keywords as names of types where
  upstream forgets it.
- Text from the schema, such as defaults and the file identifier, is escaped.
  A documentation comment cannot swallow the next line with a `\` at its end.
- The default of a `bit_flags` field that combines several flags is
  `from_bits_retain(…)`, and one that is no value of the enum is `E(…)`.
- Defaults of floats are valid literals. One that is too large for a `float` is
  `f32::INFINITY`.
- Floats as `key` are compared with `total_cmp`, `bit_flags` by their bits.
  Structs or arrays as `key` are an error.
- `--no-leak-private-annotation`: private `bit_flags` are exported with
  `pub(crate)`.
- `nested_flatbuffer`: a vector with a default is no `Option`. A short name is
  the type that the schema means; upstream looks only in the last namespace of the
  file, and crashes if it is not there.
- Names of included files and `--include-prefix` become names of modules:
  `a-b.fbs` is `a_b_generated`, the prefix `a/b` is `a::b`.
- `--rust-module-root-file`: directories have the names that `mod.rs` uses, also
  for keywords. With several schemas, `mod.rs` has the types of all of them;
  upstream overwrites it. Two types with the same file are an error.

### TypeScript

- The default of an enum field that is no value of the enum, such as 0 or a
  combination of flags, is written as `3 as Flags`. Upstream writes the first
  value of the enum, which is wrong.
- `--ts-undefined-for-optionals`: absent strings and typed arrays are
  `undefined`, too. Upstream returns `null` where the type says `undefined`. Its
  Object API does not compile either, and `pack` throws if a union has no value.
- Two imports with the same name get different ones.
- If the module of all exports has the name of a type's module, it is
  `name_generated.ts`; upstream overwrites the type. A type `Bar` next to a
  namespace `bar` is an error, since both need `bar.ts`.
- Modules of namespaces export only the namespaces inside them, and are written
  even if nothing else needs their directory. Upstream loses these files.
- `--object-prefix` applies to exports as well.
- The type of a union without members is `never`; upstream writes none.
- For a union named `Object`, imports use the names that its module exports
  (`unionToObject`, `unionListToObject`); upstream appends `_` to them, which
  does not compile.
- File identifiers are escaped, and hexadecimal floats are written in decimal.
- A union with an underlying type of 64 bits is an error. Upstream's code does
  not compile.

## Known problems, the same as upstream

- Python: the functions that create vectors of tables and strings need the
  26.12 runtime.
- Python, `--python-typing`: tables of different files that refer to each other
  give a circular import. With `--grpc`, the `.pyi` file of a method that only
  the client streams has a syntax error.
- Python: a namespace that is a keyword is imported as `lambda_`, but its
  directory is `lambda`.
- Swift, `--grpc`: see [swift-java-kotlin.md](swift-java-kotlin.md#swift-grpc).
