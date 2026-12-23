//! Snapshots, command line and compiler checks for Swift, Java and Kotlin.

mod runtime_toolchain;

use flatc_rs_compiler::{
    analyze,
    codegen::{
        generate_java, generate_kotlin, generate_swift, CodeGenError, GeneratedFile,
        JavaCodeGenOptions, KotlinCodeGenOptions, SwiftCodeGenOptions,
    },
    parser::FbsParser,
};
use flatc_rs_schema::resolved::ResolvedSchema;
use flatc_rs_test_utils::{GoldenTestCase, GoldenTestOptions};
use runtime_toolchain::{files_with_extension, flatc, required_path};
use runtime_toolchain::{Java, Kotlin, Swift, Toolchain};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const GOLDEN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/testdata/runtime_languages_golden"
);
const FLAGS: [&str; 3] = ["--swift", "--java", "--kotlin"];

// ---------------------------------------------------------------------------
// Snapshots
// ---------------------------------------------------------------------------

type Generated = Result<Vec<GeneratedFile>, CodeGenError>;

fn swift(schema: &ResolvedSchema) -> Generated {
    let opts = SwiftCodeGenOptions {
        gen_mutable: true,
        ..Default::default()
    };
    let code = generate_swift(schema, &opts)?;
    Ok(vec![GeneratedFile {
        path: "schema_generated.swift".to_string(),
        code,
    }])
}

fn java(schema: &ResolvedSchema) -> Generated {
    let opts = JavaCodeGenOptions {
        gen_mutable: true,
        ..Default::default()
    };
    generate_java(schema, &opts)
}

fn kotlin(schema: &ResolvedSchema) -> Generated {
    let opts = KotlinCodeGenOptions {
        gen_mutable: true,
        ..Default::default()
    };
    generate_kotlin(schema, &opts)
}

/// Every generated file under a `// ==== <path> ====` banner.
fn run_golden(name: &str, language: &str, generate: fn(&ResolvedSchema) -> Generated) {
    let transform = move |input: &str| {
        let parsed = FbsParser::new(input).parse().unwrap();
        let schema = analyze(parsed).unwrap();
        match generate(&schema) {
            Ok(files) => files
                .iter()
                .map(|f| format!("// ==== {} ====\n{}", f.path, f.code))
                .collect::<Vec<_>>()
                .join("\n"),
            Err(e) => format!("CODEGEN ERROR: {e}\n"),
        }
    };
    let case = GoldenTestCase {
        name: name.to_string(),
        input_path: Path::new(GOLDEN).join(format!("{name}.fbs")),
        expected_path: Path::new(GOLDEN).join(format!("{name}.{language}.expected")),
    };
    flatc_rs_test_utils::run_golden_test(&case, &transform, &GoldenTestOptions::from_env())
        .unwrap();
}

fn run_swift_golden(name: &str) {
    run_golden(name, "swift", swift);
}

fn run_java_golden(name: &str) {
    run_golden(name, "java", java);
}

fn run_kotlin_golden(name: &str) {
    run_golden(name, "kotlin", kotlin);
}

include!(concat!(
    env!("OUT_DIR"),
    "/runtime_languages_tests_generated.rs"
));

// ---------------------------------------------------------------------------
// Command line
// ---------------------------------------------------------------------------

