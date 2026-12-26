// The schema, JSON and evolution cases of upstream `tests/64bit/offset64_test.cpp`
// and `tests/union_underlying_type_test.cpp`, FlatBuffers v26.12.11.
// Copyright 2023 Google Inc., Apache License 2.0.

//! 64-bit offsets and vectors, and unions with an underlying type, in JSON and
//! in binary schemas. No Rust code can be generated for them.

use std::path::{Path, PathBuf};

use flatc_rs_compiler::schema::{resolved::ResolvedSchema, BaseType};
use flatc_rs_compiler::{
    bfbs::{deserialize_resolved_schema, serialize_schema, set_project_root},
    compile, compile_single,
    json::{binary_to_json, json_to_binary, parse_json_text, JsonError, JsonOptions},
    CompilerOptions,
};
use serde_json::{json, Value};

fn path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../testdata/upstream")
        .join(name)
}

fn load(name: &str) -> ResolvedSchema {
    compile(&[path(name)], &CompilerOptions::default())
        .unwrap()
        .schema
}

fn encode(schema: &ResolvedSchema, root: &str, value: &Value) -> Vec<u8> {
    json_to_binary(value, schema, root).unwrap()
}

fn decode(schema: &ResolvedSchema, root: &str, binary: &[u8]) -> Result<Value, JsonError> {
    binary_to_json(binary, schema, root, &JsonOptions::default())
}

fn u64_at(binary: &[u8], position: usize) -> u64 {
    u64::from_le_bytes(binary[position..position + 8].try_into().unwrap())
}

#[test]
fn json_with_64_bit_offsets_becomes_the_upstream_binary() {
    // Arrange
    let schema = load("64bit/test_64bit.fbs");
    let text = std::fs::read_to_string(path("64bit/test_64bit.json")).unwrap();
    let value = parse_json_text(&text, true).unwrap();

    // Act
    let binary = encode(&schema, "RootTable", &value);

    // Assert
    let upstream = std::fs::read(path("64bit/test_64bit.bin")).unwrap();
    assert_eq!(binary, upstream);
}

#[test]
fn the_upstream_binary_with_64_bit_offsets_becomes_its_json() {
    // Arrange
    let schema = load("64bit/test_64bit.fbs");
    let binary = std::fs::read(path("64bit/test_64bit.bin")).unwrap();

    // Act
    let value = decode(&schema, "RootTable", &binary).unwrap();

    // Assert
    let text = std::fs::read_to_string(path("64bit/test_64bit.json")).unwrap();
    assert_eq!(value, parse_json_text(&text, true).unwrap());
}

#[test]
fn a_nested_buffer_in_a_64_bit_vector_is_written_as_it_was_read() {
    // Arrange
    let schema = load("64bit/test_64bit.fbs");
    let value = json!({
        "near_string": "some near string",
        "nested_root": { "near_string": "nested: some near string" },
    });

    // Act
    let binary = encode(&schema, "RootTable", &value);

    // Assert
    assert_eq!(decode(&schema, "RootTable", &binary).unwrap(), value);
}

#[test]
fn a_table_may_have_many_tables_with_far_vectors() {
    // Arrange
    let schema = load("64bit/test_64bit.fbs");
    let wrappers: Vec<Value> = (0..20).map(|i| json!({ "vector": vec![i; i] })).collect();
    let value = json!({ "a": 5, "many_vectors": wrappers });

    // Act
    let binary = encode(&schema, "RootTable", &value);

    // Assert
    assert_eq!(decode(&schema, "RootTable", &binary).unwrap(), value);
}

/// The position of the elements of the only field, a `vector64`.
fn first_element(binary: &[u8]) -> usize {
    let table = u32::from_le_bytes(binary[..4].try_into().unwrap()) as usize;
    let field = table.next_multiple_of(8);
    let vector = [field, field + 8]
        .into_iter()
        .map(|field| field + u64_at(binary, field) as usize)
        .find(|vector| *vector < binary.len())
        .unwrap();
    vector + 8
}

/// Upstream leaves a gap between the length and the elements if the elements
/// end at a multiple of 4 that is none of 8.
#[test]
fn the_elements_of_a_64_bit_vector_follow_its_length() {
    let schema = compile_single("table T { v:[ubyte] (vector64); } root_type T;");
    let schema = schema.unwrap().schema;
    for count in 1..=16 {
        // Arrange
        let elements: Vec<usize> = (1..=count).collect();
        let value = json!({ "v": elements });

        // Act
        let binary = encode(&schema, "T", &value);

        // Assert
        assert_eq!(decode(&schema, "T", &binary).unwrap(), value, "{count}");
    }
}

#[test]
fn a_64_bit_vector_has_the_forced_alignment() {
    // Arrange
    let source = "table T { v:[ubyte] (vector64, force_align:32); } root_type T;";
    let schema = compile_single(source).unwrap().schema;

    // Act
    let binary = encode(&schema, "T", &json!({ "v": [1, 2, 3] }));

    // Assert
    let position = first_element(&binary);
    assert_eq!(binary[position..position + 3], [1, 2, 3]);
    assert_eq!(position % 32, 0);
}

