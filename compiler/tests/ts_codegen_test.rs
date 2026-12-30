use flatc_rs_compiler::{
    analyze,
    codegen::{generate_typescript, GeneratedFile, TsCodeGenOptions},
    parser::FbsParser,
};
use flatc_rs_test_utils::{GoldenTestCase, GoldenTestOptions};
use std::path::PathBuf;

/// Every file under a `// ==== <path> ====` banner.
fn joined(files: &[GeneratedFile]) -> String {
    let files = files
        .iter()
        .map(|file| format!("// ==== {} ====\n{}", file.path, file.code));
    files.collect::<Vec<_>>().join("\n")
}

fn run_golden(directory: &str, name: &str, gen_mutable: bool) {
    let input_path = format!("testdata/{directory}/{name}.fbs");
    let schema_path = input_path.clone();
    let root_name = name.to_string();
    let transform = move |input: &str| {
        let parser = FbsParser::new(input).with_file_name(schema_path.clone());
        let parse_output = match parser.parse() {
            Ok(output) => output,
            Err(e) => return format!("PARSE ERROR: {e}\n"),
        };
        let schema = match analyze(parse_output) {
            Ok(schema) => schema,
            Err(e) => return format!("ANALYZE ERROR: {e}\n"),
        };
        let opts = TsCodeGenOptions {
            gen_object_api: true,
            gen_mutable,
            ..Default::default()
        };
        match generate_typescript(&schema, &opts, &root_name) {
            Ok(files) => joined(&files),
            Err(e) => format!("CODEGEN ERROR: {e}\n"),
        }
    };

    let case = GoldenTestCase {
        name: name.to_string(),
        input_path: PathBuf::from(input_path),
        expected_path: PathBuf::from(format!("testdata/{directory}/{name}.expected")),
    };
    flatc_rs_test_utils::run_golden_test(&case, &transform, &GoldenTestOptions::from_env())
        .unwrap();
}

fn run_single_ts_codegen_golden(name: &str) {
    run_golden("ts_codegen_golden", name, true);
}

include!(concat!(env!("OUT_DIR"), "/ts_codegen_tests_generated.rs"));

fn run_single_ts_modules_golden(name: &str) {
    run_golden("ts_modules_golden", name, false);
}

include!(concat!(env!("OUT_DIR"), "/ts_modules_tests_generated.rs"));

// ---------------------------------------------------------------------------
// --gen-mutable flag tests
// ---------------------------------------------------------------------------

fn generate_ts(schema_src: &str, opts: &TsCodeGenOptions) -> String {
    let parser = FbsParser::new(schema_src).with_file_name("test.fbs".to_string());
    let parse_output = parser.parse().unwrap();
    let schema = analyze(parse_output).unwrap();
    joined(&generate_typescript(&schema, opts, "test").unwrap())
}

fn generate_ts_default(schema_src: &str) -> String {
    generate_ts(
        schema_src,
        &TsCodeGenOptions {
            gen_object_api: true,
            gen_only_files: None,
            gen_mutable: true,
            ..Default::default()
        },
    )
}

#[test]
fn ts_codegen_returns_error_for_missing_struct_layout() {
    // Arrange
    let parser = FbsParser::new("struct Vec3 { x: float; }");
    let mut schema = analyze(parser.parse().unwrap()).unwrap();
    schema.objects[0].byte_size = None;

    // Act
    let result = std::panic::catch_unwind(|| {
        generate_typescript(&schema, &TsCodeGenOptions::default(), "test")
    });

    // Assert
    let error = result.expect("codegen must not panic").unwrap_err();
    assert!(error.to_string().contains("Vec3"));
    assert!(error.to_string().contains("byte_size"));
}

#[test]
fn ts_codegen_returns_error_for_out_of_bounds_type_index() {
    // Arrange
    let parser = FbsParser::new("table Child {} table Root { child: Child; }");
    let mut schema = analyze(parser.parse().unwrap()).unwrap();
    let root = schema
        .objects
        .iter_mut()
        .find(|object| object.name == "Root")
        .unwrap();
    root.fields[0].type_.index = Some(999);

    // Act
    let result = std::panic::catch_unwind(|| {
        generate_typescript(&schema, &TsCodeGenOptions::default(), "test")
    });

    // Assert
    let error = result.expect("codegen must not panic").unwrap_err();
    assert!(error.to_string().contains("Root"));
    assert!(error.to_string().contains("child"));
    assert!(error.to_string().contains("index 999"));
}

// ---------------------------------------------------------------------------
// Inline code generation tests
// ---------------------------------------------------------------------------

#[test]
fn ts_gen_struct_simple() {
    let schema = "struct Vec3 { x: float; y: float; z: float; }";
    let code = generate_ts_default(schema);
    assert!(
        code.contains("export class Vec3"),
        "should generate Vec3 class"
    );
    assert!(code.contains("x():number"), "should generate x getter");
    assert!(code.contains("y():number"), "should generate y getter");
    assert!(code.contains("z():number"), "should generate z getter");
}

