// Adapted from upstream `tests/flatc/flatc_{ts,kotlin,schema}_tests.py`,
// FlatBuffers v26.12.11.
// Copyright 2022 Google Inc., Apache License 2.0.

//! The command line, on the schemas of the upstream tests.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tempfile::TempDir;

fn schemas() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../testdata/upstream/flatc")
}

fn run(out: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_flatc"))
        .current_dir(schemas())
        .arg("-o")
        .arg(out)
        .args(args)
        .output()
        .unwrap()
}

fn flatc(args: &[&str]) -> TempDir {
    let out = tempfile::tempdir().unwrap();
    let output = run(out.path(), args);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{args:?}: {stderr}");
    out
}

fn assert_contains(out: &TempDir, file: &str, expected: &[&str]) {
    let path = out.path().join(file);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{file}: {error}"));
    for expected in expected {
        assert!(text.contains(expected), "{file}: no {expected:?}:\n{text}");
    }
}

fn assert_lacks(out: &TempDir, file: &str, unexpected: &[&str]) {
    let text = std::fs::read_to_string(out.path().join(file)).unwrap();
    for unexpected in unexpected {
        assert!(!text.contains(unexpected), "{file}: has {unexpected:?}");
    }
}

fn assert_missing(out: &TempDir, files: &[&str]) {
    for file in files {
        assert!(!out.path().join(file).exists(), "{file} was generated");
    }
}

// -- TypeScript ------------------------------------------------------------

#[test]
fn ts_generates_the_types_of_the_schema_but_not_of_its_includes() {
    // Act
    let out = flatc(&["--ts", "foo.fbs"]);

    // Assert
    assert_contains(
        &out,
        "foo_generated.ts",
        &["export { Foo } from './foo.js';"],
    );
    assert_contains(
        &out,
        "foo.ts",
        &["export class Foo {", "import { Bar } from './bar.js';"],
    );
    assert_missing(&out, &["bar.ts"]);
}

#[test]
fn ts_generates_the_types_of_every_input() {
    // Act
    let out = flatc(&["--ts", "foo.fbs", "bar/bar.fbs"]);

    // Assert
    assert_contains(&out, "foo.ts", &["export class Foo {"]);
    assert_contains(
        &out,
        "bar.ts",
        &["export class Bar {", "import { Baz } from './baz.js';"],
    );
}

#[test]
fn ts_puts_a_type_in_the_directory_of_its_namespace() {
    // Act
    let out = flatc(&["--ts", "foo_with_ns.fbs"]);

    // Assert
    assert_contains(
        &out,
        "foo_with_ns.ts",
        &["export * as something from './something.js';"],
    );
    assert_contains(
        &out,
        "something/foo.ts",
        &["export class Foo {", "import { Bar } from '../bar/bar.js';"],
    );
    assert_missing(&out, &["bar.ts", "bar/bar.ts"]);
}

#[test]
fn ts_generates_the_included_types_with_gen_all() {
    // Act
    let out = flatc(&["--ts", "--gen-all", "bar/bar.fbs"]);

    // Assert
    assert_contains(
        &out,
        "bar_generated.ts",
        &[
            "export { Bar } from './bar.js';",
            "export { Baz } from './baz.js';",
        ],
    );
    assert_contains(
        &out,
        "bar.ts",
        &["export class Bar {", "import { Baz } from './baz.js';"],
    );
    assert_contains(&out, "baz.ts", &["export enum Baz {"]);
}

/// The type `Bar` and the namespace `bar` both belong in `bar.ts`, where
/// upstream leaves only one of them.
#[test]
fn ts_reports_a_type_and_a_namespace_in_the_same_module() {
    // Arrange
    let out = tempfile::tempdir().unwrap();

    // Act
    let output = run(out.path(), &["--ts", "--gen-all", "foo.fbs"]);

    // Assert
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    assert!(stderr.contains("collision"), "{stderr}");
    assert!(stderr.contains("'bar.ts'"), "{stderr}");
}

#[test]
fn ts_flat_files_are_one_file_per_schema() {
    // Act
    let out = flatc(&["--ts", "--ts-flat-files", "foo.fbs", "bar/bar.fbs"]);

    // Assert
    assert_contains(&out, "foo_generated.ts", &["export class Foo {"]);
    assert_contains(&out, "bar_generated.ts", &["export class Bar {"]);
    assert_missing(&out, &["foo.ts", "bar.ts"]);
}

#[test]
fn ts_flat_files_have_the_included_types_with_gen_all() {
    // Act
    let out = flatc(&["--ts", "--ts-flat-files", "--gen-all", "foo_with_ns.fbs"]);

    // Assert
    assert_contains(
        &out,
        "foo_with_ns_generated.ts",
        &[
            "export enum Baz {",
            "export namespace bar {",
            "export namespace baz {",
            "export namespace something {",
        ],
    );
    assert_missing(&out, &["foo.ts", "bar.ts", "baz.ts"]);
}

