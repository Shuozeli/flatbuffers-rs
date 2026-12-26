//! The C++ tests of upstream FlatBuffers, compiled with code from this
//! compiler and run with the official runtime.
//!
//! The sources come from a checkout of the official repository. They are copied
//! to a temporary directory without upstream's generated headers, so that a
//! header that we do not generate is missing instead of silently replaced.
//!
//! The tests run twice: with the official C++ library, and with the `cpp-api`
//! crate in its place, which has the same API but uses the compiler in Rust.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Checkout of the official FlatBuffers repository.
const FLATBUFFERS_SOURCE: &str = "FLATBUFFERS_SOURCE";

/// `FlatBuffers_Library_SRCS` of upstream's `CMakeLists.txt`.
const LIBRARY: &[&str] = &[
    "src/file_manager.cpp",
    "src/file_name_manager.cpp",
    "src/idl_parser.cpp",
    "src/idl_gen_text.cpp",
    "src/reflection.cpp",
    "src/util.cpp",
];

/// The sources in `src` that `FlatBuffers_Tests_SRCS` has in addition.
const TESTS_LIBRARY: &[&str] = &["src/idl_gen_fbs.cpp", "src/code_generators.cpp"];

/// The rest of `FlatBuffers_Tests_SRCS`.
const TESTS: &[&str] = &[
    "tests/default_vectors_strings_test.cpp",
    "tests/evolution_test.cpp",
    "tests/flexbuffers_test.cpp",
    "tests/fuzz_test.cpp",
    "tests/json_test.cpp",
    "tests/key_field_test.cpp",
    "tests/monster_test.cpp",
    "tests/optional_scalars_test.cpp",
    "tests/parser_test.cpp",
    "tests/proto_test.cpp",
    "tests/reflection_test.cpp",
    "tests/test.cpp",
    "tests/test_assert.cpp",
    "tests/test_builder.cpp",
    "tests/util_test.cpp",
    "tests/vector_table_naked_ptr_test.cpp",
    "tests/native_type_test_impl.cpp",
    "tests/alignment_test.cpp",
    "tests/64bit/offset64_test.cpp",
];

/// `FlatBuffers_Tests_CPP17_SRCS` without the library.
const CPP17_TESTS: &[&str] = &["tests/test_assert.cpp", "tests/cpp17/test_cpp17.cpp"];

/// The library that the tests are linked with.
#[derive(Clone, Copy)]
enum Library {
    /// The one of upstream, in C++.
    Official,
    /// The `cpp-api` crate. Only the header-only parts are from upstream.
    Rust,
}

/// `FLATC_OPT_COMP` of `CMakeLists.txt`.
const COMPARE: &str = "--gen-compare --gen-mutable --gen-object-api --reflect-names";
/// `NO_INCL_OPTS + CPP_OPTS` of `generate_code.py`.
const MAIN: &str = "--reflect-names --gen-mutable --gen-object-api --no-includes \
     --gen-compare --gen-absl-hash";
/// For the schemas in `namespace_test`.
const NAMES: &str = "--reflect-names --no-includes --gen-mutable --gen-object-api \
     --gen-compare --gen-name-strings";
const SCOPED: &str = "--gen-compare --gen-absl-hash --scoped-enums";
const CPP17: &str = "--reflect-names --gen-mutable --gen-object-api --no-includes \
     --cpp-std c++17 --cpp-static-reflection";

/// Schema, output directory below `tests`, flags and extra flags.
type Header = (&'static str, &'static str, &'static str, &'static str);

/// The headers of the tests with the flags that upstream uses.
const HEADERS: &[Header] = &[
    ("monster_test", "", MAIN, "-I include_test"),
    (
        "monster_test",
        "",
        MAIN,
        "-I include_test --bfbs-comments --bfbs-builtins --bfbs-gen-embed --bfbs-filenames .",
    ),
    ("include_test/include_test1", "", MAIN, "-I include_test"),
    (
        "include_test/sub/include_test2",
        "",
        MAIN,
        "-I include_test",
    ),
    ("monster_extra", "", MAIN, ""),
    ("optional_scalars", "", MAIN, ""),
    ("union_vector/union_vector", "union_vector", MAIN, ""),
    (
        "vector_table_naked_ptr",
        "vector_table_naked_ptr",
        COMPARE,
        "--gen-absl-hash --cpp-ptr-type naked",
    ),
    (
        "namespace_test/namespace_test1",
        "namespace_test",
        NAMES,
        "",
    ),
    (
        "namespace_test/namespace_test2",
        "namespace_test",
        NAMES,
        "",
    ),
    ("evolution_test/evolution_v1", "evolution_test", SCOPED, ""),
    ("evolution_test/evolution_v2", "evolution_test", SCOPED, ""),
    ("alignment_test", "", COMPARE, ""),
    (
        "default_vectors_strings_test",
        "",
        COMPARE,
        "--filename-suffix .fbs",
    ),
    ("arrays_test", "", COMPARE, "--scoped-enums"),
    ("native_inline_table_test", "", COMPARE, ""),
    ("native_type_test", "", COMPARE, ""),
    ("key_field/key_field_sample", "key_field", COMPARE, ""),
    ("64bit/test_64bit", "64bit", COMPARE, "--bfbs-gen-embed"),
    ("64bit/evolution/v1", "64bit/evolution", COMPARE, ""),
    ("64bit/evolution/v2", "64bit/evolution", COMPARE, ""),
    ("union_underlying_type_test", "", COMPARE, "--scoped-enums"),
    ("cross_namespace_pack_test", "", COMPARE, ""),
    (
        "union_vector_field_case_test",
        "",
        COMPARE,
        "--cpp-field-case-style lower",
    ),
];

