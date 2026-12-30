//! Our output must be that of the official `flatc`, byte for byte. See
//! `testdata/upstream/generated/README.md`.

mod jvm_differences;
mod swift_differences;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

fn upstream_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../testdata/upstream")
}

fn official_flatc() -> Option<OsString> {
    std::env::var_os("OFFICIAL_FLATC")
}

/// The files below `dir` by relative path.
fn read_tree(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn visit(root: &Path, dir: &Path, files: &mut BTreeMap<PathBuf, Vec<u8>>) {
        let entries = std::fs::read_dir(dir).unwrap_or_else(|error| panic!("{dir:?}: {error}"));
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                visit(root, &path, files);
            } else {
                let name = path.strip_prefix(root).unwrap().to_path_buf();
                files.insert(name, std::fs::read(&path).unwrap());
            }
        }
    }
    let mut files = BTreeMap::new();
    if dir.exists() {
        visit(dir, dir, &mut files);
    }
    files
}

const CRASHED: &str = "crashed: ";

/// The files that a compiler writes, or its messages if it fails.
fn run(flatc: impl Into<OsString>, args: &[String]) -> Result<BTreeMap<PathBuf, Vec<u8>>, String> {
    let out = tempfile::tempdir().unwrap();
    let mut command = Command::new(flatc.into());
    if args.iter().any(|arg| arg == "--lua" || arg == "--nim") {
        // The official compiler makes the directories of namespaces in the
        // working directory, also with `-o`, and then loses the files.
        let schemas = upstream_dir().canonicalize().unwrap();
        command.current_dir(out.path());
        for arg in args {
            let path = schemas.join(arg);
            if path.exists() {
                command.arg(path);
            } else {
                command.arg(arg);
            }
        }
    } else {
        // The official compiler needs the separator at the end.
        let mut out_arg = out.path().as_os_str().to_os_string();
        out_arg.push("/");
        command
            .current_dir(upstream_dir())
            .arg("-o")
            .arg(out_arg)
            .args(args);
    }
    let output = command.output().unwrap();
    if output.status.success() {
        Ok(read_tree(out.path()))
    } else {
        let message = String::from_utf8_lossy(&output.stderr);
        let crashed = output.status.code().is_none();
        Err(format!("{}{message}", if crashed { CRASHED } else { "" }))
    }
}

/// TypeScript without what this compiler does for `null` and `undefined` with
/// `--ts-undefined-for-optionals`, and upstream does not.
fn without_null(text: &str) -> String {
    let mut lines = Vec::new();
    for line in text.lines() {
        let mut line = line.to_string();
        if let Some((before, rest)) = line.split_once("(i:number) => this.") {
            if let Some((method, after)) = rest.split_once("(i) ?? null") {
                line = format!("{before}this.{method}.bind(this){after}");
            }
        }
        if let Some((before, rest)) = line.split_once(" !== undefined ? builder.createObjectOffset")
        {
            if let (Some((start, _)), Some(argument)) =
                (before.split_once("(this."), rest.strip_suffix(" : 0);"))
            {
                line = format!("{start}builder.createObjectOffset{argument};");
            }
        }
        lines.push(line.replace(" null", " undefined"));
    }
    lines.join("\n")
}

fn first_difference(expected: &[u8], actual: &[u8]) -> String {
    let expected = String::from_utf8_lossy(expected);
    let actual = String::from_utf8_lossy(actual);
    let mut expected_lines = expected.lines();
    let mut actual_lines = actual.lines();
    let mut number = 1;
    loop {
        match (expected_lines.next(), actual_lines.next()) {
            (None, None) => return "line endings or the end of the file".to_string(),
            (a, b) if a == b => number += 1,
            (a, b) => return format!("line {number}\n  expected: {a:?}\n  actual:   {b:?}"),
        }
    }
}

fn is_jvm_source(name: &Path) -> bool {
    name.extension()
        .is_some_and(|extension| extension == "java" || extension == "kt")
}