// -- Kotlin ----------------------------------------------------------------

const KOTLIN_NAMES: [&str; 2] = [
    "val names : Array<String> = arrayOf(\"Val1\", \"Val2\", \"Val3\")",
    "fun name(e: Int) : String = names[e]",
];

#[test]
fn kotlin_enums_have_no_names_by_default() {
    // Act
    let out = flatc(&["--kotlin", "enum_val_attributes.fbs"]);

    // Assert
    assert_lacks(&out, "ValAttributes.kt", &KOTLIN_NAMES);
}

#[test]
fn kotlin_enums_have_names_with_reflect_names() {
    // Act
    let out = flatc(&["--kotlin", "--reflect-names", "enum_val_attributes.fbs"]);

    // Assert
    assert_contains(&out, "ValAttributes.kt", &KOTLIN_NAMES);
}

// -- Binary schemas ----------------------------------------------------------

#[test]
fn a_binary_schema_as_json_has_the_attributes_of_enum_values() {
    // Arrange
    let out = flatc(&["--schema", "--bfbs-builtins", "enum_val_attributes.fbs"]);
    let binary = out.path().join("enum_val_attributes.bfbs");

    // Act
    let json = flatc(&[
        "--json",
        "--strict-json",
        "../reflection/reflection.fbs",
        "--",
        binary.to_str().unwrap(),
    ]);

    // Assert
    let text = std::fs::read(json.path().join("enum_val_attributes.json")).unwrap();
    let schema: serde_json::Value = serde_json::from_slice(&text).unwrap();
    let enum_def = &schema["enums"][0];
    assert_eq!(enum_def["name"], "ValAttributes");
    let attribute = |value: usize, index: usize| {
        let attribute = &enum_def["values"][value]["attributes"][index];
        (
            attribute["key"].as_str().unwrap(),
            attribute["value"].as_str().unwrap(),
        )
    };
    assert_eq!(attribute(0, 0), ("display_name", "Value 1"));
    assert_eq!(attribute(1, 0), ("display_name", "Value 2"));
    assert_eq!(attribute(2, 0).0, "deprecated");
    assert_eq!(attribute(2, 1), ("display_name", "Value 3 (deprecated)"));
}

#[test]
fn a_binary_schema_has_the_bytes_of_upstream() {
    let monster = [
        "--schema",
        "--bfbs-comments",
        "--bfbs-builtins",
        "--bfbs-filenames",
        "..",
        "-I",
        "../include_test",
        "../monster_test.fbs",
    ];
    // Without a project root, it is the directory of the schema.
    let with_64_bit_offsets = ["--schema", "../64bit/test_64bit.fbs"];

    for (args, name) in [
        (&monster[..], "monster_test.bfbs"),
        (&with_64_bit_offsets[..], "64bit/test_64bit.bfbs"),
    ] {
        // Act
        let out = flatc(args);

        // Assert
        let file = Path::new(name).file_name().unwrap();
        let ours = std::fs::read(out.path().join(file)).unwrap();
        let upstream = std::fs::read(schemas().join("..").join(name)).unwrap();
        assert!(ours == upstream, "{name}");
    }
}

#[test]
fn a_binary_schema_has_comments_and_builtin_attributes_only_on_request() {
    // Arrange
    let source = "/// A comment.\ntable T { a:int (id:0); }";
    let has = |flags: &[&str], text: &str| {
        let out = tempfile::tempdir().unwrap();
        let schema = out.path().join("t.fbs");
        std::fs::write(&schema, source).unwrap();
        let args = [&["--schema"], flags, &[schema.to_str().unwrap()]].concat();
        assert!(run(out.path(), &args).status.success());
        let binary = std::fs::read(out.path().join("t.bfbs")).unwrap();
        String::from_utf8_lossy(&binary).contains(text)
    };

    // Act
    let by_default = [has(&[], " A comment."), has(&[], "\0id\0")];
    let on_request = [
        has(&["--bfbs-comments"], " A comment."),
        has(&["--bfbs-builtins"], "\0id\0"),
    ];

    // Assert
    assert_eq!(by_default, [false, false]);
    assert_eq!(on_request, [true, true]);
}

#[test]
fn a_binary_schema_is_accepted_in_place_of_its_source() {
    // Act
    let out = flatc(&[
        "--json",
        "--raw-binary",
        "../64bit/test_64bit.bfbs",
        "--",
        "../64bit/test_64bit.bin",
    ]);

    // Assert
    let text = std::fs::read_to_string(out.path().join("test_64bit.json")).unwrap();
    assert!(
        text.contains("far_string: \"this is a far string"),
        "{text}"
    );
    assert!(text.ends_with("}\n"), "{text}");
}

