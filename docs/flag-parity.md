<!-- agent-updated: 2026-12-23T23:30:00Z -->
# CLI Flag Parity: C++ flatc vs Rust flatc

The Rust `flatc` accepts every flag of the official `flatc` 26.12.11. This page
lists them, and what is different. What the languages support is in
[languages.md](languages.md).

A flag that belongs to a language does nothing without that language, as in the
official compiler.

## Languages and Formats

| Flag | Output |
|------|--------|
| `-c, --cpp` | C++ |
| `-n, --csharp` | C# |
| `-d, --dart` | Dart |
| `-g, --go` | Go |
| `-j, --java` | Java |
| `--jsonschema` | JSON Schema |
| `--kotlin`, `--kotlin-kmp` | Kotlin for the JVM, Kotlin Multiplatform |
| `--lobster` | Lobster |
| `-l, --lua` | Lua |
| `--nim` | Nim |
| `--php` | PHP |
| `-p, --python` | Python |
| `-r, --rust` | Rust |
| `--swift` | Swift |
| `-T, --ts` | TypeScript, one ES module per type; `--ts-flat-files` writes one file |
| `-b, --binary` | FlatBuffers binaries, from JSON files after the schema or after `--` |
| `-b --schema` | Binary schemas (`.bfbs`). `-b` without JSON files writes them too, and so does `--schema` without a language |
| `-t, --json` | JSON, from binaries after `--` |
| `--proto` | `.fbs`, from `.proto` |
| `--flexbuffers` | With `-b` or `-t`: JSON to FlexBuffer and back, without a schema |
| `--annotate` | Annotated binary (`.afb`) |

Only here:

| Flag | Effect |
|------|--------|
| `--nodejs` | The same as `--ts` |
| `--python-models` | Python dataclasses without a runtime, reader or builder. This was `--python` before the official generator was ported |
| `--rust-pluggable-buffer` | Rust readers over a `FlatBufferRead` abstraction |
| `--dump-schema` | The resolved schema as JSON |

## General

| Flag | Notes |
|------|-------|
| `-o PATH`, `-I PATH` | |
| `-M` | Prints Makefile rules. Works for every language; upstream only for some. The targets are the files that are really written, which upstream gets wrong for TypeScript |
| `--root-type T` | For JSON conversion. An unknown type is an error |
| `--gen-all` | Also generate the types of included files |
| `--no-includes`, `--gen-includes` | The second is deprecated and the default |
| `--filename-suffix`, `--filename-ext` | |
| `--file-names-only` | |
| `--no-warnings`, `--warnings-as-errors` | |
| `--require-explicit-ids` | |
| `--no-leak-private-annotation` | |
| `--version`, `-h, --help` | |

A `.bfbs` file can be used in place of a schema, also with `--conform`.

## Code Generation

| Flag | Languages |
|------|-----------|
| `--gen-object-api` | C++, C#, Dart, Go, Java, Python, Rust, Swift, TypeScript. A warning for Kotlin, which has none |
| `--object-prefix`, `--object-suffix` | Those with an object API |
| `--gen-mutable` | C++, C#, Java, Kotlin, Swift, TypeScript |
| `--gen-onefile` | C#, Go, Java, Kotlin, Python |
| `--gen-compare` | C++, Python |
| `--gen-name-strings` | C++, Rust |
| `--gen-nullable` | C++, Java |
| `--gen-json-emit` | Swift |
| `--reflect-names` | C++, Kotlin |
| `--include-prefix` | C++, Python |
| `--keep-prefix` | C++, `--proto` |
| C++: `--gen-absl-hash`, `--cpp-*`, `--no-cpp-direct-copy`, `--no-prefix`, `--scoped-enums`, `--no-emit-min-max-enum-values`, `--no-union-value-namespacing`, `--force-empty`, `--force-empty-vectors`, `--reflect-types`, `--bfbs-gen-embed` | C++ |
| `--cs-global-alias`, `--cs-gen-json-serializer` | C# |
| `--go-namespace`, `--go-import`, `--go-module-name` | Go |
| `--gen-generated`, `--java-package-prefix`, `--java-checkerframework`, `--java-primitive-has-method` | Java |
| `--gen-jvmstatic` | Kotlin, Kotlin Multiplatform |
| `--python-typing`, `--python-version`, `--python-no-type-prefix-suffix`, `--python-decode-obj-api-strings`, `--python-gen-numpy` | Python |
| `--rust-serialize`, `--rust-module-root-file` | Rust |
| `--swift-implementation-only` | Swift |
| `--ts-flat-files`, `--ts-no-import-ext`, `--ts-omit-entrypoint`, `--ts-undefined-for-optionals`, `--ts-entry-points` | TypeScript. The last is deprecated, use `--gen-all` |

## gRPC

| Flag | Languages |
|------|-----------|
| `--grpc` | C++, Go, Java, Python, Swift, TypeScript. Others print a warning, like upstream |
| `--grpc-filename-suffix` | C++, Python |
| `--grpc-use-system-headers`, `--grpc-search-path`, `--grpc-additional-header`, `--grpc-callback-api` | C++ |
| `--grpc-python-typed-handlers` | Python |

The TypeScript service code calls `serialize()` on messages. Our TypeScript
output always has it, upstream's only for schemas with a service.

Upstream has no gRPC for Rust. pure-grpc-rs's `grpc-build` generates codecs and
server and client stubs, and calls this crate for the message types.

## JSON and Binaries

| Flag | Notes |
|------|-------|
| `--strict-json` | Without it, unquoted names and trailing commas are accepted |
| `--defaults-json`, `--force-defaults` | |
| `--unknown-json` | Skip fields that are not in the schema |
| `--natural-utf8` | Write characters that are not ASCII as they are, not as `\uXXXX` |
| `--allow-non-utf8` | Such bytes are written as `\xNN` |
| `--json-nested-bytes` | Accept an array of bytes for a `nested_flatbuffer` field |
| `--raw-binary` | Don't check the file identifier |
| `--size-prefixed` | |
| `--annotate-sparse-vectors` | |

- A binary made from JSON has the same bytes as upstream's.
- Empty objects and vectors are printed as `{}` and `[]`; upstream breaks the
  line inside.
- Vectors are sorted by struct and array keys as well. Upstream leaves them in an
  order in which lookups fail.
- `--flexbuffers` needs exactly one of `-b` and `-t`; upstream accepts both.

## Binary Schemas

| Flag | Notes |
|------|-------|
| `--bfbs-filenames PATH` | The project root. Without it, the directory of the first schema on the command line |
| `--bfbs-absolute-paths` | |
| `--bfbs-comments`, `--bfbs-builtins` | Comments and the built-in attributes are left out by default |
| `--conform FILE`, `--conform-includes PATH` | Without the second, `-I` paths are used |

The files have the same bytes as upstream's, with one exception: a union that
declares the type `ubyte` is stored like one without a declared type.

## Proto Conversion

| Flag | Notes |
|------|-------|
| `--proto` | Together with a language or another output it is an error: what upstream generates then does not match the `.fbs` file. Compile that file in a second step |
| `--oneof-union` | Convert a `oneof` to a union instead of a table |
| `--keep-proto-id`, `--proto-id-gap` | |
| `--proto-namespace-suffix` | |

Imports are found next to the importing file or with `-I`. They become `include`
statements, unless `--gen-all` or `--no-includes` puts their types into the same
file.
