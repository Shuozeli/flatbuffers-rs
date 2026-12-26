//! Generates Rust from the upstream schemas with this repository's compiler.

use std::path::{Path, PathBuf};

use flatc_rs_compiler::build::{Builder, Error};

fn main() -> Result<(), Error> {
    let manifest_dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let schemas = manifest_dir.join("../testdata/upstream");
    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());

    let builder = |out: &Path| {
        Builder::new()
            .include_dir(&schemas)
            .include_dir(schemas.join("include_test"))
            .out_dir(out)
            .gen_all()
            .gen_name_strings()
            .gen_object_api()
    };
    builder(&out_dir)
        .schemas(
            [
                "monster_test.fbs",
                "include_test/include_test1.fbs",
                "include_test/sub/include_test2.fbs",
                "optional_scalars.fbs",
                "arrays_test.fbs",
                "keyword_test.fbs",
                "rust_namer_test.fbs",
                "more_defaults.fbs",
                "namespace_test/namespace_test2.fbs",
                "alignment_test.fbs",
                "monster_extra.fbs",
                "evolution_test/evolution_v1.fbs",
                "evolution_test/evolution_v2.fbs",
            ]
            .map(|name| schemas.join(name)),
        )
        .compile()?;
    builder(&out_dir.join("serialize"))
        .schema(schemas.join("monster_test.fbs"))
        .rust_serialize()
        .compile()?;
    Ok(())
}
