<!-- agent-updated: 2026-12-26T00:39:34Z -->
# flatc-rs

The FlatBuffers schema compiler `flatc` in pure Rust. It takes the same schemas
and flags as the official compiler and writes the same files, except for Rust
and TypeScript, whose code is our own, and a few
[documented differences](https://github.com/Shuozeli/flatbuffers-rs/blob/main/docs/upstream-tests.md#deliberate-differences).

```bash
cargo install flatc-rs
```

This installs a program with the name `flatc`.

```bash
flatc --rust -o out/ schema.fbs
flatc --cpp --go --grpc -o out/ schema.fbs
flatc -b schema.fbs data.json     # JSON to binary
flatc --conform old.fbs new.fbs   # check compatibility
```

To generate Rust code from a build script, use the library
[`flatc-rs-compiler`](https://crates.io/crates/flatc-rs-compiler).

More: [supported languages](https://github.com/Shuozeli/flatbuffers-rs/blob/main/docs/languages.md)
and [flags](https://github.com/Shuozeli/flatbuffers-rs/blob/main/docs/flag-parity.md).
