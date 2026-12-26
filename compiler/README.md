<!-- agent-updated: 2026-12-26T00:39:34Z -->
# flatc-rs-compiler

The FlatBuffers schema compiler as a library, in pure Rust. The command line
program is in the crate [`flatc-rs`](https://crates.io/crates/flatc-rs).

## Generate Rust code from a build script

```toml
[dependencies]
flatbuffers = "26.12.11"

[build-dependencies]
flatc-rs-compiler = "0.1"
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
flatc-rs-compiler = { version = "0.1", default-features = false, features = ["runtime"] }
```
