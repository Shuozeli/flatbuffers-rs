//! Compilation tests: verify that generated Rust code actually compiles.
//!
//! Unlike golden tests (which compare text), these tests generate Rust code
//! from schemas, write it to a temp file, and invoke `rustc` to check that
//! the output is syntactically and semantically valid.

use flatc_rs_compiler::{
    analyze, check_private_leak,
    codegen::{generate_rust, generate_rust_modules, CodeGenOptions, IdlOptions, ObjectNames},
    compile_inputs,
    parser::FbsParser,
    CompilerOptions,
};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::SystemTime;

/// Generate Rust code from a schema string, write it to a temp file, and
/// run `rustc --edition 2021 --crate-type lib` on it.
///
/// Returns the rustc stderr on failure; panics with diagnostics.
fn assert_compiles(schema_source: &str, opts: &CodeGenOptions, test_name: &str) {
    let parser = FbsParser::new(schema_source).with_file_name(format!("{test_name}.fbs"));
    let parse_output = parser.parse().unwrap_or_else(|e| {
        panic!("[{test_name}] parse failed: {e}");
    });
    let schema = analyze(parse_output).unwrap_or_else(|e| {
        panic!("[{test_name}] analyze failed: {e}");
    });
    let code = generate_rust(&schema, opts).unwrap_or_else(|e| {
        panic!("[{test_name}] codegen failed: {e}");
    });

    // Wrap generated code with the required preamble
    let full_source = format!(
        "#![allow(unused_imports, dead_code, non_camel_case_types, non_snake_case, non_upper_case_globals, clippy::all)]\n\
         extern crate flatbuffers;\n\
         {code}"
    );

    let dir = tempfile::tempdir().unwrap();
    let src_path = dir.path().join(format!("{test_name}.rs"));
    std::fs::write(&src_path, full_source.as_bytes()).unwrap();

    if let Err(stderr) = run_rustc(&src_path, dir.path(), test_name) {
        panic!(
            "[{test_name}] generated code failed to compile:\n\
             --- rustc stderr ---\n{stderr}\n\
             --- generated code (first 100 lines) ---\n{}",
            full_source.lines().take(100).collect::<Vec<_>>().join("\n")
        );
    }
}

/// Compile the library crate `src_path`; the error is what rustc prints.
fn run_rustc(src_path: &Path, out_dir: &Path, test_name: &str) -> Result<(), String> {
    // Find compiled dependency rlibs across both legacy `deps/` and newer
    // Cargo `build/<pkg>/<hash>/out/` layouts.
    let search_dirs = find_dep_search_dirs();
    assert!(
        !search_dirs.is_empty(),
        "[{test_name}] could not locate Cargo dependency directories from {:?}",
        std::env::current_exe()
    );

    let mut cmd = Command::new("rustc");
    cmd.arg("--edition=2021")
        .arg("--crate-type=lib")
        .arg("--crate-name")
        .arg(test_name)
        .arg("-o")
        .arg(out_dir.join("out.rlib"));

    for search_dir in search_dirs {
        cmd.arg("-L")
            .arg(format!("dependency={}", search_dir.display()));
    }
    // Add --extern for crates used by generated code to avoid ambiguity
    // when multiple versions exist in the target directory.
    let externs = find_externs(search_dirs).unwrap_or_else(|| {
        panic!("[{test_name}] no rlibs that work together exist in {search_dirs:?}")
    });
    for (crate_name, rlib) in externs {
        cmd.arg("--extern")
            .arg(format!("{crate_name}={}", rlib.display()));
    }

    cmd.arg(src_path);

    let output = cmd.output().unwrap_or_else(|e| {
        panic!("[{test_name}] failed to run rustc: {e}");
    });

    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).into_owned())
    }
}

/// Locate all directories containing compiled dependency artifacts for the
/// current test profile. Supports both legacy `target/<profile>/deps` and
/// newer Cargo `target/<profile>/build/<pkg>/<hash>/out` layouts.
fn find_dep_search_dirs() -> &'static [PathBuf] {
    static DIRS: OnceLock<Vec<PathBuf>> = OnceLock::new();
    DIRS.get_or_init(|| {
        let Ok(exe) = std::env::current_exe() else {
            return Vec::new();
        };
        let mut dirs = Vec::new();
        let mut cursor = exe.parent();
        for _ in 0..8 {
            let Some(dir) = cursor else {
                break;
            };
            if dir.ends_with("deps") && dir_has_compiled_crate(dir) {
                dirs.push(dir.to_path_buf());
                break;
            }
            let deps_dir = dir.join("deps");
            if deps_dir.is_dir() && dir_has_compiled_crate(&deps_dir) {
                dirs.push(deps_dir);
            }
            let build_dir = dir.join("build");
            if build_dir.is_dir() {
                collect_build_out_dirs(&build_dir, &mut dirs);
            }
            if !dirs.is_empty() {
                break;
            }
            cursor = dir.parent();
        }
        dirs.sort();
        dirs.dedup();
        dirs
    })
}

