//! Snapshots of the code for Swift, Java and Kotlin.

use flatc_rs_compiler::{
    analyze,
    codegen::{
        generate_java, generate_kotlin, generate_swift, CodeGenError, GeneratedFile,
        JavaCodeGenOptions, KotlinCodeGenOptions, SwiftCodeGenOptions,
    },
    parser::FbsParser,
    schema::resolved::ResolvedSchema,
};
use flatc_rs_test_utils::{GoldenTestCase, GoldenTestOptions};
use std::path::Path;

const GOLDEN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/testdata/runtime_languages_golden"
);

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