/// Run `flatc` on `schema` and return its output and the files it wrote.
fn run_cli(flags: &[&str], schema: &str) -> (Output, Vec<String>) {
    let dir = tempfile::tempdir().unwrap();
    let schema_path = dir.path().join("sample.fbs");
    std::fs::write(&schema_path, schema).unwrap();
    let out_dir = dir.path().join("out");
    std::fs::create_dir(&out_dir).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_flatc"))
        .args(flags)
        .arg("-o")
        .arg(&out_dir)
        .arg(&schema_path)
        .output()
        .unwrap();
    let mut files = Vec::new();
    for extension in ["swift", "java", "kt"] {
        for file in files_with_extension(&out_dir, extension) {
            let relative = file.strip_prefix(&out_dir).unwrap();
            files.push(relative.to_str().unwrap().replace('\\', "/"));
        }
    }
    (output, files)
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

const SAMPLE: &str = "namespace My.App; enum E : byte { A } struct S { x:int; } table T { e:E; }";

#[test]
fn cli_writes_the_upstream_file_layout() {
    for (flag, expected) in [
        ("--swift", vec!["sample_generated.swift"]),
        (
            "--java",
            vec!["My/App/E.java", "My/App/S.java", "My/App/T.java"],
        ),
        (
            "-j",
            vec!["My/App/E.java", "My/App/S.java", "My/App/T.java"],
        ),
        (
            "--kotlin",
            vec!["My/App/E.kt", "My/App/S.kt", "My/App/T.kt"],
        ),
    ] {
        // Act
        let (output, files) = run_cli(&[flag], SAMPLE);

        // Assert
        assert!(output.status.success(), "{flag}: {}", stderr(&output));
        assert_eq!(files, expected, "{flag}");
    }
}

#[test]
fn cli_lists_file_names_without_writing() {
    for flag in FLAGS {
        // Act
        let (output, files) = run_cli(&[flag, "--file-names-only"], SAMPLE);

        // Assert
        let listed = String::from_utf8_lossy(&output.stdout).into_owned();
        assert!(output.status.success(), "{flag}: {}", stderr(&output));
        assert!(!listed.trim().is_empty(), "{flag}");
        assert!(files.is_empty(), "{flag}: {files:?}");
    }
}

#[test]
fn cli_rejects_the_object_api() {
    for flag in FLAGS {
        // Act
        let (output, files) = run_cli(&[flag, "--gen-object-api"], SAMPLE);

        // Assert
        assert!(!output.status.success(), "{flag}");
        assert!(stderr(&output).contains("--gen-object-api"), "{flag}");
        assert!(files.is_empty(), "{flag}: {files:?}");
    }
}

#[test]
fn cli_warns_that_services_are_not_generated() {
    let schema = "table T { x:int; } rpc_service Api { Get(T):T; }";
    for flag in FLAGS {
        // Act
        let (output, files) = run_cli(&[flag], schema);

        // Assert
        assert!(output.status.success(), "{flag}: {}", stderr(&output));
        assert!(stderr(&output).contains("rpc_service 'Api'"), "{flag}");
        assert_eq!(files.len(), 1, "{flag}: {files:?}");
    }
}

#[test]
fn cli_no_warnings_silences_them() {
    // Arrange
    let schema = "table T { x:int; } rpc_service Api { Get(T):T; }";

    // Act
    let (output, _) = run_cli(&["--swift", "--no-warnings"], schema);

    // Assert
    assert!(output.status.success());
    assert_eq!(stderr(&output), "");
}

#[test]
fn cli_reports_unsupported_features_and_writes_nothing() {
    for (flag, schema, message) in [
        ("--swift", "table T { v:[ubyte] (offset64); }", "'T.v'"),
        ("--java", "table T { v:[ubyte] (offset64); }", "'T.v'"),
        ("--kotlin", "table T { v:[ubyte] (offset64); }", "'T.v'"),
        ("--java", "table T { s:string = \"x\"; }", "'T.s'"),
        ("--kotlin", "table T { v:[int] = []; }", "'T.v'"),
        ("--java", "table Struct { x:int; }", "'Struct'"),
        ("--kotlin", "table String { x:int; }", "'String'"),
        (
            "--java",
            "table G { x:int; } namespace N; table T { g:G; }",
            "'N.T.g'",
        ),
        (
            "--kotlin",
            "table G { x:int; } namespace N; table T { g:G; }",
            "'N.T.g'",
        ),
        ("--swift", "table T { a_b:int; aB:int; }", "aB"),
    ] {
        // Act
        let (output, files) = run_cli(&[flag], schema);

        // Assert
        let error = stderr(&output);
        assert!(!output.status.success(), "{flag} {schema}");
        assert!(error.contains("unsupported"), "{flag} {schema}: {error}");
        assert!(error.contains(message), "{flag} {schema}: {error}");
        assert!(files.is_empty(), "{flag} {schema}: {files:?}");
    }
}

// ---------------------------------------------------------------------------
// Real compilers and the official flatc
// ---------------------------------------------------------------------------

/// The golden schemas the generators accept.
fn supported_schemas() -> Vec<PathBuf> {
    let mut schemas = files_with_extension(Path::new(GOLDEN), "fbs");
    schemas.retain(|path| !stem(path).starts_with("unsupported_"));
    assert!(!schemas.is_empty());
    schemas
}

fn stem(path: &Path) -> &str {
    path.file_stem().unwrap().to_str().unwrap()
}

fn compiles_every_golden_schema(toolchain: &dyn Toolchain, main: (&str, &str)) {
    for schema in supported_schemas() {
        // Arrange
        let dir = tempfile::tempdir().unwrap();
        let main_file = dir.path().join(main.0);
        std::fs::write(&main_file, main.1).unwrap();
        let generated = dir.path().join("generated");
        flatc(
            &[toolchain.flag(), "--gen-mutable", "--no-warnings"],
            &generated,
            &schema,
        );
        let mut sources = files_with_extension(&generated, toolchain.extension());
        assert!(!sources.is_empty());
        sources.push(main_file);

        // Act and assert: panics with the compiler's messages on an error.
        toolchain.compile_program(&sources, &dir.path().join("output"));
    }
}

#[test]
#[ignore = "needs swiftc and FLATBUFFERS_SOURCE"]
fn swiftc_compiles_every_golden_schema() {
    compiles_every_golden_schema(&Swift::new(), ("main.swift", ""));
}

#[test]
#[ignore = "needs JAVA_HOME and FLATBUFFERS_SOURCE"]
fn javac_compiles_every_golden_schema() {
    compiles_every_golden_schema(&Java::new(), ("Main.java", "class Main {}"));
}

#[test]
#[ignore = "needs JAVA_HOME, KOTLINC, KOTLIN_STDLIB and FLATBUFFERS_SOURCE"]
fn kotlinc_compiles_every_golden_schema() {
    compiles_every_golden_schema(&Kotlin::new(), ("Main.kt", "fun main() {}"));
}

/// The words of every generated file, without the "generated by" lines.
fn words(dir: &Path, extension: &str) -> Vec<(PathBuf, Vec<String>)> {
    files_with_extension(dir, extension)
        .into_iter()
        .map(|file| {
            let code = std::fs::read_to_string(&file).unwrap();
            let words = code
                .lines()
                .filter(|line| !line.contains("automatically generated"))
                .flat_map(str::split_whitespace)
                .map(str::to_string)
                .collect();
            (file.strip_prefix(dir).unwrap().to_path_buf(), words)
        })
        .collect()
}

/// Schemas whose output differs from upstream on purpose, by flag; the
/// reasons are in docs/swift-java-kotlin.md.
const DELIBERATE_DIFFERENCES: &[(&str, &[&str])] = &[
    ("--swift", &["fixed_arrays", "keys"]),
    (
        "--java",
        &["fixed_arrays", "keys", "keywords", "optional_scalars"],
    ),
    (
        "--kotlin",
        &[
            "enums",
            "fixed_arrays",
            "keys",
            "optional_scalars",
            "scalars",
        ],
    ),
];

#[test]
#[ignore = "needs OFFICIAL_FLATC"]
fn output_matches_the_official_flatc() {
    let official = required_path("OFFICIAL_FLATC");
    let mut different = Vec::new();
    for (flag, extension) in FLAGS.into_iter().zip(["swift", "java", "kt"]) {
        for schema in supported_schemas() {
            // Arrange
            let dir = tempfile::tempdir().unwrap();
            let theirs = dir.path().join("theirs");
            let ours = dir.path().join("ours");
            let theirs_ok = Command::new(&official)
                .args([flag, "--gen-mutable", "-o"])
                .arg(format!("{}/", theirs.display()))
                .arg(&schema)
                .output()
                .unwrap()
                .status
                .success();

            // Act
            flatc(&[flag, "--gen-mutable", "--no-warnings"], &ours, &schema);

            // Assert
            if !theirs_ok || words(&ours, extension) != words(&theirs, extension) {
                different.push((flag, stem(&schema).to_string()));
            }
        }
    }
    let expected: Vec<_> = DELIBERATE_DIFFERENCES
        .iter()
        .flat_map(|(flag, names)| names.iter().map(|name| (*flag, name.to_string())))
        .collect();
    assert_eq!(different, expected);
}
