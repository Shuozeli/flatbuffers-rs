//! What the C# and Dart generators reject. Their output is compared with the
//! official one in `official_output_test.rs`.

use flatc_rs_compiler::codegen::{
    generate_flatc, CodeGenError, GeneratedFile, IdlOptions, Language,
};
use flatc_rs_compiler::compile_single;

fn generate(source: &str, language: Language) -> Result<Vec<GeneratedFile>, CodeGenError> {
    let schema = compile_single(source).unwrap().schema;
    generate_flatc(&schema, language, "test", &IdlOptions::default())
}

fn assert_unsupported(result: Result<Vec<GeneratedFile>, CodeGenError>, expected: &str) {
    match result {
        Err(CodeGenError::Unsupported(message)) => {
            assert!(message.contains(expected), "{message}");
        }
        Err(other) => panic!("unexpected error: {other}"),
        Ok(_) => panic!("the schema was accepted"),
    }
}

#[test]
fn dart_rejects_a_union_with_a_struct() {
    // Arrange
    let source = "struct S { x:int; } union U { S } table T { u:U; }";

    // Act
    let result = generate(source, Language::Dart);

    // Assert
    assert_unsupported(result, "only tables can be members");
}

#[test]
fn dart_imports_types_without_a_namespace_without_an_alias() {
    // Arrange
    let source = "table A { x:int; } namespace N; union U { A } table T { u:U; }";

    // Act
    let files = generate(source, Language::Dart).unwrap();

    // Assert
    let file = files
        .iter()
        .find(|file| file.path.ends_with("test_n_generated.dart"));
    let code = &file.unwrap().code;
    assert!(code.contains("import './test_generated.dart';"), "{code}");
    assert!(code.contains("return A.reader"), "{code}");
}

#[test]
fn csharp_finds_a_qualified_root_type() {
    // Arrange
    let source = "namespace A.B; table T { x:int; } namespace; root_type A.B.T;";

    // Act
    let files = generate(source, Language::CSharp).unwrap();

    // Assert
    assert!(files[0].code.contains("FinishTBuffer"));
}
