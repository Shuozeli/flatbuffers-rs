//! Options of the command line that change file names, imports and warnings.

use std::path::Path;
use std::process::{Command, Output};

use tempfile::TempDir;

const SCHEMA: &str = "\
namespace A.B;
table Item { id_number:int; }
table Root { item:Item; items:[Item]; }
root_type Root;
";

fn run(source: &str, args: &[&str]) -> (Output, TempDir) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("input.fbs"), source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_flatc"))
        .current_dir(dir.path())
        .args(["-o", "out"])
        .args(args)
        .arg("input.fbs")
        .output()
        .unwrap();
    (output, dir)
}

fn read(dir: &TempDir, path: &str) -> String {
    let path = dir.path().join("out").join(path);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path:?}: {error}"))
}

fn exists(dir: &TempDir, path: &str) -> bool {
    Path::new(dir.path()).join("out").join(path).exists()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn ts_no_import_ext_leaves_out_the_extension() {
    // Act
    let (output, dir) = run(SCHEMA, &["--ts", "--ts-no-import-ext"]);

    // Assert
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(read(&dir, "a/b/root.ts").contains("from './item';"));
    assert!(read(&dir, "a/b.ts").contains("from './b/root';"));
}

#[test]
fn ts_omit_entrypoint_writes_only_types() {
    // Act
    let (output, dir) = run(SCHEMA, &["--ts", "--ts-omit-entrypoint"]);

    // Assert
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(exists(&dir, "a/b/root.ts"));
    for barrel in ["input.ts", "a.ts", "a/b.ts"] {
        assert!(!exists(&dir, barrel), "{barrel}");
    }
}

#[test]
fn ts_flat_files_is_a_deprecated_name_of_gen_all() {
    for flag in ["--ts-flat-files", "--ts-entry-points"] {
        // Act
        let (output, dir) = run(SCHEMA, &["--ts", flag]);
        let (_, gen_all) = run(SCHEMA, &["--ts", "--gen-all"]);

        // Assert
        assert!(output.status.success(), "{}", stderr(&output));
        assert!(
            stderr(&output).contains("deprecated"),
            "{}",
            stderr(&output)
        );
        for file in ["a/b.ts", "a/b/item.ts", "a/b/root.ts"] {
            assert_eq!(read(&dir, file), read(&gen_all, file), "{flag} {file}");
        }
    }
}

#[test]
fn ts_undefined_for_optionals_uses_no_null() {
    // Act
    let (output, dir) = run(
        SCHEMA,
        &["--ts", "--gen-object-api", "--ts-undefined-for-optionals"],
    );

    // Assert
    assert!(output.status.success(), "{}", stderr(&output));
    let root = read(&dir, "a/b/root.ts");
    assert!(root.contains("bb: flatbuffers.ByteBuffer|undefined = undefined;"));
    assert!(root.contains("item(obj?:Item):Item|undefined {"), "{root}");
    assert!(!root.contains("|null"), "{root}");
}

#[test]
fn ts_uses_the_names_given_for_the_object_api() {
    // Act
    let (output, dir) = run(
        SCHEMA,
        &[
            "--ts",
            "--gen-object-api",
            "--object-prefix",
            "Plain",
            "--object-suffix",
            "Obj",
        ],
    );

    // Assert
    assert!(output.status.success(), "{}", stderr(&output));
    let root = read(&dir, "a/b/root.ts");
    assert!(root.contains("export class PlainRootObj "), "{root}");
    assert!(
        root.contains("import { Item, PlainItemObj } from './item.js';"),
        "{root}"
    );
    assert!(root.contains("unpack(): PlainRootObj"), "{root}");
    assert!(!root.contains("RootT"), "{root}");
}

#[test]
fn rust_module_root_file_writes_a_file_per_type() {
    // Act
    let (output, dir) = run(SCHEMA, &["--rust", "--rust-module-root-file"]);

    // Assert
    assert!(output.status.success(), "{}", stderr(&output));
    let root = read(&dir, "mod.rs");
    assert!(root.contains("pub use self::item_generated::*;"), "{root}");
    assert!(exists(&dir, "a/b/item_generated.rs"));
    assert!(exists(&dir, "a/b/root_generated.rs"));
    assert!(!exists(&dir, "input_generated.rs"));
}

#[test]
fn require_explicit_ids_names_the_field_without_one() {
    // Act
    let (output, dir) = run(SCHEMA, &["--rust", "--require-explicit-ids"]);

    // Assert
    assert!(!output.status.success());
    assert!(stderr(&output).contains("Item.id_number"));
    assert!(!exists(&dir, "input_generated.rs"));
}

#[test]
fn a_camel_case_field_is_a_warning() {
    // Act
    let (output, _dir) = run("table T { camelCase:int; }", &["--rust"]);

    // Assert
    assert!(output.status.success());
    assert!(stderr(&output).contains("should be lowercase snake_case, got: camelCase"));
}

#[test]
fn warnings_as_errors_fails_on_a_warning() {
    // Act
    let (output, dir) = run(
        "table T { camelCase:int; }",
        &["--rust", "--warnings-as-errors"],
    );

    // Assert
    assert!(!output.status.success());
    assert!(!exists(&dir, "input_generated.rs"));
}

#[test]
fn no_warnings_silences_them() {
    // Act
    let (output, _dir) = run(
        "table T { camelCase:int; }",
        &["--rust", "--no-warnings", "--warnings-as-errors"],
    );

    // Assert
    assert!(output.status.success());
    assert_eq!(stderr(&output), "");
}

#[test]
fn an_unknown_root_type_is_an_error() {
    // Act
    let (output, _dir) = run(SCHEMA, &["--rust", "--root-type", "A.B.Nothing"]);

    // Assert
    assert!(!output.status.success());
    assert!(stderr(&output).contains("unknown root type: A.B.Nothing"));
}

#[test]
fn a_binary_schema_generates_the_code_of_its_source() {
    // Arrange
    let source = "table Item { f:float = inf; n:double = nan; s:string (required); }\
                  enum E:ubyte (bit_flags) { X, Y } table Root { e:E = Y; items:[Item]; }\
                  root_type Root;";
    let (output, dir) = run(source, &["--schema", "--bfbs-builtins"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let binary = dir.path().join("out/input.bfbs");
    let languages = ["--rust", "--go", "--python", "--csharp"];

    // Act
    for (schema, out) in [(dir.path().join("input.fbs"), "text"), (binary, "binary")] {
        let status = Command::new(env!("CARGO_BIN_EXE_flatc"))
            .args(languages)
            .arg("-o")
            .arg(dir.path().join(out))
            .arg(schema)
            .status()
            .unwrap();
        assert!(status.success());
    }

    // Assert
    for file in [
        "input_generated.rs",
        "Item.go",
        "Root.py",
        "Item.cs",
        "E.cs",
    ] {
        let text = std::fs::read_to_string(dir.path().join("text").join(file)).unwrap();
        let binary = std::fs::read_to_string(dir.path().join("binary").join(file)).unwrap();
        assert_eq!(text, binary, "{file}");
    }
}

#[test]
fn make_rules_are_printed_instead_of_writing_files() {
    // Act
    let (output, dir) = run(SCHEMA, &["-M", "--rust", "--csharp"]);

    // Assert
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "out/A/B/Item.cs out/A/B/Root.cs: input.fbs\n\
         out/input_generated.rs: input.fbs\n"
    );
    assert!(!dir.path().join("out").exists());
}

#[test]
fn rust_rejects_keys_that_have_no_order() {
    for source in [
        "struct S { cells:[int:3] (key); }",
        "struct P { x:int; } table T { p:P (key); }",
    ] {
        // Act
        let (output, _dir) = run(source, &["--rust"]);

        // Assert
        assert!(!output.status.success(), "{source}");
        assert!(stderr(&output).contains("keys are supported for Rust"));
    }
}

const DATA_SCHEMA: &str = "table T { x:int; } root_type T; file_extension \"dat\";";

/// Run in a directory with `input.fbs`, and `data.json` for it.
fn run_with_data(args: &[&str]) -> (Output, TempDir) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("input.fbs"), DATA_SCHEMA).unwrap();
    std::fs::write(dir.path().join("data.json"), "{\"x\": 7}").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_flatc"))
        .current_dir(dir.path())
        .args(["-o", "out"])
        .args(args)
        .output()
        .unwrap();
    (output, dir)
}