fn differences(
    args: &[String],
    expected: &BTreeMap<PathBuf, Vec<u8>>,
    actual: &BTreeMap<PathBuf, Vec<u8>>,
) -> Vec<String> {
    let mut found = Vec::new();
    for (name, text) in expected {
        match actual.get(name) {
            None => found.push(format!("{name:?} is missing")),
            Some(other)
                if name
                    .extension()
                    .is_some_and(|extension| extension == "swift") =>
            {
                let (text, other) = (
                    String::from_utf8_lossy(text),
                    String::from_utf8_lossy(other),
                );
                let difference = swift_differences::difference(&text, &other);
                found.extend(difference.map(|difference| format!("{name:?}: {difference}")));
            }
            // Upstream's code does not compile with this flag.
            Some(other) if args.iter().any(|arg| arg == "--ts-undefined-for-optionals") => {
                let [text, other] =
                    [text, other].map(|text| without_null(&String::from_utf8_lossy(text)));
                if text != other {
                    let difference = first_difference(text.as_bytes(), other.as_bytes());
                    found.push(format!("{name:?}: {difference}"));
                }
            }
            // The Kotlin Multiplatform code is the same.
            Some(other) if is_jvm_source(name) && !args.iter().any(|arg| arg == "--kotlin-kmp") => {
                let (text, other) = (
                    String::from_utf8_lossy(text),
                    String::from_utf8_lossy(other),
                );
                let difference = jvm_differences::difference(&text, &other);
                found.extend(difference.map(|difference| format!("{name:?}: {difference}")));
            }
            Some(other)
                if name
                    .extension()
                    .is_some_and(|extension| extension == "dart") =>
            {
                // The name of the global namespace is empty.
                let text = String::from_utf8_lossy(text).replace(".dart' as ;\n", ".dart';\n");
                if text.as_bytes() != other {
                    let difference = first_difference(text.as_bytes(), other);
                    found.push(format!("{name:?}: {difference}"));
                }
            }
            Some(other) if other != text => {
                found.push(format!("{name:?}: {}", first_difference(text, other)));
            }
            Some(_) => {}
        }
    }
    let extra = actual.keys().filter(|name| !expected.contains_key(*name));
    found.extend(extra.map(|name| format!("{name:?} is unexpected")));
    found
}

fn cases() -> Vec<PathBuf> {
    let root = upstream_dir().join("generated");
    let mut cases = Vec::new();
    for language in std::fs::read_dir(root).unwrap() {
        let language = language.unwrap().path();
        // `schemas` holds our own schemas for the cases.
        if language.is_dir() && !language.ends_with("schemas") {
            let entries = std::fs::read_dir(language).unwrap();
            cases.extend(entries.map(|entry| entry.unwrap().path()));
        }
    }
    cases.sort();
    cases
}

fn case_args(case: &Path) -> Vec<String> {
    let args = std::fs::read_to_string(case.join("args"));
    let args = args.unwrap_or_else(|error| panic!("{case:?}: {error}"));
    args.lines().map(str::to_string).collect()
}