fn collect_build_out_dirs(build_dir: &Path, dirs: &mut Vec<PathBuf>) {
    let Ok(packages) = std::fs::read_dir(build_dir) else {
        return;
    };
    for pkg_entry in packages.flatten() {
        let pkg_path = pkg_entry.path();
        if !pkg_path.is_dir() {
            continue;
        }
        let Ok(hashes) = std::fs::read_dir(&pkg_path) else {
            continue;
        };
        for hash_entry in hashes.flatten() {
            let out_dir = hash_entry.path().join("out");
            if out_dir.is_dir() && dir_has_compiled_crate(&out_dir) {
                dirs.push(out_dir);
            }
        }
    }
}

fn dir_has_compiled_crate(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        name_str.ends_with(".rlib")
            || name_str.ends_with(".rmeta")
            || name_str.ends_with(".so")
            || name_str.ends_with(".dylib")
            || name_str.ends_with(".dll")
    })
}

/// The rlibs that generated code needs, as crate name and path. The target
/// directory can hold several builds of a crate, with other features or from
/// another toolchain, so pick the newest ones that work together.
fn find_externs(search_dirs: &[PathBuf]) -> Option<&'static [(&'static str, PathBuf)]> {
    static EXTERNS: OnceLock<Option<Vec<(&'static str, PathBuf)>>> = OnceLock::new();
    EXTERNS
        .get_or_init(|| {
            let compiler = rlibs_newest_first(search_dirs, "flatc_rs_compiler")
                .into_iter()
                .map(|rlib| ("flatc_rs_compiler", rlib))
                .find(|rlib| {
                    let source = "extern crate flatc_rs_compiler;";
                    compiles(search_dirs, source, std::slice::from_ref(rlib))
                })?;
            // The feature `serialize` of flatbuffers, with the same serde.
            let source = "pub fn check<T: serde::Serialize>(_: T) {}\n\
                          pub fn vector(v: flatbuffers::Vector<'_, u8>) { check(v) }";
            let serdes = rlibs_newest_first(search_dirs, "serde");
            for flatbuffers in rlibs_newest_first(search_dirs, "flatbuffers") {
                for serde in &serdes {
                    let pair = [
                        ("flatbuffers", flatbuffers.clone()),
                        ("serde", serde.clone()),
                    ];
                    if compiles(search_dirs, source, &pair) {
                        let [flatbuffers, serde] = pair;
                        return Some(vec![flatbuffers, compiler, serde]);
                    }
                }
            }
            None
        })
        .as_deref()
}

fn rlibs_newest_first(search_dirs: &[PathBuf], crate_name: &str) -> Vec<PathBuf> {
    let prefix = format!("lib{crate_name}-");
    let mut candidates: Vec<(PathBuf, SystemTime)> = Vec::new();
    for dir in search_dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if name_str.starts_with(&prefix) && name_str.ends_with(".rlib") {
                let Ok(mtime) = entry.metadata().and_then(|metadata| metadata.modified()) else {
                    continue;
                };
                candidates.push((entry.path(), mtime));
            }
        }
    }
    candidates.sort_by_key(|entry| std::cmp::Reverse(entry.1));
    candidates.into_iter().map(|(path, _)| path).collect()
}