const CPP17_HEADERS: &[Header] = &[
    (
        "monster_test",
        "cpp17/generated_cpp17",
        CPP17,
        "-I include_test",
    ),
    ("optional_scalars", "cpp17/generated_cpp17", CPP17, ""),
    (
        "union_vector/union_vector",
        "cpp17/generated_cpp17",
        CPP17,
        "",
    ),
];

fn upstream() -> PathBuf {
    let value = std::env::var_os(FLATBUFFERS_SOURCE)
        .unwrap_or_else(|| panic!("set {FLATBUFFERS_SOURCE} to a checkout of FlatBuffers"));
    std::fs::canonicalize(&value).unwrap_or_else(|error| panic!("{value:?}: {error}"))
}

/// Run `command` and return its standard output; panic if it fails.
fn run(command: &mut Command) -> String {
    let output = command
        .output()
        .unwrap_or_else(|error| panic!("cannot start {command:?}: {error}"));
    assert!(
        output.status.success(),
        "{command:?} failed\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

/// Copy the C++ files of `from`, except the generated headers of the tests.
fn copy_sources(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap();
        if path.is_dir() {
            copy_sources(&path, &to.join(name));
            continue;
        }
        // The runtime has a generated header of its own, for binary schemas.
        let is_generated = name.ends_with(".fbs.h")
            || (name.ends_with("_generated.h") && name != "reflection_generated.h");
        if !is_generated && (name.ends_with(".h") || name.ends_with(".cpp")) {
            std::fs::copy(&path, to.join(name)).unwrap();
        }
    }
}

fn generate(headers: &[Header], tests: &Path) {
    for (schema, directory, flags, extra) in headers {
        run(Command::new(env!("CARGO_BIN_EXE_flatc"))
            .current_dir(upstream().join("tests"))
            .arg("--cpp")
            .args(flags.split_whitespace())
            .args(extra.split_whitespace())
            .arg("-o")
            .arg(tests.join(directory))
            .arg(format!("{schema}.fbs")));
    }
}

/// Compile and link `sources` of the copy in `root` with `libraries`.
fn build(root: &Path, standard: &str, sources: &[String], libraries: &[PathBuf]) -> PathBuf {
    let prefix = format!("-DFLATBUFFERS_TEST_PATH_PREFIX={}/", upstream().display());
    let objects: Vec<PathBuf> = (0..sources.len())
        .map(|i| root.join(format!("{i}.o")))
        .collect();
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(source) = sources.get(i) else {
                    return;
                };
                run(Command::new("clang++")
                    .current_dir(root)
                    .args([standard, "-Wall", "-Wextra", "-Wno-unused-parameter"])
                    .args(["-I.", "-Iinclude", "-Isrc", "-Itests", &prefix])
                    .args(["-c", source, "-o"])
                    .arg(&objects[i]));
            });
        }
    });
    let program = root.join("program");
    run(Command::new("clang++")
        .args(&objects)
        .args(libraries)
        .args(["-lpthread", "-ldl", "-lm", "-o"])
        .arg(&program));
    program
}

