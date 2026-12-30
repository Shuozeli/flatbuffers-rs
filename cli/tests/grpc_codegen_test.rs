//! gRPC files must be those of the official `flatc` 26.12.11, byte for byte.
//!
//! This is for languages whose main output differs from the official one in
//! formatting. For the others, `official_output_test.rs` compares all files.
//! The cases are in `testdata/upstream/generated-grpc/<language>/<case>/`.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn upstream_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../testdata/upstream")
}

fn is_grpc_file(path: &Path) -> bool {
    let name = path.file_name().unwrap().to_str().unwrap();
    [
        "Grpc.java",
        ".grpc.swift",
        "_grpc.js",
        "_grpc.d.ts",
        "_grpc_fb.py",
    ]
    .iter()
    .any(|end| name.ends_with(end))
}

/// The gRPC files below `dir` by relative path.
fn grpc_files(dir: &Path) -> BTreeMap<PathBuf, String> {
    fn visit(root: &Path, dir: &Path, files: &mut BTreeMap<PathBuf, String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                visit(root, &path, files);
            } else if is_grpc_file(&path) {
                let name = path.strip_prefix(root).unwrap().to_path_buf();
                files.insert(name, std::fs::read_to_string(&path).unwrap());
            }
        }
    }
    let mut files = BTreeMap::new();
    if dir.exists() {
        visit(dir, dir, &mut files);
    }
    files
}

fn run(flatc: impl AsRef<OsStr>, dir: &Path, args: &[String], out: &Path) -> Output {
    // The official compiler needs the separator at the end.
    let out = format!("{}/", out.display());
    Command::new(flatc)
        .current_dir(dir)
        .args(["-o", &out])
        .args(args)
        .output()
        .unwrap()
}

fn generate(flatc: impl AsRef<OsStr>, args: &[String]) -> BTreeMap<PathBuf, String> {
    let out = tempfile::tempdir().unwrap();
    let output = run(flatc, &upstream_dir(), args, out.path());
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{args:?}: {message}");
    grpc_files(out.path())
}

/// Compare all cases of a language. With `UPDATE_GOLDEN` and `OFFICIAL_FLATC`,
/// write the output of the official compiler first.
fn assert_language_matches(language: &str) {
    // Arrange
    let root = upstream_dir().join("generated-grpc").join(language);
    let mut cases: Vec<PathBuf> = std::fs::read_dir(&root)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    cases.sort();
    assert!(!cases.is_empty());

    for case in cases {
        let args = std::fs::read_to_string(case.join("args")).unwrap();
        let args: Vec<String> = args.lines().map(str::to_string).collect();
        if std::env::var_os("UPDATE_GOLDEN").is_some() {
            let official = std::env::var_os("OFFICIAL_FLATC").expect("OFFICIAL_FLATC");
            for (name, text) in generate(official, &args) {
                let path = case.join("expected").join(name);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, text).unwrap();
            }
        }
        let expected = grpc_files(&case.join("expected"));
        assert!(!expected.is_empty(), "{case:?} has no expected files");

        // Act
        let actual = generate(env!("CARGO_BIN_EXE_flatc"), &args);

        // Assert
        let names = |files: &BTreeMap<PathBuf, String>| files.keys().cloned().collect::<Vec<_>>();
        assert_eq!(names(&actual), names(&expected), "{case:?}");
        for (name, text) in &expected {
            assert!(actual[name] == *text, "{case:?}: {name:?} differs");
        }
    }
}

/// Run our compiler on a schema given as text.
fn compile(schema: &str, flags: &[&str]) -> (Output, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("api.fbs"), schema).unwrap();
    let mut args: Vec<String> = flags.iter().map(|flag| flag.to_string()).collect();
    args.push("api.fbs".to_string());
    let out = dir.path().join("out");
    let output = run(env!("CARGO_BIN_EXE_flatc"), dir.path(), &args, &out);
    (output, dir)
}

