//! The command line of the conversions that need no schema: `--proto` and
//! `--flexbuffers`. `official_output_test.rs` compares what they write.

use std::path::Path;
use std::process::{Command, Output};

fn run(directory: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_flatc"))
        .current_dir(directory)
        .args(args)
        .output()
        .unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn a_gap_between_proto_ids_is_a_warning_that_can_be_turned_off() {
    // Arrange
    let directory = tempfile::tempdir().unwrap();
    let source = "message M { int32 a = 1; int32 b = 3; }";
    std::fs::write(directory.path().join("a.proto"), source).unwrap();

    // Act
    let warned = run(directory.path(), &["--proto", "a.proto"]);
    let silent = run(
        directory.path(),
        &["--proto", "--proto-id-gap", "nop", "a.proto"],
    );
    let failed = run(
        directory.path(),
        &["--proto", "--proto-id-gap", "error", "a.proto"],
    );

    // Assert
    assert!(warned.status.success());
    assert!(stderr(&warned).contains("gap between ids"));
    assert!(silent.status.success());
    assert_eq!(stderr(&silent), "");
    assert!(!failed.status.success());
    assert!(directory.path().join("a.fbs").exists());
}

#[test]
fn proto_files_cannot_be_compiled_directly() {
    // Arrange
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("a.proto"), "message M { }").unwrap();

    for flag in ["--rust", "--binary", "--schema"] {
        // Act
        let output = run(directory.path(), &["--proto", flag, "a.proto"]);

        // Assert
        assert!(!output.status.success(), "{flag}");
        assert!(stderr(&output).contains("second step"), "{flag}");
    }
}

#[test]
fn flexbuffers_need_one_direction() {
    // Arrange
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("a.json"), "1").unwrap();

    for flags in [&[][..], &["-b", "-t"], &["-b", "--rust"]] {
        let args = [&["--flexbuffers"], flags, &["a.json"]].concat();

        // Act
        let output = run(directory.path(), &args);

        // Assert
        assert!(!output.status.success(), "{flags:?}");
        assert!(stderr(&output).contains("--flexbuffers needs"), "{flags:?}");
    }
}

#[test]
fn a_damaged_flexbuffer_is_an_error() {
    // Arrange
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("a.bin"), [1, 2]).unwrap();

    // Act
    let output = run(directory.path(), &["--flexbuffers", "--json", "a.bin"]);

    // Assert
    assert!(!output.status.success());
    assert!(stderr(&output).contains("a.bin"));
}
