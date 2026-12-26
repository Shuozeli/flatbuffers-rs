//! The Go, Java, Kotlin, Kotlin Multiplatform, Python and Swift tests of upstream
//! FlatBuffers, compiled with code from this compiler and run with the official
//! runtimes.
//!
//! The test sources are copies in `testdata/upstream/`; small stand-ins for
//! JUnit, Truth and kotlin.test are in `runtime_toolchain/`. The Go and Python
//! tests are used from the checkout in `FLATBUFFERS_SOURCE`.

mod runtime_toolchain;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use runtime_toolchain::{
    files_with_extension, flatc, required_path, run, Java, Kotlin, KotlinMultiplatform, Swift,
    Toolchain,
};

fn upstream() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../testdata/upstream")
}

fn stand_ins(language: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/runtime_toolchain")
        .join(language)
}

/// Schemas of the tests.
const JVM_SCHEMAS: &[&str] = &[
    "monster_test.fbs",
    "arrays_test.fbs",
    "dictionary_lookup.fbs",
    "namespace_test/namespace_test1.fbs",
    "namespace_test/namespace_test2.fbs",
    "optional_scalars.fbs",
    "union_vector/union_vector.fbs",
];

const SWIFT_SCHEMAS: &[&str] = &[
    "include_test/sub/include_test2.fbs",
    "include_test/include_test1.fbs",
    "monster_test.fbs",
    "arrays_test.fbs",
    "union_vector/union_vector.fbs",
    "vector_has_test.fbs",
    "nan_inf_test.fbs",
    "more_defaults.fbs",
    "MutatingBool.fbs",
    "swift/fuzzer/CodeGenerationTests/empty_vtable.fbs",
];

/// Upstream generates it without the object API too, since optional enums do
/// not compile with it.
const SWIFT_SCHEMAS_WITHOUT_OBJECT_API: &[&str] = &["optional_scalars.fbs"];

/// Generate the code of `schemas` and return its files.
fn generate(language: &impl Toolchain, schemas: &[&str], out: &Path) -> Vec<PathBuf> {
    generate_with(language, &[], schemas, out)
}

/// As [`generate`], with more flags.
fn generate_with(
    language: &impl Toolchain,
    extra_flags: &[&str],
    schemas: &[&str],
    out: &Path,
) -> Vec<PathBuf> {
    let includes = upstream().join("include_test");
    let mut flags = vec![
        language.flag(),
        "--gen-mutable",
        "--reflect-names",
        "--no-warnings",
        "-I",
        includes.to_str().unwrap(),
    ];
    flags.extend(extra_flags);
    if language.flag() == "--java" {
        flags.push("--gen-object-api");
    }
    for schema in schemas {
        flatc(&flags, out, &upstream().join(schema));
    }
    files_with_extension(out, language.extension())
}

/// Run a program made by [`Toolchain::compile_program`] in `dir`.
fn run_in(dir: &Path, program: &[OsString], java_options: &[&str]) -> String {
    run(Command::new(&program[0])
        .args(java_options)
        .args(&program[1..])
        .current_dir(dir))
}

#[test]
#[ignore = "needs JAVA_HOME and FLATBUFFERS_SOURCE"]
fn the_java_tests_pass() {
    // Arrange
    let java = Java::new();
    let dir = tempfile::tempdir().unwrap();
    let (code, classes) = (dir.path().join("code"), dir.path().join("classes"));
    std::fs::create_dir_all(&classes).unwrap();
    let mut sources = generate(&java, JVM_SCHEMAS, &code);
    let main = stand_ins("java").join("UpstreamTests.java");
    sources.extend(files_with_extension(&stand_ins("java").join("org"), "java"));
    sources.extend(files_with_extension(&stand_ins("java").join("com"), "java"));
    sources.push(upstream().join("java/JavaTest.java"));
    sources.push(main);
    // The test looks for it in the class path.
    std::fs::copy(
        upstream().join("monsterdata_test.mon"),
        classes.join("monsterdata_test.mon"),
    )
    .unwrap();
    let program = java.compile_program(&sources, &classes);

    // Act
    let output = run_in(dir.path(), &program, &[]);

    // Assert
    assert_eq!(output.lines().last(), Some("40 passed"), "{output}");
}