#[test]
fn a_64_bit_length_beyond_the_buffer_is_rejected() {
    // Arrange
    let schema = compile_single("table T { v:[ubyte] (vector64); } root_type T;");
    let schema = schema.unwrap().schema;
    let mut binary = encode(&schema, "T", &json!({ "v": [1, 2, 3] }));
    let length = first_element(&binary) - 8;
    assert_eq!(u64_at(&binary, length), 3);
    binary[length..length + 8].copy_from_slice(&u64::MAX.to_le_bytes());

    // Act
    let result = decode(&schema, "T", &binary);

    // Assert
    assert!(result.is_err(), "{result:?}");
}

#[test]
fn old_data_is_read_with_a_schema_that_adds_a_64_bit_vector() {
    // Arrange
    let value = json!({ "a": 1234.0, "b": [1, 2, 3, 4] });
    let old = encode(&load("64bit/evolution/v1.fbs"), "v1.RootTable", &value);

    // Act
    let read = decode(&load("64bit/evolution/v2.fbs"), "v2.RootTable", &old);

    // Assert
    assert_eq!(read.unwrap(), value);
}

#[test]
fn data_with_a_64_bit_vector_is_read_with_an_old_schema() {
    // Arrange
    let value = json!({ "a": 1234.0, "b": [1, 2, 3, 4], "big_vector": [6, 7, 8, 9, 10] });
    let new = encode(&load("64bit/evolution/v2.fbs"), "v2.RootTable", &value);

    // Act
    let read = decode(&load("64bit/evolution/v1.fbs"), "v1.RootTable", &new);

    // Assert
    assert_eq!(read.unwrap(), json!({ "a": 1234.0, "b": [1, 2, 3, 4] }));
}

/// The schema with what a binary schema keeps: no positions in the source, and
/// the definitions by name.
fn from_binary(name: &str) -> (ResolvedSchema, ResolvedSchema) {
    let mut schema = load(name);
    set_project_root(&mut schema, None, false);
    let read = deserialize_resolved_schema(&serialize_schema(&schema).unwrap()).unwrap();
    (schema, read)
}

#[test]
fn a_binary_schema_keeps_64_bit_offsets_and_vectors() {
    // Act
    let (schema, read) = from_binary("64bit/test_64bit.fbs");

    // Assert
    let fields = |schema: &ResolvedSchema| {
        let root = &schema.objects[schema.root_table_index.unwrap()];
        let fields = root.fields.iter();
        fields
            .map(|f| (f.name.clone(), f.is_offset_64, f.type_.base_type))
            .collect::<Vec<_>>()
    };
    assert_eq!(fields(&read), fields(&schema));
    let binary = std::fs::read(path("64bit/test_64bit.bin")).unwrap();
    assert_eq!(
        decode(&read, "RootTable", &binary).unwrap(),
        decode(&schema, "RootTable", &binary).unwrap()
    );
}

#[test]
fn a_binary_schema_keeps_the_underlying_type_of_a_union() {
    // Act
    let (_, read) = from_binary("union_underlying_type_test.fbs");

    // Assert
    let union = read.enums.iter().find(|e| e.is_union).unwrap();
    assert_eq!(union.underlying_type.base_type, BaseType::BASE_TYPE_INT);
    let table = read.objects.iter().find(|o| o.name == "D").unwrap();
    let types: Vec<_> = table
        .fields
        .iter()
        .map(|field| (field.type_.base_type, field.type_.element_type))
        .collect();
    let vector = BaseType::BASE_TYPE_VECTOR;
    assert_eq!(
        types,
        [
            (BaseType::BASE_TYPE_INT, None),
            (BaseType::BASE_TYPE_UNION, None),
            (vector, Some(BaseType::BASE_TYPE_INT)),
            (vector, Some(BaseType::BASE_TYPE_UNION)),
        ]
    );
}

#[test]
fn unions_with_an_underlying_type_are_written_as_they_were_read() {
    // Arrange
    let schema = load("union_underlying_type_test.fbs");
    let value = json!({
        "test_union_type": "A",
        "test_union": { "a": 7 },
        "test_vector_of_union_type": ["C", "NONE", "B"],
        "test_vector_of_union": [{ "c": true }, null, { "b": "x" }],
    });

    // Act
    let binary = encode(&schema, "D", &value);

    // Assert
    assert_eq!(decode(&schema, "D", &binary).unwrap(), value);
    assert!(binary
        .windows(4)
        .any(|bytes| bytes == 555_u32.to_le_bytes()));
}

#[test]
fn the_type_of_a_union_has_any_width_and_sign() {
    for (underlying, value) in [
        ("byte", "-128"),
        ("ubyte", "255"),
        ("short", "-32768"),
        ("ushort", "65535"),
        ("int", "-2147483648"),
        ("uint", "4294967295"),
        ("long", "-9223372036854775808"),
        ("ulong", "9223372036854775807"),
    ] {
        // Arrange
        let source = format!(
            "table A {{ a:int; }} union U:{underlying} {{ A = {value} }}
             table T {{ u:U; v:[U]; }} root_type T;"
        );
        let schema = compile_single(&source).unwrap().schema;
        let value = json!({ "u_type": "A", "u": { "a": 7 }, "v_type": ["A"], "v": [{ "a": 8 }] });

        // Act
        let binary = encode(&schema, "T", &value);

        // Assert
        let read = decode(&schema, "T", &binary).unwrap();
        assert_eq!(read, value, "{underlying}");
    }
}
