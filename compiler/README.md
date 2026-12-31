<!-- agent-updated: 2026-12-30T09:12:44Z -->
# flatc-rs-compiler

The FlatBuffers schema compiler as a library, in pure Rust. The command line
program is in the crate [`flatc-rs`](https://crates.io/crates/flatc-rs).

## Generate Rust code from a build script

```toml
[dependencies]
flatbuffers = "26.12.11"

[build-dependencies]
flatc-rs-compiler = "0.3"
```

```rust,no_run
// build.rs
fn main() -> Result<(), Box<dyn std::error::Error>> {
    flatc_rs_compiler::build::Builder::new()
        .schema("schemas/game.fbs")
        .include_dir("schemas")
        .gen_all()
        .compile()?;
    Ok(())
}
```

```rust,ignore
// src/lib.rs
include!(concat!(env!("OUT_DIR"), "/game_generated.rs"));
```

All options are in the
[guide](https://github.com/Shuozeli/flatbuffers-rs/blob/main/docs/cargo-build-integration.md).

## Use the compiler

```rust
use flatc_rs_compiler::codegen::{generate_rust, CodeGenOptions};
use flatc_rs_compiler::compile_single;

let result = compile_single("table Monster { hp:int; } root_type Monster;").unwrap();
let code = generate_rust(&result.schema, &CodeGenOptions::default()).unwrap();
assert!(code.contains("pub struct Monster"));
```

## Features

Both are on by default.

| Feature | Content |
|---|---|
| `compiler` | Everything but the module `runtime` |
| `runtime` | The module `runtime`, for code generated with `--rust-pluggable-buffer` |

A program that contains such code does not need the compiler:

```toml
[dependencies]
flatbuffers = "26.12.11"
flatc-rs-compiler = { version = "0.3", default-features = false, features = ["runtime"] }
```

## Upgrading from 0.2

Schemas are now read exactly as the official `flatc` reads them. Some that 0.2
accepted are errors:

- An attribute that is neither built in nor declared with `attribute "name";`,
  and an attribute whose value is a float or a name without quotes.
- `= E.A` as a default. Write `= A` for a field of the type `E`, and `= "E.A"` for
  an integer.
- A documentation comment behind a declaration on the same line, an empty file,
  and the escapes `\101` and `\U0001F600` in strings.
- `force_align` below the alignment that a struct has anyway, or above 32.
- An explicit field `x_type` next to a union field `x`.

A name that is declared more than once in nested namespaces can mean another type
than before, namely the one upstream takes. An absolute path in an `include` is
searched like upstream does: only `-I .` or a bare file name in the current
directory finds it. The warning about names of fields follows upstream, too.

In the API:

- `AnalyzeError` replaces most schema-error variants with `Invalid { message, span }`,
  using the words of upstream (keeping `CircularStruct`,
  `StructDepthLimitExceeded`, `InvalidTypeIndex`, `PrivateLeak`,
  `SchemaSizeLimitExceeded` and `InternalError`). `ParseError` has fewer variants.
- The public modules `type_index` and `parser::tokenizer` were removed.
- `ParserState` removed `root_type_name`, `root_type_namespace`, `root_type_span`,
  `file_ident_span` and `declared_attributes`, and added `declarations` and
  `json_start`. New public types: `parser::{Declaration, RootType}` and
  `schema::{DefaultKind, DefaultValue}`.
- New public fields were added to `CompilerOptions` (`ignore_root_type`),
  `InputCompilationResult` (`json`), `ResolvedField` (`nested_table`),
  `schema::Field` (`unresolved_default`, `nested_table`), and
  `schema::EnumVal` (`unresolved_value`).
- `flatc` reads JSON by the rules of upstream: no `null` for a scalar, no `1.0`
  for an integer. `parse_json_text` and `json_to_binary` still accept these.
- JSON text has a line break inside of empty objects and vectors, as upstream
  writes it, so `JsonLayout` has no `break_empty` any more.

## Upgrading from 0.1

The Rust and TypeScript code is now the same as that of the official `flatc`, so
it differs from what 0.1 wrote:

- Rust: a field with the name of a type or a keyword gets the suffix `_`, such as
  `i8_`. Deprecated fields have no accessors. Structs cannot be union members,
  except with `rust_pluggable_buffer()`, which can no longer be combined with a
  module root file.
- Rust with serde: readers implement `Serialize` and enums also `Deserialize`,
  but the types of the Object API have neither.
- Rust: the code can have warnings, such as unused arguments. Put it in a module
  with `#[allow(warnings)]` if you deny them.
- TypeScript: mutators are called `mutate_hp`, not `mutateHp`. Elements of the
  type `NONE` in a vector of unions are left out by `unpack`.
- `generate_typescript` returns one file per type. `--ts-flat-files` and
  `--ts-entry-points` are deprecated names of `--gen-all`.
