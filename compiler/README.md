<!-- agent-updated: 2026-12-30T05:40:00Z -->
# flatc-rs-compiler

The FlatBuffers schema compiler as a library, in pure Rust. The command line
program is in the crate [`flatc-rs`](https://crates.io/crates/flatc-rs).

## Generate Rust code from a build script

```toml
[dependencies]
flatbuffers = "26.12.11"

[build-dependencies]
flatc-rs-compiler = "0.2"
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
flatc-rs-compiler = { version = "0.2", default-features = false, features = ["runtime"] }
```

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
