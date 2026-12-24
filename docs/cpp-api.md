<!-- agent-updated: 2026-12-24T09:00:00Z -->
# C++ Library

`cpp-api/` is the library part of FlatBuffers' C++ API, implemented by this
compiler: programs that use `flatbuffers::Parser`, `GenText` or the functions of
`reflection.h` and `util.h` can be linked with it instead of the official
library. All of upstream's C++ tests pass with it, without a change to them.

It is for source code, not for binaries: a program has to be compiled with the
header `flatbuffers/idl.h` of this crate.

## What is from where

| Part | Source |
|---|---|
| `flatbuffers/idl.h` | `cpp-api/include/`, only the public part |
| `idl_parser.cpp`, `idl_gen_text.cpp`, `reflection.cpp`, `util.cpp`, `file_manager.cpp`, `file_name_manager.cpp`, `idl_gen_fbs.cpp` | replaced by Rust and the thin C++ files in `cpp-api/cpp/` |
| Everything that is only in headers: `flatbuffer_builder.h`, `verifier.h`, `flexbuffers.h`, `minireflect.h`, `registry.h`, the inline functions of `util.h` and `reflection.h` | the official headers, 26.12.11 |

The templates in the official headers are compiled into the program itself, so
they can't come from a library in another language. The C++ files here only
convert types and call the C functions of `cpp-api/cpp/flatc_rs.h`, except for
`ClassicLocale` and `SetGlobalTestLocale`, which are about the C library's
locale.

## Use

```sh
cargo build --release -p flatc-rs-cpp-api
c++ -std=c++11 -Icpp-api/include -I<flatbuffers>/include \
    program.cpp cpp-api/cpp/*.cpp target/release/libflatc_rs_cpp_api.a \
    -lpthread -ldl -lm
```

`cpp-api/include` has to come first. It works on Unix with a little-endian CPU;
it was tested on Linux (arm64) only.

## Limits

What `idl.h` does not declare does not exist here; a program that needs it does
not compile. That is

- the options and functions of the code generators, and `use_flexbuffers`;
- the definitions other than name, kind, type and presence: `structs_` and
  `enums_` have no default values, attributes, comments or enum values.

## Differences from upstream

- Error messages in `error_` have upstream's key phrases, but not the same text.
- Floats in JSON are written with as many digits as they need. Upstream writes 6
  digits for `float` and 12 for `double`, which can lose some.
- A union in JSON without a type field gets the type of another field with the
  same union, as in upstream, but the type is also written into the buffer.
- No declarations can be added to a parser after `Deserialize`.
- `include` reads files itself and does not use `SetLoadFileFunction`.
- `Verify` also accepts unions with strings and structs, and vectors of unions.
- `CopyTable` also copies vectors of unions, and aligns vectors of structs.
- `BytesConsumed` counts from the start of the source.

## Tests

```sh
FLATBUFFERS_SOURCE=<flatbuffers> cargo test -p flatc-rs-compiler --features cli \
    --test upstream_cpp_test -- --ignored rust_library
```

This copies upstream's tests, removes the official library sources from the
copy, and builds `flattests`, `test_cpp17`, `sample_text` and `sample_bfbs` with
this library and headers from this compiler. It needs `clang++`. CI does not run
it.

| Upstream | Result with this library |
|---|---|
| `flattests`: 19 source files, 107 test functions | pass; about half of them use the library, the others only the headers and the generated code |
| `test_cpp17`: 3 test functions | pass |
| `sample_text`, `sample_bfbs` | pass |
| `grpctest.cpp`, `message_builder_test.cpp` | pass, run by hand |
| Fuzzers `parser`, `scalar`, `monster`, `64bit`, `verifier`, `flexverifier` | build and run, by hand |
| Fuzzers `annotator` and `codegen` | do not build: they use the C++ classes of the annotator and the code generators |
| `grpctest_callback*.cpp` | do not compile, with the official compiler either |

Coverage of `flattests` shows that all test code runs, except for the code that
reports failures and a few branches of templates. `StructsInHashTableTest` is
empty unless Abseil is in `third_party/absl`; it passes with it.

## Speed

`cpp-api/bench/library_bench.cpp` measures both libraries with the same program.
It needs [Google Benchmark](https://github.com/google/benchmark):

```sh
cargo build --release -p flatc-rs-cpp-api
c++ -std=c++14 -O3 -DNDEBUG -Icpp-api/include -I<flatbuffers>/include \
    cpp-api/bench/library_bench.cpp cpp-api/cpp/*.cpp \
    target/release/libflatc_rs_cpp_api.a -lbenchmark -lpthread -ldl -lm
```

For the official library, leave out the first include path, and use its sources
instead of `cpp-api/cpp/*.cpp` and the static library.

CPU time on Linux arm64 with g++ 12, median of 7 runs. Above 1, this library is
slower.

| | Official | Rust | Ratio |
|---|---|---|---|
| Parse a schema, 3 types | 11.5 us | 18.6 us | 1.61 |
| Parse a schema, 2000 types | 16.5 ms | 18.2 ms | 1.10 |
| Write a binary schema, 3 types | 2.7 us | 4.4 us | 1.61 |
| Write a binary schema, 2000 types | 4.5 ms | 3.9 ms | 0.87 |
| Read a binary schema, 3 types | 11.1 us | 11.7 us | 1.06 |
| Read a binary schema, 2000 types | 9.4 ms | 11.0 ms | 1.17 |
| JSON to binary, 1 table | 5.8 us | 6.0 us | 1.03 |
| JSON to binary, 10000 tables | 53.2 ms | 52.8 ms | 0.99 |
| Binary to JSON, 1 table | 6.2 us | 4.3 us | 0.69 |
| Binary to JSON, 10000 tables | 70.4 ms | 41.3 ms | 0.59 |
| JSON to FlexBuffer, 1 table | 2.9 us | 2.9 us | 1.01 |
| JSON to FlexBuffer, 10000 tables | 21.7 ms | 19.9 ms | 0.92 |
| `Verify` by reflection, 1 table | 0.1 us | 0.2 us | 1.64 |
| `Verify` by reflection, 10000 tables | 0.70 ms | 0.76 ms | 1.08 |
| `CopyTable`, 1 table | 0.4 us | 0.4 us | 0.95 |
| `CopyTable`, 10000 tables | 3.0 ms | 2.7 ms | 0.90 |

A third of the time for reading a binary schema is its verification by the
`flatbuffers` crate.

Reading JSON needs more memory: `flatc` uses 151 MB for a file of 8 MB, and the
official compiler at most 28 MB. The speed of generated C++ code is the same,
since it uses the same headers.