fn compiles(search_dirs: &[PathBuf], source: &str, externs: &[(&str, PathBuf)]) -> bool {
    let Ok(probe_dir) = tempfile::tempdir() else {
        return false;
    };
    let path = probe_dir.path().join("probe.rs");
    if std::fs::write(&path, source).is_err() {
        return false;
    }
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let mut cmd = Command::new(rustc);
    cmd.arg("--edition=2021")
        .arg("--crate-type=lib")
        .arg("--emit=metadata")
        .arg("--out-dir")
        .arg(probe_dir.path());
    for dir in search_dirs {
        cmd.arg("-L").arg(format!("dependency={}", dir.display()));
    }
    for (crate_name, rlib) in externs {
        cmd.arg("--extern")
            .arg(format!("{crate_name}={}", rlib.display()));
    }
    cmd.arg(&path)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn default_opts() -> CodeGenOptions {
    CodeGenOptions {
        gen_name_constants: true,
        gen_object_api: true,
        gen_only_files: None,
        ..CodeGenOptions::default()
    }
}

fn serde_opts() -> CodeGenOptions {
    CodeGenOptions {
        gen_name_constants: true,
        gen_object_api: true,
        rust_serialize: true,
        gen_only_files: None,
        ..CodeGenOptions::default()
    }
}

fn pluggable_buffer_opts() -> CodeGenOptions {
    CodeGenOptions {
        gen_name_constants: true,
        gen_object_api: true,
        rust_pluggable_buffer: true,
        gen_only_files: None,
        ..CodeGenOptions::default()
    }
}

// ---------------------------------------------------------------------------
// Test cases: each schema exercises a different codegen feature
// ---------------------------------------------------------------------------

#[test]
fn compile_rust_pluggable_buffer_readers() {
    assert_compiles(
        r#"
namespace MyGame.Sample;

table Weapon {
  name: string;
  damage: short = 10;
}

table Monster {
  hp: short = 100;
  name: string (required);
  inventory: [ubyte];
  weapons: [Weapon];
}

root_type Monster;
file_identifier "MONS";
"#,
        &pluggable_buffer_opts(),
        "rust_pluggable_buffer_readers",
    );
}

/// Generate one file per type for schemas of `testdata/upstream`, and compile
/// the module.
fn assert_modules_compile(schemas: &[&str], opts: &IdlOptions, test_name: &str) {
    let upstream = Path::new(env!("CARGO_MANIFEST_DIR")).join("../testdata/upstream");
    let files: Vec<PathBuf> = schemas.iter().map(|name| upstream.join(name)).collect();
    let options = CompilerOptions {
        include_paths: vec![upstream.join("include_test")],
        ignore_root_type: false,
    };
    let results = compile_inputs(&files, &options).unwrap();
    let inputs: Vec<_> = results.iter().map(|input| (&input.schema, opts)).collect();
    let generated = generate_rust_modules(&inputs).unwrap();

    let dir = tempfile::tempdir().unwrap();
    for file in &generated {
        let path = dir.path().join("generated").join(&file.path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, &file.code).unwrap();
    }
    let root = dir.path().join("lib.rs");
    let preamble = "#![allow(warnings)]\nextern crate flatbuffers;\npub mod generated;\n";
    std::fs::write(&root, preamble).unwrap();
    if let Err(stderr) = run_rustc(&root, dir.path(), test_name) {
        panic!("[{test_name}] generated modules failed to compile:\n{stderr}");
    }
}

#[test]
fn a_module_tree_of_several_schemas_compiles() {
    let opts = IdlOptions {
        generate_object_based_api: true,
        generate_name_strings: true,
        object_prefix: "Owned".to_string(),
        object_suffix: String::new(),
        ..IdlOptions::default()
    };
    assert_modules_compile(
        &[
            "monster_test.fbs",
            "namespace_test/namespace_test2.fbs",
            "arrays_test.fbs",
        ],
        &opts,
        "module_tree",
    );
}

#[test]
fn compile_with_other_object_api_names() {
    let opts = CodeGenOptions {
        object_names: ObjectNames {
            prefix: "My".to_string(),
            suffix: "Data".to_string(),
        },
        ..default_opts()
    };
    let schema = r#"
namespace A;
struct S { x:int; }
struct Outer { inner:S; many:[S:2]; }
namespace B;
table T { a:int; }
union U { T }
table Root { s:A.S; o:A.Outer; t:T; ts:[T]; ss:[A.S]; u:U; }
root_type Root;
"#;
    assert_compiles(schema, &opts, "object_names");
}

#[test]
fn compile_table_with_scalars() {
    assert_compiles(
        r#"
table Monster {
  hp: short = 100;
  mana: short = 150;
  speed: float = 1.5;
  active: bool = true;
}
"#,
        &default_opts(),
        "table_scalars",
    );
}

#[test]
fn compile_table_with_strings_and_vectors() {
    assert_compiles(
        r#"
table Monster {
  name: string (required);
  inventory: [ubyte];
  tags: [string];
}
"#,
        &default_opts(),
        "table_strings_vectors",
    );
}

#[test]
fn compile_struct() {
    assert_compiles(
        r#"
struct Vec3 {
  x: float;
  y: float;
  z: float;
}

table Monster {
  pos: Vec3;
}
"#,
        &default_opts(),
        "struct",
    );
}

#[test]
fn compile_enum_and_union() {
    assert_compiles(
        r#"
enum Color : byte { Red = 0, Green, Blue }

table Sword { damage: int; }
table Shield { armor: int; }

union Equipment { Sword, Shield }

table Hero {
  color: Color = Green;
  equipped: Equipment;
}
"#,
        &default_opts(),
        "enum_union",
    );
}

#[test]
fn compile_union_with_struct_variant() {
    // Arrange
    let schema = r#"
struct Position {
  x: float;
  y: float;
}

table Weapon {
  damage: int;
}

union Equipment {
  Weapon,
  Position,
}

table Hero {
  equipped: Equipment;
}
"#;

    // Act / Assert
    assert_compiles(schema, &pluggable_buffer_opts(), "union_struct_variant");
}

#[test]
fn compile_bitflags() {
    assert_compiles(
        r#"
enum Flags : uint (bit_flags) {
  HasHP,
  HasMana,
  HasName,
}

table Monster {
  flags: Flags;
}
"#,
        &default_opts(),
        "bitflags",
    );
}

#[test]
fn compile_nested_namespace() {
    assert_compiles(
        r#"
namespace Game.Characters;

struct Vec2 { x: float; y: float; }

table Monster {
  pos: Vec2;
  hp: int;
}
"#,
        &default_opts(),
        "namespace",
    );
}

#[test]
fn compile_optional_scalars() {
    assert_compiles(
        r#"
table ScalarStuff {
  just_i8: int8;
  maybe_i8: int8 = null;
  default_i8: int8 = 42;
  just_f64: float64;
  maybe_f64: float64 = null;
  just_bool: bool;
  maybe_bool: bool = null;
}
"#,
        &default_opts(),
        "optional_scalars",
    );
}

#[test]
fn compile_keyword_escape() {
    assert_compiles(
        r#"
table Message {
  type: string;
  match: int;
  ref: float;
}
"#,
        &default_opts(),
        "keyword_escape",
    );
}

#[test]
fn compile_struct_array() {
    assert_compiles(
        r#"
struct Matrix {
  values: [float:9];
}

table Transform {
  m: Matrix;
}
"#,
        &default_opts(),
        "struct_array",
    );
}

#[test]
fn compile_serde_table() {
    assert_compiles(
        r#"
enum Color : byte { Red = 0, Green, Blue }

table Monster {
  name: string;
  hp: int = 100;
  color: Color = Blue;
  inventory: [ubyte];
}
"#,
        &serde_opts(),
        "serde_table",
    );
}

#[test]
fn compile_table_with_key() {
    assert_compiles(
        r#"
table Entry {
  name: string (key);
  value: int;
}
"#,
        &default_opts(),
        "table_key",
    );
}

#[test]
fn compile_nested_table() {
    assert_compiles(
        r#"
table Inner {
  x: int;
}

table Outer {
  inner: Inner;
  items: [Inner];
}
"#,
        &default_opts(),
        "nested_table",
    );
}

// ---------------------------------------------------------------------------
// --no-includes flag tests
// ---------------------------------------------------------------------------

/// Generate Rust code from a schema string, returning the generated source.
fn generate_code(schema_source: &str, opts: &CodeGenOptions) -> String {
    let parser = FbsParser::new(schema_source).with_file_name("test.fbs".to_string());
    let parse_output = parser.parse().unwrap();
    let schema = analyze(parse_output).unwrap();
    generate_rust(&schema, opts).unwrap()
}

#[test]
fn no_includes_omits_pluggable_runtime_parent_import() {
    let schema = r#"
namespace Game;
table Monster { hp: int; }
"#;
    let mut opts = default_opts();
    opts.rust_pluggable_buffer = true;

    // Pluggable readers import the generated runtime adapter from their parent.
    let code_with = generate_code(schema, &opts);
    assert!(
        code_with.contains("use super::*;"),
        "pluggable-buffer codegen should import its parent runtime adapter"
    );

    // With --no-includes the parent import is explicitly suppressed.
    opts.no_includes = true;
    let code_without = generate_code(schema, &opts);
    assert!(
        !code_without.contains("use super::*;"),
        "codegen with no_includes should omit 'use super::*;'"
    );
}

#[test]
fn no_includes_still_compiles() {
    assert_compiles(
        r#"
namespace Game;
table Monster { hp: int; name: string; }
"#,
        &CodeGenOptions {
            no_includes: true,
            ..default_opts()
        },
        "no_includes",
    );
}

// ---------------------------------------------------------------------------
// --no-leak-private-annotation flag tests
// ---------------------------------------------------------------------------

#[test]
fn private_annotation_generates_pub_crate() {
    let schema = r#"
table PublicTable { x: int; }
table PrivateTable (private) { y: int; }
"#;
    let mut opts = default_opts();
    opts.no_leak_private = true;
    let code = generate_code(schema, &opts);

    // PublicTable should use "pub"
    assert!(
        code.contains("pub struct PublicTable"),
        "PublicTable should be pub"
    );

    // PrivateTable should use "pub(crate)"
    assert!(
        code.contains("pub(crate) struct PrivateTable"),
        "PrivateTable should be pub(crate), got:\n{}",
        code.lines()
            .filter(|l| l.contains("PrivateTable"))
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn private_annotation_ignored_without_flag() {
    let schema = r#"
table PrivateTable (private) { y: int; }
"#;
    let opts = default_opts(); // no_leak_private = false (default)
    let code = generate_code(schema, &opts);

    // Without the flag, even (private)-annotated types should be "pub"
    assert!(
        code.contains("pub struct PrivateTable"),
        "without --no-leak-private-annotation, PrivateTable should still be pub"
    );
    assert!(
        !code.contains("pub(crate)"),
        "no pub(crate) without the flag"
    );
}

#[test]
fn private_annotation_compiles() {
    assert_compiles(
        r#"
table PublicTable { x: int; }
table PrivateTable (private) { y: int; }
"#,
        &CodeGenOptions {
            no_leak_private: true,
            ..default_opts()
        },
        "private_annotation",
    );
}

/// Analyze a schema and return the resolved schema for leak checking.
fn analyze_schema(src: &str) -> flatc_rs_compiler::schema::resolved::ResolvedSchema {
    let parser = FbsParser::new(src).with_file_name("test.fbs".to_string());
    let parse_output = parser.parse().unwrap();
    analyze(parse_output).unwrap()
}

#[test]
fn private_leak_public_table_exposes_private_table() {
    let schema = analyze_schema(
        r#"
table PrivateInner (private) { x: int; }
table PublicOuter { inner: PrivateInner; }
"#,
    );
    let err = check_private_leak(&schema).unwrap_err();
    assert!(
        err.to_string().contains("Leaking private implementation"),
        "expected leak error, got: {err}"
    );
}

#[test]
fn private_leak_public_table_exposes_private_enum() {
    let schema = analyze_schema(
        r#"
enum PrivateColor: byte (private) { Red, Green, Blue }
table PublicWidget { color: PrivateColor; }
"#,
    );
    let err = check_private_leak(&schema).unwrap_err();
    assert!(
        err.to_string().contains("Leaking private implementation"),
        "expected leak error, got: {err}"
    );
}

#[test]
fn private_leak_public_union_exposes_private_table() {
    let schema = analyze_schema(
        r#"
table PrivatePayload (private) { data: int; }
union PublicMsg { PrivatePayload }
table Root { msg: PublicMsg; }
"#,
    );
    let err = check_private_leak(&schema).unwrap_err();
    assert!(
        err.to_string().contains("Leaking private implementation"),
        "expected leak error, got: {err}"
    );
}

#[test]
fn private_leak_ok_both_private() {
    let schema = analyze_schema(
        r#"
table PrivateInner (private) { x: int; }
table PrivateOuter (private) { inner: PrivateInner; }
"#,
    );
    assert!(
        check_private_leak(&schema).is_ok(),
        "both private should not leak"
    );
}

#[test]
fn private_leak_ok_both_public() {
    let schema = analyze_schema(
        r#"
table Inner { x: int; }
table Outer { inner: Inner; }
"#,
    );
    assert!(
        check_private_leak(&schema).is_ok(),
        "both public should not leak"
    );
}

#[test]
fn private_leak_ok_private_references_public() {
    let schema = analyze_schema(
        r#"
table PublicInner { x: int; }
table PrivateOuter (private) { inner: PublicInner; }
"#,
    );
    assert!(
        check_private_leak(&schema).is_ok(),
        "private type referencing public type is fine"
    );
}