#[test]
#[ignore = "needs JAVA_HOME, KOTLINC, KOTLIN_STDLIB and FLATBUFFERS_SOURCE"]
fn the_kotlin_tests_pass() {
    // Arrange
    let kotlin = Kotlin::new();
    let dir = tempfile::tempdir().unwrap();
    let (code, classes) = (dir.path().join("code"), dir.path().join("classes"));
    std::fs::create_dir_all(&classes).unwrap();
    let mut sources = generate(&kotlin, JVM_SCHEMAS, &code);
    let main = dir.path().join("Main.kt");
    std::fs::write(&main, "fun main() = KotlinTest.main(emptyArray())\n").unwrap();
    sources.push(upstream().join("kotlin/KotlinTest.kt"));
    sources.push(main);
    std::fs::copy(
        upstream().join("monsterdata_test.mon"),
        dir.path().join("monsterdata_test.mon"),
    )
    .unwrap();
    let program = kotlin.compile_program(&sources, &classes);

    // Act: `assert` does nothing without `-ea`.
    let output = run_in(dir.path(), &program, &["-ea"]);

    // Assert
    assert_eq!(
        output.lines().last(),
        Some("FlatBuffers test: completed successfully"),
        "{output}"
    );
}

/// The schemas that upstream builds for its Kotlin Multiplatform tests.
const MULTIPLATFORM_SCHEMAS: &[&str] = &[
    "monster_test.fbs",
    "dictionary_lookup.fbs",
    "union_vector/union_vector.fbs",
    "optional_scalars.fbs",
];

#[test]
#[ignore = "needs JAVA_HOME, KOTLINC, KOTLIN_STDLIB and FLATBUFFERS_SOURCE"]
fn the_kotlin_multiplatform_tests_pass() {
    // Arrange
    let kotlin = KotlinMultiplatform::new();
    let dir = tempfile::tempdir().unwrap();
    let mut sources = generate(&kotlin, MULTIPLATFORM_SCHEMAS, &dir.path().join("code"));
    let test = upstream().join("kotlin/FlatBufferBuilderTest.kt");
    let mut calls = String::new();
    for line in std::fs::read_to_string(&test).unwrap().lines() {
        let name = line.strip_prefix("  fun ").and_then(|l| l.split_once("()"));
        if let Some((name, _)) = name.filter(|(name, _)| name.to_lowercase().starts_with("test")) {
            calls.push_str(&format!("  test.{name}(); println(\"{name}\")\n"));
        }
    }
    let main = dir.path().join("Main.kt");
    let code = format!(
        "fun main() {{\n  val test = com.google.flatbuffers.kotlin.FlatBufferBuilderTest()\n{calls}}}\n"
    );
    std::fs::write(&main, code).unwrap();
    sources.extend([test, main]);
    let program = kotlin.compile_program(&sources, &dir.path().join("classes"));

    // Act: a failure ends the program with an error.
    let output = run_in(dir.path(), &program, &[]);

    // Assert
    assert_eq!(output.lines().count(), 12, "{output}");
}

/// The number of tests in the last line of `swift test`.
fn passed_swift_tests(output: &str) -> Option<usize> {
    let (_, result) = output.rsplit_once("Test run with ")?;
    let (count, rest) = result.split_once(' ')?;
    rest.contains(" passed after ")
        .then(|| count.parse().ok())
        .flatten()
}

#[test]
#[ignore = "needs swift and FLATBUFFERS_SOURCE"]
fn the_swift_tests_pass() {
    // Arrange: the directories are those of upstream, where the tests look for
    // their data.
    let swift = Swift::new();
    let dir = tempfile::tempdir().unwrap();
    std::fs::copy(
        stand_ins("swift").join("Package.swift"),
        dir.path().join("Package.swift"),
    )
    .unwrap();
    copy_tree(
        &required_path("FLATBUFFERS_SOURCE").join("swift/Sources"),
        &dir.path().join("swift/Sources"),
    );
    let tests = dir.path().join("tests/swift/Tests/Flatbuffers");
    copy_tree(&upstream().join("swift/Tests/Flatbuffers"), &tests);
    let json = "--gen-json-emit";
    generate_with(&swift, &[json, "--gen-object-api"], SWIFT_SCHEMAS, &tests);
    generate_with(&swift, &[json], SWIFT_SCHEMAS_WITHOUT_OBJECT_API, &tests);

    // Act
    let output = run(Command::new("swift")
        .args(["test", "--disable-xctest"])
        .current_dir(dir.path()));

    // Assert
    let count = passed_swift_tests(&output);
    assert_eq!(count, Some(85), "{output}");
}