#[test]
fn java_services_match_the_official_output() {
    assert_language_matches("java");
}

#[test]
fn swift_services_match_the_official_output() {
    assert_language_matches("swift");
}

#[test]
fn typescript_services_match_the_official_output() {
    assert_language_matches("ts");
}

#[test]
fn a_schema_without_services_has_no_grpc_files() {
    // Arrange
    let schema = "table T { x:int; }";

    // Act
    let (output, dir) = compile(schema, &["--java", "--swift", "--ts", "--grpc"]);

    // Assert
    assert!(output.status.success());
    assert!(grpc_files(&dir.path().join("out")).is_empty());
}

#[test]
fn no_grpc_files_are_written_without_the_flag() {
    // Arrange
    let schema = "table T { x:int; } rpc_service Api { Get(T):T; }";

    // Act
    let (output, dir) = compile(schema, &["--java", "--swift", "--ts"]);

    // Assert
    assert!(output.status.success());
    assert!(grpc_files(&dir.path().join("out")).is_empty());
}

#[test]
fn a_language_without_grpc_support_is_only_a_warning() {
    // Arrange
    let schema = "table T { x:int; } rpc_service Api { Get(T):T; }";

    // Act
    let (output, dir) = compile(schema, &["--rust", "--grpc"]);

    // Assert
    assert!(output.status.success());
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(message.contains("no gRPC generator for Rust"), "{message}");
    assert!(dir.path().join("out/api_generated.rs").exists());
}

#[test]
fn a_service_class_replaces_a_message_class_of_the_same_name() {
    // Arrange
    let schema = "table ApiGrpc { x:int; } rpc_service Api { Get(ApiGrpc):ApiGrpc; }";

    // Act
    let (output, dir) = compile(schema, &["--java", "--grpc"]);

    // Assert
    assert!(output.status.success());
    let code = std::fs::read_to_string(dir.path().join("out/ApiGrpc.java")).unwrap();
    assert!(code.contains("SERVICE_NAME"), "{code}");
}

#[test]
fn invalid_services_are_rejected() {
    // Arrange
    let table = "table T { x:int; }";
    let cases = [
        ("rpc_service Api { }", "expecting: identifier"),
        (
            "rpc_service Api { Get(T):T; Get(T):T; }",
            "rpc already exists: Get",
        ),
        (
            "rpc_service Api { A(T):T; } rpc_service Api { B(T):T; }",
            "service already exists: Api",
        ),
    ];

    for (service, expected) in cases {
        // Act
        let (output, _dir) = compile(&format!("{table} {service}"), &["--java"]);

        // Assert
        let message = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{service}");
        assert!(message.contains(expected), "{service}: {message}");
    }
}

#[test]
fn services_that_get_grpc_code_are_not_warned_about() {
    // Arrange
    let schema = "table T { x:int; } rpc_service Api { Get(T):T; }";

    for flag in ["--swift", "--java"] {
        // Act
        let (output, _dir) = compile(schema, &["--grpc", flag]);

        // Assert
        assert!(output.status.success(), "{flag}");
        assert_eq!(String::from_utf8_lossy(&output.stderr), "", "{flag}");
    }
}

#[test]
fn swift_services_that_do_not_work_are_warned_about() {
    // Arrange
    let tables = "table A { x:int; } table B { y:int; }";
    let cases = [
        (
            "rpc_service Api { Get(A):B; }",
            "the code for 'Api.Get' uses",
        ),
        (
            "rpc_service One { Get(A):A; } rpc_service Two { Get(A):A; }",
            "more than one service",
        ),
    ];

    for (services, expected) in cases {
        // Act
        let (output, _dir) = compile(&format!("{tables} {services}"), &["--grpc", "--swift"]);

        // Assert
        assert!(output.status.success(), "{services}");
        let message = String::from_utf8_lossy(&output.stderr);
        assert!(message.contains(expected), "{services}: {message}");
    }
}
