<!-- agent-updated: 2026-12-30T09:12:44Z -->
# Tests from Upstream FlatBuffers

The tests of google/flatbuffers v26.12.11 that apply to this compiler run here
too. Their data is in [testdata/upstream](../testdata/upstream/README.md).

## What runs

| Upstream | Here |
|---|---|
| `tests/rust_usage_test/tests/`, allocation check, zeroed vtables and `serialize` feature | `upstream-tests/tests/{integration,arrays,more_defaults,optional_scalars,include,alloc_check,serialize,vtable_zeroed}_test.rs` |
| Parser, JSON, evolution, conform, reflection and default tests of `tests/*.cpp` | `upstream-tests/tests/{parser,schema_and_json}_test.rs` |
| Schema, JSON and evolution cases of `tests/64bit/offset64_test.cpp`; `union_underlying_type_test.fbs` | `upstream-tests/tests/offset64_test.rs`, `typescript-tests/upstream/` |
| Not from upstream: 3,000 small schemas with what the official compiler says about them | `upstream-tests/tests/schema_verdict_test.rs` |
| `tests/proto_test.cpp`, `tests/prototest/` | `compiler/tests/proto_test.rs` |
| `tests/flexbuffers_test.cpp` | `compiler/src/flexbuffers/tests.rs` |
| `tests/annotated_binary/` and the `.afb` files | `upstream-tests/tests/annotated_binary_test.rs` |
| `tests/flatc/flatc_{ts,kotlin,schema}_tests.py` | `cli/tests/upstream_cli_test.rs` |
| `tests/ts/JavaScript*Test.js`, the tests of import paths and `--ts-undefined-for-optionals`, and the schemas of `TypeScriptTest.py` | `typescript-tests/upstream/` |
| `flattests` and `test_cpp17` (all C++ test sources), with the official C++ library and with [ours](cpp-api.md) in its place; `sample_text`, `sample_bfbs` | `cli/tests/upstream_cpp_test.rs` |
| `py_test.py`, `py_flexbuffers_test.py`, `go_test.go`, `JavaTest.java`, `KotlinTest.kt`, `FlatBufferBuilderTest.kt` (Kotlin Multiplatform), `tests/swift/Tests/Flatbuffers/` | `cli/tests/upstream_runtime_language_test.rs` |

The last two need real toolchains and are ignored by default; see
[swift-java-kotlin.md](swift-java-kotlin.md#tests). Everything else runs with
`cargo test --workspace --all-features` and `pnpm --dir typescript-tests test`.

The tests of upstream for C#, Dart, Lobster, Lua, Nim, PHP and gRPC are not in
this repository. They were run by hand on code from this compiler; see
[languages.md](languages.md#what-has-been-tested).

Upstream's `tests/flatc/main.py` gives the same result with this compiler as with
the official one: 26 of 36 tests pass. The nine TypeScript tests expect a file
layout that the official compiler no longer writes, and
`CircularStructDependency` needs a file that is not in the repository.

## What does not run

| Upstream tests | Reason |
|---|---|
| FlexBuffers: changing values in place, and runtimes in generated code | The compiler only converts from and to JSON |
| `grpc/tests/go_test.go`, `grpctest_callback*.cpp` | They do not compile with the output of the official compiler either |
| `flatbuffers-reflection` crate, `no_std` binary, garbage-filled allocator, Bazel and bundler setups | Test the official runtime or build files, not generated code |
| `tests/fuzzer/` | Needs libFuzzer. Six of the eight fuzzers were run by hand, see [cpp-api.md](cpp-api.md#tests); `fuzz_test.rs` and `random_schema_test.rs` always run |

Five Rust tests check debug assertions of the `flatbuffers` crate and are
ignored, since the tests run in release mode.

## Deliberate differences

- JSON output: `nan` and `inf` are written with quotes, so that it is valid JSON.
- JSON input: the command line tool, `json::read_typed_json` and the C++ library
  have the rules of upstream. The Rust functions `parse_json_text` and
  `json_to_binary` also accept `null` as absent for any scalar, the floats `0x0`
  and `0Xe`, and `1.0` for an integer or bool, and need the type field of a union
  (`test_type` next to `test`).
- 64-bit vectors: upstream's JSON parser can write a gap between the length and
  the elements, writes a 32-bit length for a nested buffer, and can't print
  these fields. Here they are written and read as the generated C++ code does.
- Unions with an underlying type: upstream's JSON parser writes one byte for the
  type and can't print such a union. Here it has its full width.
- FlexBuffers: a buffer that uses the same data more than about 64 times is read;
  upstream's verifier rejects it. Upstream reads hexadecimal and out-of-range
  integers in JSON as 0, and so do we.
- `--proto`: nesting is limited to 64 levels. The file must be UTF-8.
- Annotated binaries: invalid UTF-8 is shown as U+FFFD. After an invalid vtable
  entry, upstream lists the last entries twice.
- Schemas: this compiler accepts and rejects the same ones as upstream, and finds
  the same type for a name. `schema_verdict_test.rs` has recorded cases. The
  exceptions:
  - A struct that is used before its declaration as the type of an RPC method or
    of a field and then as `root_type` is an error, since these must be tables.
    Upstream does not look again and accepts it.
  - `--kotlin` also accepts fixed-length arrays, which upstream does not have there.
  - The WASM API rejects includes with an absolute path or that leave the
    directories of the including file and of the include paths.
- Schemas with bytes that are not UTF-8 in a comment are read, as upstream does.
  In a doc comment these bytes become U+FFFD in the output.
- A string field with the default `"0"` has this default in Rust and
  TypeScript, and is not optional in a `.bfbs`. Upstream takes it for no default.
- Two names for one number in an enum are accepted, except for the lowest number,
  as upstream does. What upstream then writes does not compile in C++ and Go, and
  gives wrong names in Java and Kotlin; here only one of the names is used. It is
  an error for Swift and Nim, whose enums cannot have it.
- C++: text from the schema, such as a default or the file identifier, is always
  a valid literal with the same text. Upstream does not escape the identifier and
  the file extension, and writes control characters as `\u0001`, which is an
  error, and characters above U+FFFF as two of them.
- Rust and TypeScript: see [languages.md](languages.md#rust).
- Lua and Nim: with `-o`, upstream makes the directories of namespaces in the
  working directory and writes nothing when they are missing in the output
  directory. Here all files are written into the output directory.
- Nim: a table `A.B` with a field of a type in the namespace `A.B` is an error;
  upstream does not finish.