/// What upstream's `tests/PythonTest.sh` generates, except for its gRPC part.
const PYTHON_CASES: &[&[&str]] = &[
    &["--gen-object-api", "monster_test.fbs"],
    &["--gen-object-api", "--gen-onefile", "monster_test.fbs"],
    &[
        "--gen-object-api",
        "--python-typing",
        "--gen-compare",
        "monster_extra.fbs",
    ],
    &["--gen-object-api", "--python-typing", "arrays_test.fbs"],
    &[
        "--gen-object-api",
        "--python-typing",
        "--python-decode-obj-api-strings",
        "nested_union_test.fbs",
    ],
    &["--gen-object-api", "optional_scalars.fbs"],
    &["--gen-object-api", "union_name_test.fbs"],
];

/// Run a script with the official runtime, and return its two outputs.
fn run_python(options: &[&str], script: &[&str], dir: &Path) -> (String, String) {
    let output = Command::new("python3")
        .args(options)
        .args(script)
        .current_dir(dir)
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .env(
            "PYTHONPATH",
            required_path("FLATBUFFERS_SOURCE").join("python"),
        )
        .output()
        .unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let (out, log) = (text(&output.stdout), text(&output.stderr));
    assert!(output.status.success(), "{script:?}:\n{out}{log}");
    (out, log)
}

/// Run upstream's scripts. `numpy` is what they print about NumPy.
fn assert_the_python_tests_pass(options: &[&str], numpy: &str) {
    // Arrange: the scripts are copied, since Python looks for modules next to
    // a script first, and upstream has generated code there.
    let source = required_path("FLATBUFFERS_SOURCE");
    let dir = tempfile::tempdir().unwrap();
    for file in [
        "py_test.py",
        "py_flexbuffers_test.py",
        "gold_flexbuffer_example.bin",
        "monsterdata_test.mon",
    ] {
        std::fs::copy(source.join("tests").join(file), dir.path().join(file)).unwrap();
    }
    for case in PYTHON_CASES {
        let (schema, flags) = case.split_last().unwrap();
        let includes = upstream().join("include_test");
        let mut args = vec!["--python", "-I", includes.to_str().unwrap()];
        args.extend(flags);
        flatc(&args, dir.path(), &upstream().join(schema));
    }
    // The four numbers are benchmark counts, the last argument selects the
    // code of `--gen-onefile`.
    for script in [
        &["py_test.py", "1", "1", "1", "1", "false"][..],
        &["py_test.py", "1", "1", "1", "1", "true"],
        &["py_flexbuffers_test.py"],
    ] {
        // Act
        let (out, log) = run_python(options, script, dir.path());

        // Assert
        let count = log
            .lines()
            .find_map(|line| line.strip_prefix("Ran ")?.split(' ').next()?.parse().ok());
        assert!(count.is_some_and(|count: usize| count > 30), "{log}");
        if script[0] == "py_test.py" {
            assert!(out.lines().any(|line| line == numpy), "{out}");
        }
    }
}

#[test]
#[ignore = "needs python3 with NumPy, and FLATBUFFERS_SOURCE"]
fn the_python_tests_pass() {
    assert_the_python_tests_pass(&[], "numpy available");
}

#[test]
#[ignore = "needs python3 and FLATBUFFERS_SOURCE"]
fn the_python_tests_pass_without_numpy() {
    // `-S` leaves out the directory of installed packages.
    assert_the_python_tests_pass(&["-S"], "numpy not available");
}