/// Build the static library of the `cpp-api` crate.
fn build_rust_library() -> PathBuf {
    let target = Path::new(env!("CARGO_TARGET_TMPDIR")).parent().unwrap();
    run(Command::new(env!("CARGO"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["build", "--package", "flatc-rs-cpp-api", "--target-dir"])
        .arg(target));
    target.join("debug").join("libflatc_rs_cpp_api.a")
}

/// Replace the library in the copy of upstream by the one in Rust, and return
/// its C++ sources.
fn install_rust_library(root: &Path) -> Vec<String> {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../cpp-api");
    // Without the official sources, nothing can use them by accident.
    std::fs::remove_dir_all(root.join("src")).unwrap();
    std::fs::create_dir(root.join("src")).unwrap();
    std::fs::copy(
        upstream().join("src/idl_gen_fbs.h"),
        root.join("src/idl_gen_fbs.h"),
    )
    .unwrap();
    copy_sources(&crate_dir.join("include"), &root.join("include"));
    copy_sources(&crate_dir.join("cpp"), &root.join("rust"));
    let files = std::fs::read_dir(root.join("rust")).unwrap();
    files
        .map(|file| file.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.ends_with(".cpp"))
        .map(|name| format!("rust/{name}"))
        .collect()
}

/// Build and run a test program, and return its output.
fn run_tests(
    library: Library,
    standard: &str,
    header_sets: &[&[Header]],
    tests: &[&str],
    tests_library: &[&str],
) -> String {
    let dir = tempfile::tempdir().unwrap();
    for part in ["include", "src", "tests"] {
        copy_sources(&upstream().join(part), &dir.path().join(part));
    }
    for headers in header_sets {
        generate(headers, &dir.path().join("tests"));
    }
    let (mut sources, libraries) = match library {
        Library::Official => {
            let sources = LIBRARY.iter().chain(tests_library);
            (sources.map(ToString::to_string).collect(), Vec::new())
        }
        Library::Rust => (install_rust_library(dir.path()), vec![build_rust_library()]),
    };
    sources.extend(tests.iter().map(ToString::to_string));
    let program = build(dir.path(), standard, &sources, &libraries);
    run(Command::new(program).current_dir(upstream().join("tests")))
}

/// Build and run one of the programs in `samples` with the Rust library.
fn run_sample(name: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    for part in ["include", "src", "tests", "samples"] {
        copy_sources(&upstream().join(part), &dir.path().join(part));
    }
    let header = ("../samples/monster", "../samples", COMPARE, "");
    generate(&[header], &dir.path().join("tests"));
    let mut sources = install_rust_library(dir.path());
    sources.push(format!("samples/{name}.cpp"));
    let program = build(dir.path(), "-std=c++11", &sources, &[build_rust_library()]);
    run(Command::new(program).current_dir(upstream()))
}

fn run_main_tests(library: Library) -> String {
    // The library needs C++11, the tests also use `std::make_unique`.
    run_tests(library, "-std=c++14", &[HEADERS], TESTS, TESTS_LIBRARY)
}

fn run_cpp17_tests(library: Library) -> String {
    let headers = [HEADERS, CPP17_HEADERS];
    run_tests(library, "-std=c++17", &headers, CPP17_TESTS, &[])
}

#[test]
#[ignore = "needs clang++ and FLATBUFFERS_SOURCE"]
fn the_cpp_tests_pass() {
    // Arrange
    let library = Library::Official;

    // Act
    let output = run_main_tests(library);

    // Assert
    assert_eq!(output.lines().last(), Some("ALL TESTS PASSED"), "{output}");
}

#[test]
#[ignore = "needs clang++ and FLATBUFFERS_SOURCE"]
fn the_cpp_tests_pass_with_the_rust_library() {
    // Arrange
    let library = Library::Rust;

    // Act
    let output = run_main_tests(library);

    // Assert
    assert_eq!(output.lines().last(), Some("ALL TESTS PASSED"), "{output}");
}

#[test]
#[ignore = "needs clang++ and FLATBUFFERS_SOURCE"]
fn the_cpp17_tests_pass() {
    // Arrange
    let library = Library::Official;

    // Act
    let output = run_cpp17_tests(library);

    // Assert
    assert_eq!(
        output.lines().last(),
        Some("C++17: ALL TESTS PASSED"),
        "{output}"
    );
}

#[test]
#[ignore = "needs clang++ and FLATBUFFERS_SOURCE"]
fn the_cpp17_tests_pass_with_the_rust_library() {
    // Arrange
    let library = Library::Rust;

    // Act
    let output = run_cpp17_tests(library);

    // Assert
    assert_eq!(
        output.lines().last(),
        Some("C++17: ALL TESTS PASSED"),
        "{output}"
    );
}

#[test]
#[ignore = "needs clang++ and FLATBUFFERS_SOURCE"]
fn the_samples_work_with_the_rust_library() {
    // Arrange
    let samples = ["sample_text", "sample_bfbs"];

    // Act
    let outputs = samples.map(run_sample);

    // Assert
    let expected = "The FlatBuffer has been parsed from JSON successfully.";
    for output in outputs {
        assert_eq!(output.lines().last(), Some(expected), "{output}");
    }
}