#[test]
fn ts_gen_table_basic() {
    let schema = "table Monster { hp: int; mana: short = 150; name: string; } root_type Monster;";
    let code = generate_ts_default(schema);
    assert!(
        code.contains("export class Monster"),
        "should generate Monster class"
    );
    assert!(code.contains("hp():number"), "should generate hp getter");
    assert!(
        code.contains("mana():number"),
        "should generate mana getter"
    );
    assert!(
        code.contains("name():string|null"),
        "should generate name getter"
    );
}

#[test]
fn ts_gen_enum_basic() {
    let schema = "enum Color: byte { Red = 1, Green = 2, Blue = 8 }";
    let code = generate_ts_default(schema);
    assert!(
        code.contains("export enum Color"),
        "should generate Color enum"
    );
    assert!(code.contains("Red = 1"), "should generate Red constant");
    assert!(code.contains("Green = 2"), "should generate Green constant");
}

#[test]
fn ts_gen_enum_bitflags() {
    let schema = "enum Equipment: byte (bit_flags) { None = 0, Weapon = 1 }";
    let code = generate_ts_default(schema);
    assert!(
        code.contains("export enum Equipment"),
        "should generate Equipment enum"
    );
    assert!(code.contains("None = 1"), "should generate None constant");
    assert!(
        code.contains("Weapon = 2"),
        "should generate Weapon constant"
    );
}

#[test]
fn ts_gen_optional_scalars() {
    let schema = "table Options { value: int = null; } root_type Options;";
    let code = generate_ts_default(schema);
    assert!(
        code.contains("value():number|null"),
        "should generate nullable value getter"
    );
}

#[test]
fn ts_gen_object_api() {
    let schema = "struct Vec3 { x: float; y: float; z: float; }";
    let code = generate_ts_default(schema);
    assert!(
        code.contains("export class Vec3T"),
        "should generate Vec3T class"
    );
    assert!(
        code.contains("pack(builder:flatbuffers.Builder): flatbuffers.Offset"),
        "should generate pack method"
    );
}

#[test]
fn ts_gen_namespace() {
    let schema = "namespace Game.Items; table Item { name: string; } root_type Item;";
    let code = generate_ts_default(schema);
    assert!(
        code.contains("export class Item"),
        "should generate Item class"
    );
}

#[test]
fn ts_gen_nested_struct() {
    let schema = "struct Inner { x: int; } struct Outer { inner: Inner; }";
    let code = generate_ts_default(schema);
    assert!(
        code.contains("export class Inner"),
        "should generate Inner class"
    );
    assert!(
        code.contains("export class Outer"),
        "should generate Outer class"
    );
}

#[test]
fn ts_gen_vector_field() {
    let schema = "table Monster { items: [int]; } root_type Monster;";
    let code = generate_ts_default(schema);
    assert!(
        code.contains("items(index: number):number|null"),
        "should generate items getter"
    );
}

#[test]
fn ts_gen_keyword_escape() {
    let schema = "table MyTable { type_: int; } root_type MyTable;";
    let code = generate_ts_default(schema);
    assert!(
        code.contains("type_()"),
        "should escape 'type' keyword to 'type_'"
    );
}

#[test]
fn gen_mutable_generates_mutate_methods() {
    let schema = "table Monster { hp:int; mana:short; } root_type Monster;";

    let opts = TsCodeGenOptions {
        gen_object_api: false,
        gen_only_files: None,
        gen_mutable: true,
        ..Default::default()
    };
    let code = generate_ts(schema, &opts);
    assert!(
        code.contains("mutate_hp"),
        "with --gen-mutable, should generate a mutate_hp method"
    );
    assert!(
        code.contains("mutate_mana"),
        "with --gen-mutable, should generate mutate_mana method"
    );
}

#[test]
fn gen_mutable_off_omits_mutate_methods() {
    let schema = "table Monster { hp:int; mana:short; } root_type Monster;";

    let opts = TsCodeGenOptions {
        gen_object_api: false,
        gen_only_files: None,
        gen_mutable: false,
        ..Default::default()
    };
    let code = generate_ts(schema, &opts);
    assert!(
        !code.contains("mutate_hp"),
        "without --gen-mutable, should not generate mutate_hp method"
    );
    assert!(
        !code.contains("mutate_mana"),
        "without --gen-mutable, should not generate mutate_mana method"
    );
}

#[test]
fn a_union_may_have_an_underlying_type_of_up_to_32_bits() {
    // Arrange
    let schema = "table A {} union U:int { A = 555 } table T { u:U; v:[U]; } root_type T;";

    // Act
    let code = generate_ts_default(schema);

    // Assert
    assert!(code.contains("A = 555"), "{code}");
    assert!(code.contains("readInt32("), "{code}");
    assert!(code.contains("addFieldInt32(0, uType"), "{code}");
}

/// The number is a `bigint`, which the enum of the union can't hold.
#[test]
fn a_union_with_an_underlying_type_of_64_bits_is_rejected() {
    // Arrange
    let source = "table A {} union U:long { A = 5 } table T { u:U; } root_type T;";
    let schema = flatc_rs_compiler::compile_single(source).unwrap().schema;

    // Act
    let result = generate_typescript(&schema, &TsCodeGenOptions::default(), "test");

    // Assert
    let error = result.unwrap_err().to_string();
    assert!(error.contains("underlying type of 64 bits"), "{error}");
}