/// Our own test of the object API, for what upstream's tests do not run: code
/// without NumPy, nested buffers and types from another file.
fn assert_python_objects_keep_their_values(flags: &[&str], layout: &str) {
    // Arrange
    let dir = tempfile::tempdir().unwrap();
    copy_tree(&stand_ins("python"), dir.path());
    for schema in ["object_api.fbs", "object_api_types.fbs"] {
        // The module of an included file is its path, so that is relative.
        run(Command::new(env!("CARGO_BIN_EXE_flatc"))
            .current_dir(dir.path())
            .args(["--python", "--gen-object-api"])
            .args(flags)
            .arg(schema));
    }

    // Act
    let (_, log) = run_python(&["-S"], &["object_api_test.py", layout], dir.path());

    // Assert
    assert!(log.contains("Ran 5 tests"), "{log}");
}

#[test]
#[ignore = "needs python3 and FLATBUFFERS_SOURCE"]
fn python_objects_keep_their_values() {
    assert_python_objects_keep_their_values(&[], "modules");
}

#[test]
#[ignore = "needs python3 and FLATBUFFERS_SOURCE"]
fn python_objects_keep_their_values_without_numpy_code() {
    assert_python_objects_keep_their_values(&["--no-python-gen-numpy"], "modules");
}

#[test]
#[ignore = "needs python3 and FLATBUFFERS_SOURCE"]
fn typed_python_objects_keep_their_values() {
    assert_python_objects_keep_their_values(&["--python-typing", "--gen-compare"], "modules");
}

#[test]
#[ignore = "needs python3 and FLATBUFFERS_SOURCE"]
fn typed_python_objects_in_one_file_keep_their_values() {
    assert_python_objects_keep_their_values(
        &["--python-typing", "--gen-onefile", "--no-python-gen-numpy"],
        "onefile",
    );
}

/// Copy all files below `from`, with their directories.
fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_tree(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

/// The steps of upstream's `tests/GoTest.sh`, without the benchmarks.
#[test]
#[ignore = "needs go and FLATBUFFERS_SOURCE"]
fn the_go_tests_pass() {
    // Arrange
    let upstream = required_path("FLATBUFFERS_SOURCE");
    let tests = upstream.join("tests");
    let dir = tempfile::tempdir().unwrap();
    // The test imports the generated packages without a module path.
    let sources = dir.path().join("src");
    for (include, schema, package) in [
        ("include_test", "monster_test.fbs", ""),
        ("include_test", "optional_scalars.fbs", ""),
        ("include_test/sub", "include_test/order.fbs", ""),
        ("include_test", "include_test/sub/no_namespace.fbs", "Pizza"),
        ("include_test", "required_strings.fbs", ""),
    ] {
        let include = tests.join(include);
        let flags = ["--go", "--gen-object-api", "-I", include.to_str().unwrap()];
        flatc(&flags, &sources.join(package), &tests.join(schema));
    }
    copy_tree(
        &upstream.join("go"),
        &sources.join("github.com/google/flatbuffers/go"),
    );
    let test_package = sources.join("flatbuffers_test");
    std::fs::create_dir_all(&test_package).unwrap();
    std::fs::copy(tests.join("go_test.go"), test_package.join("go_test.go")).unwrap();
    let mut command = Command::new("go");
    command
        .current_dir(dir.path())
        .env("GOPATH", dir.path())
        .env("GO111MODULE", "off")
        .env("GOFLAGS", "")
        .env("GOPROXY", "off")
        .env("GOTOOLCHAIN", "local")
        .args(["test", "-count=1", "-v", "flatbuffers_test"])
        .arg("--coverpkg=github.com/google/flatbuffers/go")
        .arg("--cpp_data")
        .arg(tests.join("monsterdata_test.mon"))
        .arg("--out_data")
        .arg(dir.path().join("monsterdata_go_wire.mon"))
        .args(["--fuzz=true", "--fuzz_fields=4", "--fuzz_objects=10000"]);

    // Act
    let output = run(&mut command);

    // Assert
    assert!(output.contains("--- PASS: TestAll"), "{output}");
    assert!(!output.contains("--- FAIL"), "{output}");
}