// -- Annotated binaries ------------------------------------------------------

#[test]
fn annotate_writes_the_upstream_text() {
    // Act
    let out = flatc(&[
        "--annotate",
        "../annotated_binary/annotated_binary.fbs",
        "--",
        "../annotated_binary/annotated_binary.bin",
    ]);

    // Assert
    let text = std::fs::read_to_string(out.path().join("annotated_binary.afb")).unwrap();
    let upstream =
        std::fs::read_to_string(schemas().join("../annotated_binary/annotated_binary.afb"))
            .unwrap();
    assert_eq!(
        text.replace("../annotated_binary/", ""),
        upstream.replace("\r\n", "\n")
    );
}

// -- JSON (`InvalidUTF8Test` of `parser_test.cpp`) ----------------------------

#[test]
fn json_files_with_invalid_utf8_are_rejected() {
    // Arrange
    let input = tempfile::tempdir().unwrap();
    let schema = input.path().join("t.fbs");
    std::fs::write(&schema, "table T { F:string; } root_type T;").unwrap();
    let cases: [&[u8]; 17] = [
        b"\x80",
        b"\xDF",
        b"\xEF\xBF",
        b"\xF7\xBF\xBF",
        b"\xFB\xBF\xBF\xBF",
        b"\xFD\xBF\xBF\xBF\xBF",
        b"\xFE\xBF\xBF\xBF\xBF\xBF",
        b"\xFB\xBF\xBF\xBF\xBF",
        b"\xFD\xBF\xBF\xBF\xBF\xBF",
        b"\xFE\xBF\xBF\xBF\xBF\xBF\xBF",
        b"\xC0\x8A",
        b"\xE0\x80\x8A",
        b"\xF0\x80\x80\x8A",
        b"\xE0\x81\xA9",
        b"\xF0\x80\x81\xA9",
        b"\xF0\x82\x82\xAC",
        b"\xED\xA0\x81\xED\xB0\x80",
    ];

    for case in cases {
        let data = input.path().join("t.json");
        std::fs::write(&data, [b"{ F:\"", case, b"\"}"].concat()).unwrap();
        let out = tempfile::tempdir().unwrap();

        // Act
        let args = [schema.to_str().unwrap(), "--", data.to_str().unwrap()];
        let output = run(out.path(), &[&["-b"][..], &args].concat());

        // Assert
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{case:X?}");
        assert!(stderr.contains("UTF-8"), "{case:X?}: {stderr}");
    }
}

// -- JSON Schema -----------------------------------------------------------

/// The recorded files in upstream's `tests/`.
#[test]
fn json_schemas_match_those_of_upstream() {
    let upstream = schemas().join("..");
    for name in ["monster_test", "arrays_test"] {
        // Arrange
        let file = format!("{name}.schema.json");
        let expected = std::fs::read_to_string(upstream.join(&file)).unwrap();

        // Act
        let schema = format!("../{name}.fbs");
        let out = flatc(&["--jsonschema", "-I", "../include_test", &schema]);

        // Assert
        let actual = std::fs::read_to_string(out.path().join(&file)).unwrap();
        assert_eq!(actual, expected, "{name}");
    }
}

#[test]
fn a_json_schema_needs_a_root_type() {
    // Arrange
    let dir = tempfile::tempdir().unwrap();
    let schema = dir.path().join("rootless.fbs");
    std::fs::write(&schema, "table T { x:int; }").unwrap();

    // Act
    let output = run(dir.path(), &["--jsonschema", schema.to_str().unwrap()]);

    // Assert
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("needs a root_type"));
}

// -- Structs that contain themselves ----------------------------------------

#[test]
fn structs_that_contain_each_other_are_an_error() {
    // Arrange
    let dir = tempfile::tempdir().unwrap();
    let schema = dir.path().join("circular.fbs");
    std::fs::write(&schema, "struct A { b:B; } struct B { a:A; }").unwrap();

    // Act
    let output = run(dir.path(), &["--cpp", schema.to_str().unwrap()]);

    // Assert
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("circular struct dependency"));
}

#[test]
fn tables_may_contain_each_other() {
    // Arrange
    let dir = tempfile::tempdir().unwrap();
    let schema = dir.path().join("circular.fbs");
    std::fs::write(&schema, "table A { b:B; } table B { a:A; }").unwrap();

    // Act
    let output = run(dir.path(), &["--cpp", schema.to_str().unwrap()]);

    // Assert
    assert!(output.status.success());
}
