<!-- agent-updated: 2026-12-26T00:39:34Z -->
# Releasing

Two crates are published on crates.io, with the same version:

| Crate | Folder | Content |
|---|---|---|
| `flatc-rs-compiler` | `compiler/` | The library |
| `flatc-rs` | `cli/` | The program `flatc` |

All other crates have `publish = false`.

1. Set the new version in `Cargo.toml`, twice: in `[workspace.package]` and for
   `flatc-rs-compiler` in `[workspace.dependencies]`.
2. Check both packages. CI does this for every change too:

   ```bash
   cargo publish --locked -p flatc-rs-compiler -p flatc-rs --dry-run
   ```

3. Log in with `cargo login`, then publish. Cargo publishes the library first:

   ```bash
   cargo publish --locked -p flatc-rs-compiler -p flatc-rs
   ```

A published version cannot be replaced, only yanked.

`compiler/LICENSE` and `cli/LICENSE` are copies of `LICENSE`, because a package
can only contain files of its own folder and symbolic links do not work
everywhere. CI checks that they are the same.

The WASM crate is delivered as a generated JavaScript/WASM package. See
[`wasm-api/README.md`](../wasm-api/README.md).
