//! Schemas that upstream accepts although they look wrong. Most of them are in
//! `testdata/upstream/generated/schemas/lenient.fbs`, which is compared with the
//! official output; here is what differs from upstream, and what stays an error.

use std::process::{Command, Output};

use flatc_rs_compiler::compile_single;
use tempfile::TempDir;

/// Two names for one number. The code that upstream writes for this does not
/// compile in C++ and Go, and has wrong names in Java and Kotlin.
const REPEATED_VALUE: &str = "enum E:byte { A, B = 2, C = 2, D } table T { e:E = C; }";

fn generate(source: &[u8], flags: &str) -> (Output, TempDir) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("input.fbs"), source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_flatc"))
        .current_dir(dir.path())
        .args(flags.split(' '))
        .args(["-o", "out", "input.fbs"])
        .output()
        .unwrap();
    (output, dir)
}

fn error(source: &str) -> String {
    match compile_single(source) {
        Ok(_) => panic!("accepted: {source}"),
        Err(error) => error.to_string(),
    }
}

#[test]
fn tables_of_enum_names_have_one_name_for_each_number() {
    // Arrange
    let cases = [
        (
            "--cpp",
            "input_generated.h",
            "\"A\",\n    \"\",\n    \"B\",\n    \"D\",",
        ),
        ("--go", "E.go", "\tEB: \"B\",\n\tED: \"D\",\n"),
        ("--java", "E.java", r#"{ "A", "", "B", "D", }"#),
        (
            "--kotlin --reflect-names",
            "E.kt",
            r#"arrayOf("A", "", "B", "D")"#,
        ),
        ("--kotlin-kmp", "E.kt", r#"arrayOf("A", "", "B", "D")"#),
    ];

    for (flag, file, names) in cases {
        // Act
        let (output, dir) = generate(REPEATED_VALUE.as_bytes(), flag);

        // Assert
        assert!(output.status.success(), "{flag}: {output:?}");
        let code = std::fs::read_to_string(dir.path().join("out").join(file)).unwrap();
        assert!(code.contains(names), "{flag}: {code}");
    }
}

#[test]
fn languages_with_unique_enum_numbers_reject_a_repeated_one() {
    for flag in ["--swift", "--nim"] {
        // Act
        let (output, _dir) = generate(REPEATED_VALUE.as_bytes(), flag);

        // Assert
        let message = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{flag}");
        assert!(
            message.contains("has the number of another value"),
            "{message}"
        );
    }
}

#[test]
fn rust_rejects_a_vector_of_unions() {
    // Act
    let source = b"table A {} union U { A } table T { u:[U]; }";
    let (output, _dir) = generate(source, "--rust");

    // Assert
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(
        message.contains("field 'T.u': vectors of unions are not supported for Rust"),
        "{message}"
    );
}

#[test]
fn bytes_that_are_not_utf8_are_replaced_in_a_doc_comment() {
    // Act
    let (output, dir) = generate(b"/// caf\xe9\ntable T {}", "--rust");

    // Assert
    assert!(output.status.success(), "{output:?}");
    let code = std::fs::read_to_string(dir.path().join("out/input_generated.rs")).unwrap();
    assert!(code.contains("/// caf\u{fffd}"), "{code}");
}

#[test]
fn bytes_that_are_not_utf8_are_an_error_in_a_string() {
    // Act
    let (output, _dir) = generate(b"table T { s:string = \"caf\xe9\"; }", "--rust");

    // Assert
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    assert!(message.to_lowercase().contains("utf-8"), "{message}");
}

#[test]
fn the_lowest_enum_number_cannot_be_repeated() {
    // Act
    let message = error("enum E:byte { A = -1, B, C = -1 }");

    // Assert
    assert!(
        message.contains("all enum values must be unique: A and C are both -1"),
        "{message}"
    );
}

#[test]
fn a_struct_field_can_only_have_a_default_of_zero() {
    // Arrange
    let sources = [
        "struct S { a:int = 1; }",
        "struct S { a:float = 0.5; }",
        "enum E:byte { A, B } struct S { a:E = B; }",
    ];

    for source in sources {
        // Act
        let message = error(source);

        // Assert
        assert!(
            message.contains("default values are not supported for struct fields"),
            "{message}"
        );
    }
}

#[test]
fn defaults_and_required_are_errors_where_they_have_no_meaning() {
    // Arrange
    let cases = [
        ("table T { a:float = hello; }", "invalid number: \"hello\""),
        (
            "enum E:byte { A, B } table T { a:int = \"E.C\"; }",
            "unknown enum value: E.C",
        ),
        (
            "struct S { x:int; } table T { a:S = 0; }",
            "type mismatch: expecting: , found: int, name: a, value: 0",
        ),
        (
            "table T { a:int (required); }",
            "only non-scalar fields in tables may be 'required'",
        ),
        (
            "struct S { a:int (required); }",
            "struct fields are always required",
        ),
        (
            "table T { a:string = null (required); }",
            "Cannot assign token starting with 'null' to value of <string> type.",
        ),
    ];

    for (source, reason) in cases {
        // Act
        let message = error(source);

        // Assert
        assert!(message.contains(reason), "{source}: {message}");
    }
}

#[test]
fn an_enum_without_a_value_called_false_has_no_such_default() {
    // Act
    let message = error("enum E:byte { A, B } table T { e:E = false; }");

    // Assert
    assert!(message.contains("false"), "{message}");
}
