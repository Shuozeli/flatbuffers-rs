//! Schema rules that matter mostly for generated C++ code.

use flatc_rs_compiler::compile_single;
use flatc_rs_compiler::schema::resolved::ResolvedSchema;

fn compile(source: &str) -> Result<ResolvedSchema, String> {
    compile_single(source)
        .map(|result| result.schema)
        .map_err(|error| error.to_string())
}

#[test]
fn several_flags_can_be_a_default() {
    // Arrange
    let source = "enum F : ubyte (bit_flags) { a, b, c } table T { f:F = \"a c\"; }";

    // Act
    let schema = compile(source).unwrap();

    // Assert
    assert_eq!(schema.objects[0].fields[0].default_integer, Some(5));
}

#[test]
fn an_unknown_flag_in_a_default_is_an_error() {
    // Arrange
    let source = "enum F : ubyte (bit_flags) { a, b } table T { f:F = \"a z\"; }";

    // Act
    let result = compile(source);

    // Assert
    assert!(result.unwrap_err().contains("unknown enum value: z"));
}

#[test]
fn an_array_can_be_a_key() {
    // Arrange
    let source = "struct S { k:[ubyte:4] (key); }";

    // Act
    let schema = compile(source).unwrap();

    // Assert
    assert!(schema.objects[0].fields[0].is_key);
}

#[test]
fn a_cpp_type_is_held_by_a_plain_pointer_by_default() {
    // Arrange
    let source = "table T { h:uint (hash:\"fnv1_32\", cpp_type:\"X\"); }";

    // Act
    let schema = compile(source).unwrap();

    // Assert
    let attributes = schema.objects[0].fields[0].attributes.as_ref().unwrap();
    assert_eq!(attributes.get("cpp_ptr_type"), Some("naked"));
}

#[test]
fn misplaced_attributes_are_errors() {
    // Arrange
    let fields = [
        ("v:[string] (shared)", "shared can only"),
        ("t:T (native_inline)", "'native_inline' can only"),
        ("i:uint (cpp_type:\"X\")", "cpp_type can only"),
        (
            "i:uint (native_custom_alloc:\"X\")",
            "native_custom_alloc can only",
        ),
    ];

    for (field, attribute) in fields {
        // Act
        let result = compile(&format!("table T {{ {field}; }}"));

        // Assert
        let error = result.unwrap_err();
        assert!(error.contains(attribute), "{field}: {error}");
    }
}

#[test]
fn a_root_type_can_have_a_namespace() {
    // Arrange
    let source = "namespace A.B; table T {} namespace C; root_type A.B.T;";

    // Act
    let schema = compile(source).unwrap();

    // Assert
    assert_eq!(schema.root_table_index, Some(0));
}