#[test]
fn a_json_file_after_a_schema_is_converted_next_to_generated_code() {
    // Act
    let (output, dir) = run_with_data(&["-b", "--cpp", "input.fbs", "data.json"]);

    // Assert
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(exists(&dir, "input_generated.h"));
    assert!(exists(&dir, "data.dat"));
    assert!(!exists(&dir, "input.bfbs"));
}

#[test]
fn json_files_give_the_same_binary_with_and_without_a_separator() {
    // Arrange
    let (_, separated) = run_with_data(&["-b", "input.fbs", "--", "data.json"]);

    // Act
    let (output, dir) = run_with_data(&["-b", "input.fbs", "data.json"]);

    // Assert
    assert!(output.status.success(), "{}", stderr(&output));
    let binary = |dir: &TempDir| std::fs::read(dir.path().join("out/data.dat")).unwrap();
    assert_eq!(binary(&dir), binary(&separated));
}

#[test]
fn a_json_file_before_the_schemas_is_an_error() {
    // Act
    let (output, _dir) = run_with_data(&["-b", "data.json", "input.fbs"]);

    // Assert
    assert!(!output.status.success());
    assert!(stderr(&output).contains("data.json has no schema before it"));
}

#[test]
fn json_output_from_a_json_file_is_normalized() {
    // Act
    let (output, dir) = run_with_data(&["--json", "--strict-json", "input.fbs", "data.json"]);

    // Assert
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(read(&dir, "data.json"), "{\n  \"x\": 7\n}\n");
}