fn update(case: &Path, official: OsString) {
    let expected = case.join("expected");
    if expected.exists() {
        std::fs::remove_dir_all(&expected).unwrap();
    }
    let files = run(official, &case_args(case)).unwrap_or_else(|e| panic!("{case:?}: {e}"));
    for (name, text) in files {
        let path = expected.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

#[test]
fn recorded_cases_match_the_official_output() {
    // Arrange
    let cases = cases();
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        let official = official_flatc().expect("UPDATE_GOLDEN needs OFFICIAL_FLATC");
        for case in &cases {
            update(case, official.clone());
        }
    }
    let mut failures = Vec::new();

    for case in &cases {
        // Act
        let args = case_args(case);
        let actual = run(env!("CARGO_BIN_EXE_flatc"), &args);

        // Assert
        let expected = read_tree(&case.join("expected"));
        assert!(!expected.is_empty(), "{case:?} has no expected files");
        let found = match actual {
            Ok(actual) => differences(&args, &expected, &actual),
            Err(message) => vec![message],
        };
        if !found.is_empty() {
            failures.push(format!("{}:\n{}", case.display(), found.join("\n")));
        }
    }
    assert!(!cases.is_empty());
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// Flags to compare on every schema.
const SWEEP: &[&[&str]] = &[
    &["--lobster"],
    &["--lobster", "--gen-all"],
    &["--python"],
    &["--python", "--gen-onefile", "--gen-object-api"],
    &[
        "--python",
        "--gen-object-api",
        "--gen-compare",
        "--python-typing",
    ],
    &[
        "--python",
        "--gen-object-api",
        "--gen-all",
        "--no-python-gen-numpy",
        "--python-decode-obj-api-strings",
    ],
    &[
        "--python",
        "--gen-object-api",
        "--gen-onefile",
        "--python-typing",
        "--python-version",
        "3",
    ],
    &[
        "--python",
        "--python-typing",
        "--python-version",
        "2",
        "--python-no-type-prefix-suffix",
    ],
    &[
        "--python",
        "--gen-object-api",
        "--object-prefix",
        "P",
        "--object-suffix",
        "",
        "--include-prefix",
        "a/b",
    ],
    &["--jsonschema"],
    &["--jsonschema", "--gen-all"],
    &["--cpp", "--grpc"],
    &["--cpp", "--grpc", "--grpc-callback-api", "--keep-prefix"],
    &["--go", "--grpc"],
    &["--python", "--grpc"],
    &[
        "--python",
        "--grpc",
        "--grpc-python-typed-handlers",
        "--python-typing",
    ],
    &["--go"],
    &["--go", "--gen-object-api"],
    &[
        "--go",
        "--gen-object-api",
        "--gen-all",
        "--go-module-name",
        "example.com/m",
    ],
    &[
        "--go",
        "--gen-object-api",
        "--gen-onefile",
        "--go-namespace",
        "a.b",
    ],
    &["--php"],
    &["--php", "--gen-all"],
    &["--lua"],
    &["--lua", "--bfbs-filenames", "."],
    &["--nim"],
    &["--nim", "--bfbs-absolute-paths"],
    &["--csharp"],
    &[
        "--csharp",
        "--gen-all",
        "--gen-mutable",
        "--gen-object-api",
        "--cs-gen-json-serializer",
    ],
    &[
        "--csharp",
        "--gen-object-api",
        "--gen-onefile",
        "--cs-global-alias",
    ],
    &["--dart"],
    &["--dart", "--gen-all", "--gen-object-api"],
    &["--swift", "--gen-json-emit"],
    &["--swift", "--gen-all", "--gen-mutable", "--gen-object-api"],
    &[
        "--swift",
        "--gen-object-api",
        "--gen-json-emit",
        "--no-includes",
        "--swift-implementation-only",
        "--object-prefix",
        "P",
    ],
    &["--cpp"],
    &[
        "--cpp",
        "--reflect-names",
        "--gen-mutable",
        "--gen-object-api",
        "--gen-compare",
        "--gen-absl-hash",
    ],
    &[
        "--cpp",
        "--gen-object-api",
        "--gen-compare",
        "--no-includes",
        "--cpp-ptr-type",
        "naked",
        "--gen-name-strings",
    ],
    &[
        "--cpp",
        "--scoped-enums",
        "--gen-compare",
        "--gen-absl-hash",
        "--cpp-minify-enums",
    ],
    &[
        "--cpp",
        "--cpp-std",
        "c++17",
        "--cpp-static-reflection",
        "--reflect-names",
        "--gen-mutable",
        "--gen-object-api",
    ],
    &[
        "--cpp",
        "--cpp-std",
        "c++0x",
        "--gen-object-api",
        "--gen-compare",
        "--gen-mutable",
    ],
    &[
        "--cpp",
        "--no-prefix",
        "--reflect-types",
        "--gen-nullable",
        "--force-empty",
        "--gen-object-api",
    ],
    &[
        "--cpp",
        "--gen-object-api",
        "--gen-compare",
        "--cpp-str-type",
        "my::str",
        "--cpp-str-flex-ctor",
        "--cpp-ptr-type",
        "std::shared_ptr",
    ],
    &[
        "--cpp",
        "--cpp-field-case-style",
        "upper",
        "--no-cpp-direct-copy",
        "--include-prefix",
        "a/b",
        "--cpp-include",
        "x.h",
    ],
    &[
        "--cpp",
        "--gen-all",
        "--keep-prefix",
        "--filename-suffix",
        "_s",
        "--filename-ext",
        "hpp",
        "--object-prefix",
        "P",
    ],
    &["--java"],
    &["--java", "--gen-all", "--gen-mutable", "--gen-object-api"],
    &["--java", "--gen-onefile", "--java-package-prefix", "com.x"],
    &["--kotlin"],
    &["--kotlin", "--gen-all", "--gen-mutable", "--reflect-names"],
    &["--kotlin", "--gen-onefile", "--gen-jvmstatic"],
    &["--kotlin-kmp"],
    &["--kotlin-kmp", "--gen-all", "--gen-jvmstatic"],
    &["--kotlin-kmp", "--gen-onefile"],
    &["--rust"],
    &[
        "--rust",
        "--gen-all",
        "--gen-object-api",
        "--gen-name-strings",
        "--rust-serialize",
    ],
    &[
        "--rust",
        "--gen-object-api",
        "--no-leak-private-annotation",
        "--object-prefix",
        "P",
        "--object-suffix",
        "",
        "--include-prefix",
        "a",
        "--filename-suffix",
        "_s",
        "--filename-ext",
        "rust",
    ],
    &[
        "--rust",
        "--rust-module-root-file",
        "--gen-object-api",
        "--rust-serialize",
    ],
    &["--rust", "--rust-module-root-file", "--gen-all"],
    &["--ts"],
    &[
        "--ts",
        "--gen-all",
        "--gen-mutable",
        "--gen-object-api",
        "--gen-name-strings",
    ],
    &[
        "--ts",
        "--gen-object-api",
        "--ts-no-import-ext",
        "--ts-undefined-for-optionals",
        "--reflect-names",
    ],
    &[
        "--ts",
        "--gen-object-api",
        "--ts-omit-entrypoint",
        "--object-prefix",
        "P",
        "--object-suffix",
        "",
        "--include-prefix",
        "a/b",
        "--filename-suffix",
        "_s",
        "--filename-ext",
        "mts",
    ],
    &["--ts", "--grpc", "--gen-onefile", "--no-includes"],
];

/// Schemas for which our output differs on purpose: the code of the official
/// compiler does not compile, and ours does or is an error. The reasons are in
/// `docs/languages.md` and `docs/swift-java-kotlin.md`.
const DIFFERENT: &[(&str, &[&str])] = &[
    (
        "--rust",
        &[
            // The default "0" of a string.
            "even_more_defaults.fbs",
            // Structs and arrays as keys.
            "generated/schemas/cpp_compare.fbs",
            "key_field/key_field_sample.fbs",
            // Floats as keys.
            "generated/schemas/csharp_names.fbs",
            "generated/schemas/dart_names.fbs",
            "generated/schemas/go_empty.fbs",
            "generated/schemas/go_keys.fbs",
            // A doc comment that ends with a backslash.
            "generated/schemas/cpp_text.fbs",
            // A default that is too large for a `float`.
            "generated/schemas/csharp_defaults.fbs",
            // A file identifier with a quote.
            "generated/schemas/python_corner_cases.fbs",
            // `nested_flatbuffer` with a short name.
            "generated/schemas/python_last_namespace.fbs",
        ],
    ),
    (
        "--ts",
        &[
            // The default "0" of a string.
            "even_more_defaults.fbs",
            // Two modules with one name.
            "flatc/bar/bar.fbs",
            "flatc/bar/bar_with_ns.fbs",
            "flatc/bar/baz/baz.fbs",
            "flatc/foo.fbs",
            "flatc/foo_with_ns.fbs",
            // Namespaces of which nothing but another namespace is generated.
            "generated/schemas/cpp_deep.fbs",
            "generated/schemas/cpp_only_include.fbs",
            "generated/schemas/csharp_included2.fbs",
            "generated/schemas/csharp_includes.fbs",
            "generated/schemas/go_namespaces.fbs",
            "generated/schemas/grpc_includes.fbs",
            "generated/schemas/java_kotlin_corner.fbs",
            "include_test/include_test1.fbs",
            // Defaults that are no value of the enum.
            "generated/schemas/cpp_everything.fbs",
            "generated/schemas/csharp_defaults.fbs",
            "generated/schemas/csharp_names.fbs",
            "generated/schemas/dart_names.fbs",
            "generated/schemas/swift_corner_cases.fbs",
            "nested_union_test.fbs",
            // A union with an underlying type of 64 bits.
            "generated/schemas/cpp_union_types.fbs",
            // A file identifier with a backslash.
            "generated/schemas/python_corner_cases.fbs",
            // Unions without members.
            "name_clash_test/invalid_test2.fbs",
            "name_clash_test/valid_test1.fbs",
            "name_clash_test/valid_test2.fbs",
        ],
    ),
    (
        "--cpp",
        &[
            // A file identifier with a quote.
            "generated/schemas/python_corner_cases.fbs",
            // Two names for one number, here and below.
            "generated/schemas/repeated_values.fbs",
        ],
    ),
    ("--go", &["generated/schemas/repeated_values.fbs"]),
    ("--kotlin-kmp", &["generated/schemas/repeated_values.fbs"]),
    ("--nim", &["generated/schemas/repeated_values.fbs"]),
    (
        "--swift",
        &[
            // `{{` in comments.
            "generated/schemas/cpp_text.fbs",
            "generated/schemas/java_kotlin_corner.fbs",
            "generated/schemas/repeated_values.fbs",
        ],
    ),
    (
        "--java",
        &[
            // `ulong` enum values above the signed range.
            "generated/schemas/csharp_defaults.fbs",
            "generated/schemas/go_common.fbs",
            "generated/schemas/python_sub/python_included.fbs",
            "generated/schemas/repeated_values.fbs",
            // Types with the name of a class of the runtime.
            "evolution_test/evolution_v1.fbs",
            "evolution_test/evolution_v2.fbs",
            // Types without a namespace, used from inside one.
            "include_test/include_test1.fbs",
            "include_test/sub/include_test2.fbs",
            "monster_test.fbs",
            // An array as a key.
            "key_field/key_field_sample.fbs",
            // Keywords as names.
            "generated/schemas/cpp_keywords.fbs",
            "generated/schemas/csharp_names.fbs",
            "generated/schemas/dart_names.fbs",
            "generated/schemas/grpc_keywords.fbs",
            "generated/schemas/kotlin_kmp_keywords.fbs",
            "cross_namespace_pack_test.fbs",
            "generated/schemas/python_last_namespace.fbs",
            "keyword_test.fbs",
            "ts/test_dir/typescript_include.fbs",
            "ts/typescript_keywords.fbs",
        ],
    ),
    (
        "--kotlin",
        &[
            // The smallest `long`.
            "generated/schemas/csharp_defaults.fbs",
            "generated/schemas/repeated_values.fbs",
            // Required unions.
            "generated/schemas/csharp_nested.fbs",
            "generated/schemas/dart_nested.fbs",
            "generated/schemas/go_common.fbs",
            // Keywords as names.
            "generated/schemas/grpc_keywords.fbs",
            // Types with the name of a class of the runtime.
            "evolution_test/evolution_v1.fbs",
            "evolution_test/evolution_v2.fbs",
            // Fields that hide a package.
            "flatc/foo.fbs",
            "flatc/foo_with_ns.fbs",
            // Types without a namespace, used from inside one.
            "include_test/include_test1.fbs",
            "include_test/sub/include_test2.fbs",
            "monster_test.fbs",
        ],
    ),
];

fn is_different_on_purpose(flags: &[&str], schema: &str) -> bool {
    DIFFERENT
        .iter()
        .any(|(language, schemas)| flags.contains(language) && schemas.contains(&schema))
}

fn schemas(dir: &Path, found: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            schemas(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "fbs") {
            let name = path.strip_prefix(upstream_dir()).unwrap();
            found.push(name.to_str().unwrap().to_string());
        }
    }
}

#[test]
#[ignore = "needs the official flatc 26.12.11 in OFFICIAL_FLATC"]
fn every_schema_matches_the_official_output() {
    // Arrange
    let official = official_flatc().expect("OFFICIAL_FLATC");
    let mut schemas_found = Vec::new();
    schemas(&upstream_dir(), &mut schemas_found);
    schemas_found.sort();
    let mut failures = Vec::new();

    for flags in SWEEP {
        for schema in &schemas_found {
            if is_different_on_purpose(flags, schema) {
                continue;
            }
            let mut args: Vec<String> = flags.iter().map(|flag| flag.to_string()).collect();
            args.extend(["-I", "include_test", "-I", ".", schema].map(str::to_string));

            // Act
            let expected = run(official.clone(), &args);
            let actual = run(env!("CARGO_BIN_EXE_flatc"), &args);

            // Assert
            let found = match (expected, actual) {
                (Err(_), Err(_)) => Vec::new(),
                (Ok(expected), Ok(actual)) => differences(&args, &expected, &actual),
                (Err(message), _) if message.starts_with(CRASHED) => Vec::new(),
                (Ok(_), Err(message))
                    if flags.contains(&"--swift")
                        && swift_differences::is_deliberate_error(&message) =>
                {
                    Vec::new()
                }
                // `--kotlin` supports arrays, the official compiler does not.
                (Err(message), Ok(_))
                    if flags.contains(&"--kotlin")
                        && message.contains("Arrays are not yet supported") =>
                {
                    Vec::new()
                }
                (Ok(_), Err(message))
                    if (flags.contains(&"--java") || flags.contains(&"--kotlin"))
                        && jvm_differences::is_deliberate_error(&message) =>
                {
                    Vec::new()
                }
                (Err(message), Ok(_)) => vec![format!("only the official one fails: {message}")],
                (Ok(_), Err(message)) => vec![format!("only ours fails: {message}")],
            };
            if !found.is_empty() {
                failures.push(format!("{flags:?} {schema}:\n{}", found.join("\n")));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}
