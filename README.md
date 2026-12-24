<!-- agent-updated: 2026-12-24T12:00:00Z -->
# flatbuffers-rs

A pure Rust implementation of the [FlatBuffers](https://flatbuffers.dev/) compiler (`flatc`).
Drop-in replacement: same `.fbs` input, same generated code output, same binary wire format.

[![Live Visualizer](https://img.shields.io/badge/Visualizer-fbsviewer.shuozeli.com-blue?style=flat-square)](https://fbsviewer.shuozeli.com/)

## Features

- Full `.fbs` schema parsing via hand-written recursive-descent parser
- 8-step semantic analysis (type resolution, field layout, validation)
- Rust code generation (readers, builders, Object API with pack/unpack)
- Opt-in Rust pluggable buffer readers (`--rust-pluggable-buffer`)
- TypeScript/Node.js code generation (readers, builders, Object API)
- C++, C#, Dart, Go, Java, Kotlin (JVM and Multiplatform), Lobster, Lua, Nim, PHP, Python and Swift code generation for the official runtimes, and JSON Schema; see [docs/languages.md](docs/languages.md)
- gRPC service code (`--grpc`) for C++, Go, Java, Python, Swift and TypeScript
- `.proto` import (`--proto`) and FlexBuffers (`--flexbuffers`)
- Serde Serialize/Deserialize support (`--rust-serialize`)
- Binary schema (.bfbs) output and JSON/binary conversion
- Schema backwards-compatibility checking (`--conform`)
- Binary annotation (`--annotate`) for debugging FlatBuffer data
- Binary-compatible output, checked against C++ `flatc`; see [How correctness is verified](#how-correctness-is-verified)
- No git dependencies: the workspace builds from crates.io alone (gRPC stubs for Rust come from [pure-grpc-rs](https://github.com/Shuozeli/pure-grpc-rs)'s `grpc-build`)
- WASM compilation support for browser-based use
- Default and all-feature release-mode test gates, including generated-code and C++ cross-compatibility coverage

## Quick Start

```bash
# Build compiler libraries
cargo build --release --workspace

# Build or install the CLI (CLI dependencies are opt-in)
cargo build --release -p flatc-rs-compiler --features cli --bin flatc
cargo install --path compiler --features cli --bin flatc

# Generate Rust code
cargo run --release -p flatc-rs-compiler --features cli -- --rust -o out/ schema.fbs

# Generate Rust with Object API
cargo run --release -p flatc-rs-compiler --features cli -- --rust --gen-object-api -o out/ schema.fbs

# Generate Rust readers over a pluggable byte-buffer abstraction
cargo run --release -p flatc-rs-compiler --features cli -- \
  --rust --rust-pluggable-buffer -o out/ schema.fbs

# Generate TypeScript
cargo run --release -p flatc-rs-compiler --features cli -- --ts -o out/ schema.fbs

# Generate TypeScript for Node.js projects
cargo run --release -p flatc-rs-compiler --features cli -- --nodejs -o out/ schema.fbs

# Generate Swift, Java or Kotlin
cargo run --release -p flatc-rs-compiler --features cli -- --swift -o out/ schema.fbs
cargo run --release -p flatc-rs-compiler --features cli -- --java -o out/ schema.fbs
cargo run --release -p flatc-rs-compiler --features cli -- --kotlin -o out/ schema.fbs

# Any other language, for example C++ and Go with gRPC services
cargo run --release -p flatc-rs-compiler --features cli -- --cpp --go --grpc -o out/ schema.fbs

# Generate multiple language outputs in one invocation
cargo run --release -p flatc-rs-compiler --features cli -- \
  --rust --ts --python -o out/ schema.fbs
```

## Cargo Build Scripts

Use `flatc-rs-build` when generated Rust should be produced automatically by
Cargo. The helper discovers all transitive `.fbs` includes, emits precise
`cargo::rerun-if-changed` directives, generates into `OUT_DIR`, and does not
rewrite an output whose contents are unchanged.

```toml
[build-dependencies]
flatc-rs-build = { git = "https://github.com/Shuozeli/flatbuffers-rs.git", rev = "<reviewed-revision>" }
```

```rust
// build.rs
fn main() -> Result<(), Box<dyn std::error::Error>> {
    flatc_rs_build::Builder::new()
        .schema("schemas/game.fbs")
        .include_dir("schemas")
        .gen_all()
        .compile()?;
    Ok(())
}
```

```rust
// src/lib.rs
include!(concat!(env!("OUT_DIR"), "/game_generated.rs"));
```

With unchanged schemas, Cargo skips the build script and `flatc-rs` entirely.
Each direct schema produces `{schema_stem}_generated.rs`; duplicate output
names are rejected instead of being overwritten. Use `gen_all()` for one
self-contained output that includes declarations from transitive schemas, or
register those schemas as direct inputs when they should be separate generated
modules. See [Cargo build integration](docs/cargo-build-integration.md) for the
complete option and incremental-rebuild contract.

## Language Codegen Usage

`flatc-rs` can generate several language targets from the same resolved `.fbs` schema.

| Flag | Output | Runtime dependency | Notes |
|------|--------|--------------------|-------|
| `--rust` / `-r` | `schema_generated.rs` | `flatbuffers` crate | Full FlatBuffers readers, builders, verification, optional Object API, and opt-in pluggable buffer readers with `--rust-pluggable-buffer` |
| `--ts` / `-T` | `schema.ts` + one module per type (`ns/type-name.ts`, namespace barrels) | `flatbuffers` npm package | TypeScript readers, builders, Object API, namespaces, unions, vectors, and mutate methods with `--gen-mutable`; tree-shakeable upstream layout. `--ts-flat-files` writes the single `schema_generated.ts` of `export namespace` blocks instead |
| `--nodejs` | same as `--ts` | `flatbuffers` npm package | Alias for `--ts`; useful when build scripts name the Node.js target explicitly |
| `--swift` | `schema_generated.swift` | `FlatBuffers` Swift package | Readers, builders, verification, mutators with `--gen-mutable`, object API with `--gen-object-api`, JSON encoding with `--gen-json-emit` |
| `--java` / `-j` | one file per type, `My/Namespace/Type.java` | `flatbuffers-java` | Readers, builders, and mutators with `--gen-mutable` |
| `--kotlin` | one file per type, `My/Namespace/Type.kt` | `flatbuffers-java` | Same as Java, for Kotlin on the JVM |
| `--cpp`, `--csharp`, `--dart`, `--go`, `--kotlin-kmp`, `--lobster`, `--lua`, `--nim`, `--php`, `--python` | the same files as the official `flatc` | the official runtime of the language | See [docs/languages.md](docs/languages.md) for support and what was tested |
| `--jsonschema` | `schema.schema.json` | none | JSON Schema |
| `--python-models` | `schema_generated.py` | Python standard library | Python `dataclass(slots=True)` models and `IntEnum` enums, without a reader or a builder |

See [docs/swift-java-kotlin.md](docs/swift-java-kotlin.md) for what the Swift, Java and Kotlin backends do not support and how they differ from upstream.

Rust generated code is slice-backed by default for compatibility with upstream `flatbuffers` APIs. Add `--rust-pluggable-buffer` to generate readers over the `flatc-rs-runtime::FlatBufferRead` abstraction, including `root_as_<name>_in(&buffer)` helpers for custom byte providers such as mmap or arena-backed buffers that expose one stable immutable byte sequence through `all_bytes()` and `range()`. Builders still use the upstream `flatbuffers::Allocator` path.

Generated Rust tables use the upstream-style associated constructor
`Type::create(&mut builder, &TypeArgs { ... })`; the former standalone
camel-case `createType(...)` helper is not emitted. Deprecated fields retain
their reader accessors for old-data compatibility, but builders, Args, Object
API, `Debug`, and serde traversal omit them. Together, these rules make
deprecated fields read-only and keep normal public-module consumers
warning-clean without suppressing Rust lints. The coordinated SchemaHub
integration passes its 591-test release workspace with generated-code crates
using `#![deny(warnings)]`, plus all seven real-world usage codelabs.
Union accessors for struct variants also compile without importing
`flatbuffers::Follow`: generated code uses the fully qualified trait and the
public `Table::buf()`/`Table::loc()` API.

The `flatc` binary is gated by the `cli` Cargo feature so compiler-library and
WASM consumers do not compile command-line dependencies. Build or install the
binary with `--features cli`. With `--grpc` it also writes service code for
C++, Go, Java, Python, Swift and TypeScript. For Rust, gRPC codecs and
server/client stubs are generated by pure-grpc-rs's `grpc-build`, which calls
this crate for the message types.

Output names follow C++ `flatc` conventions: `{input_stem}{suffix}.{ext}`. The default suffix is `_generated`; override it with `--filename-suffix`, and override the extension with `--filename-ext`.

## CLI Flags

| Flag | Description |
|------|-------------|
| `--rust` / `-r` | Generate Rust code |
| `--ts` / `-T` | Generate TypeScript code |
| `--nodejs` | Generate TypeScript code for Node.js projects (alias for `--ts`) |
| `--ts-flat-files` | TypeScript: one `schema_generated.ts` file of nested namespaces instead of one ES module per type |
| `--swift` | Generate Swift code |
| `--java` / `-j` | Generate Java code |
| `--kotlin` | Generate Kotlin code |
| `--cpp`, `--csharp`, `--dart`, `--go`, `--jsonschema`, `--kotlin-kmp`, `--lobster`, `--lua`, `--nim`, `--php`, `--python` | Generate the other languages |
| `--python-models` | Generate Python dataclasses without a runtime |
| `--grpc` | Also generate gRPC service code |
| `--proto` | Convert `.proto` to `.fbs` |
| `--flexbuffers` | With `-b` or `-t`: convert JSON to a FlexBuffer and back |
| `-M` | Print Makefile rules instead of writing files |
| `-o <dir>` | Output directory (default: cwd) |
| `-I <dir>` | Include search path |
| `--gen-object-api` | Generate Object API (pack/unpack) |
| `--gen-name-strings` | Generate type name constants |
| `--gen-all` | Generate code for all included schemas |
| `--gen-mutable` | Generate mutators (C++, C#, Java, Kotlin, Swift, TypeScript) |
| `--rust-serialize` | Add serde Serialize/Deserialize derives |
| `--rust-pluggable-buffer` | Generate Rust readers over a replaceable `FlatBufferRead` byte-buffer abstraction |
| `--rust-module-root-file` | Generate one file per type and a `mod.rs` that contains them |
| `--no-includes` | Don't generate include statements |
| `--no-leak-private-annotation` | Enforce `pub(crate)` for private types |
| `--filename-suffix <s>` | Output filename suffix (default: `_generated`) |
| `--filename-ext <ext>` | Output file extension |
| `--file-names-only` | Print output filenames without writing |
| `--root-type <name>` | Override root type |
| `--require-explicit-ids` | Require `id:` on all table fields |
| `-b` | Convert JSON files to binaries |
| `-b --schema` | Generate binary schema (.bfbs) output |
| `-t` / `--json` | Convert FlatBuffer binary to JSON |
| `--conform <file>` | Check backwards compatibility against a base schema |
| `--annotate` | Annotate a binary with schema field names |
| `--dump-schema` | Dump compiled schema as JSON |
| `--no-warnings` | Suppress warnings |
| `--warnings-as-errors` | Treat warnings as errors |

All flags of the official `flatc` are accepted. For the full list and what is different, see [docs/flag-parity.md](docs/flag-parity.md).

## Architecture

```
schema/        Schema type definitions (mirrors reflection.fbs)
parser/        .fbs -> unresolved Schema (hand-written recursive descent)
codegen/       Code generation logic; `src/flatc/` has the ports of the official generators
compiler/      Analyzer, include resolver, JSON/BFBS tools, CLI binary
annotator/     Binary annotation engine (.afb output)
fbs-gen/       Random schema generator for fuzz testing
data-gen/      Random JSON data generator for testing
test-utils/    Shared golden test framework
wasm-api/      WASM bindings for browser-based compilation
cpp-api/       The official C++ library API (Parser, GenText, reflection) in Rust (see docs/cpp-api.md)
grammar/       Tree-sitter grammar for .fbs IDL (editor integration only)
testdata/      Test schemas and expected outputs
upstream-tests/  Tests of google/flatbuffers (see docs/upstream-tests.md)
```

Dependency chain: `schema -> parser -> compiler`, `schema -> codegen -> compiler`, `schema -> annotator -> compiler`.

## Visualizer

An interactive binary visualizer built on this compiler is available at
[Shuozeli/fbsviewer-lib](https://github.com/Shuozeli/fbsviewer-lib).

**Try it now: [fbsviewer.shuozeli.com](https://fbsviewer.shuozeli.com/)**

## How correctness is verified

The reference is the official FlatBuffers, v26.12.11: its compiler, its runtimes
and its own tests. "It compiles" is not enough; the output must match, and the
bytes must be readable by both sides.

| Check | What it shows | In CI |
|---|---|---|
| Recorded output of the official `flatc` | Generated files are the same, byte for byte, except for documented differences. For Rust this is one schema, compared without white space | yes |
| All of upstream's test schemas, with several sets of flags, through both compilers | The same, for all languages but Rust and TypeScript, whose output is our own | no |
| Rust data exchange | Code from the official compiler reads what our code writes, and the other way round, field by field | yes |
| Swift, Java and Kotlin data exchange | Each language and Rust write the same messages and read each other's; Rust also verifies every buffer | no |
| Upstream's own tests for Rust, the parser, JSON, `.proto`, FlexBuffers, annotated binaries and TypeScript | Behavior is what upstream expects, also for errors | yes |
| Upstream's own tests for C++, Go, Java, Kotlin, Python and Swift | Code from this compiler works with the official runtimes | no |
| Upstream's C++ tests with [our library](docs/cpp-api.md) in place of the official one | `Parser`, `GenText` and reflection can replace upstream's | no |
| Random schemas and random data | 500 random schemas go through the Rust and TypeScript generators without an error; random data survives a round trip through generated Rust code | yes |
| Snapshots | Changes of the output are noticed and reviewed | yes |

The checks that are not in CI need the official source or real toolchains. They
are ignored by default, fail if a tool is missing, and are run by hand; the last
runs were on Linux (arm64). These were also done by hand and have no test in this
repository:

- upstream's tests for C#, Dart, Lobster, Lua, Nim, PHP and gRPC;
- upstream's libFuzzer targets and AddressSanitizer runs of the C++ library;
- 11,882 different schemas from 1,130 public GitHub repositories, through both
  compilers. Of the 9,978 that both accept, 9,966 give the same `.bfbs`, byte for
  byte. The other 12 are [deliberate differences](docs/upstream-tests.md#deliberate-differences).
  No schema is accepted only by the official compiler. The Rust and TypeScript code was not compiled.

What is not covered: big-endian machines, Kotlin Multiplatform on anything but
the JVM, and the checks done by hand on anything but Linux (arm64).

Details: [upstream tests and deliberate differences](docs/upstream-tests.md),
[what was tested for each language](docs/languages.md#what-has-been-tested),
[how to run the toolchain tests](docs/swift-java-kotlin.md#tests) and
[the C++ library](docs/cpp-api.md#tests).

## Testing

The workspace commits `Cargo.lock` because it ships the `flatc` binary. CI uses
that lock for both default and all-feature release suites, plus strict default
and all-feature production-target Clippy contracts. The CLI and code-generation
crates are currently installed from source because their pinned infrastructure
dependencies are not published on crates.io. See
[docs/releasing.md](docs/releasing.md) for the public crate boundary and
reproducible install/package commands.

```bash
# Run compiler-core tests without CLI dependencies
CARGO_INCREMENTAL=0 cargo test --release --workspace --locked

# Run the complete suite, including CLI and optional backends
CARGO_INCREMENTAL=0 cargo test --release --workspace --all-features --locked

# Regenerate golden files after intentional output changes
UPDATE_GOLDEN=1 CARGO_INCREMENTAL=0 cargo test --release --workspace --locked
```

## License

Apache-2.0