#[test]
fn binary_and_schema_together_write_a_bfbs_file_next_to_code() {
    // Act
    let (output, dir) = run_with_data(&["-b", "--schema", "--cpp", "input.fbs"]);

    // Assert
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(exists(&dir, "input.bfbs"));
}

#[test]
fn schema_alone_writes_no_bfbs_file_next_to_code() {
    // Act
    let (output, dir) = run_with_data(&["--schema", "--jsonschema", "input.fbs"]);

    // Assert
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(exists(&dir, "input.schema.json"));
    assert!(!exists(&dir, "input.bfbs"));
}

#[test]
fn annotate_takes_binaries_without_a_separator() {
    // Arrange
    let (_, dir) = run_with_data(&["-b", "input.fbs", "data.json"]);

    // Act
    let output = Command::new(env!("CARGO_BIN_EXE_flatc"))
        .current_dir(dir.path())
        .args(["--annotate", "input.fbs", "out/data.dat"])
        .output()
        .unwrap();

    // Assert
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(dir.path().join("out/data.afb").exists() || dir.path().join("data.afb").exists());
}

#[test]
fn to_json_with_schema_still_writes_json_for_inline_data() {
    // Arrange
    let source = "table Item { x:int; }\nroot_type Item;\n{ x: 7 }\n";

    // Act
    let (json_only, dir_json) = run(source, &["-t", "--schema"]);
    let (both, dir_both) = run(source, &["-t", "-b", "--schema"]);

    // Assert
    assert!(json_only.status.success(), "{}", stderr(&json_only));
    assert!(exists(&dir_json, "input.json"));
    assert!(!exists(&dir_json, "input.bfbs"));
    assert!(!exists(&dir_json, "input.bin"));

    assert!(both.status.success(), "{}", stderr(&both));
    assert!(exists(&dir_both, "input.json"));
    assert!(exists(&dir_both, "input.bfbs"));
    assert!(!exists(&dir_both, "input.bin"));
}

#[test]
fn bit_flags_union_treats_none_as_empty_in_cpp_csharp_and_ts() {
    // Arrange
    let source = "table A { x:int; }\nunion U (bit_flags) { A }\ntable Root { u:U; }\n";

    // Act
    let (cpp_out, cpp_dir) = run(source, &["--cpp", "--gen-object-api", "--gen-compare"]);
    let (cs_out, cs_dir) = run(source, &["--csharp"]);
    let (ts_out, ts_dir) = run(source, &["--ts", "--gen-object-api"]);

    // Assert
    assert!(cpp_out.status.success(), "{}", stderr(&cpp_out));
    let cpp = read(&cpp_dir, "input_generated.h");
    assert!(cpp.contains("case U_NONE: {\n      return true;\n    }"));
    assert!(!cpp.contains("reinterpret_cast<const NONE"));
    assert!(!cpp.contains("reinterpret_cast<NONE"));
    assert!(!cpp.contains("new NONE"));
    assert!(!cpp.contains("AsNONE"));

    assert!(cs_out.status.success(), "{}", stderr(&cs_out));
    let cs = read(&cs_dir, "U.cs");
    assert!(cs.contains("case U.NONE:\n        result = true;\n        break;"));

    assert!(ts_out.status.success(), "{}", stderr(&ts_out));
    let ts_union = read(&ts_dir, "u.ts");
    assert_eq!(ts_union.matches("case 'NONE':").count(), 2);
    assert!(!ts_union.contains("case 'NONE': \n"));
    let ts_root = read(&ts_dir, "root.ts");
    assert!(!ts_root.contains("|A"));
}
