//! Conversion of `.proto` files. Ported from upstream `tests/proto_test.cpp`,
//! FlatBuffers v26.12.11 (Apache-2.0).

use std::path::{Path, PathBuf};

use flatc_rs_compiler::{
    compile_single,
    proto::{convert_proto, ConvertedProto, IdGapAction, ParsedProto, ProtoError, ProtoOptions},
};

fn proto_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../testdata/upstream/prototest")
}

fn golden(name: &str) -> String {
    std::fs::read_to_string(proto_dir().join(name)).unwrap()
}

fn options() -> ProtoOptions {
    ProtoOptions {
        id_gaps: IdGapAction::Ignore,
        ..ProtoOptions::default()
    }
}

fn convert(file: &str, options: &ProtoOptions) -> Result<ConvertedProto, ProtoError> {
    convert_proto(&proto_dir().join(file), options)
}

fn convert_text(source: &str, options: &ProtoOptions) -> Result<ConvertedProto, ProtoError> {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("test.proto");
    std::fs::write(&path, source).unwrap();
    convert_proto(&path, options)
}

#[test]
fn every_combination_of_options_gives_the_golden_schema() {
    // Arrange: as in upstream's GenerateProtoGoldens.sh.
    let suffix = "test_namespace_suffix";
    let cases = [
        ("test_include", false, false, ""),
        ("test", true, false, ""),
        ("test_union_include", false, true, ""),
        ("test_union", true, true, ""),
        ("test_suffix", true, false, suffix),
        ("test_union_suffix", true, true, suffix),
    ];
    for (name, inline_imports, oneof_union, namespace_suffix) in cases {
        for (keep_ids, ending) in [(false, ""), (true, "_id")] {
            let options = ProtoOptions {
                inline_imports,
                oneof_union,
                keep_ids,
                namespace_suffix: namespace_suffix.to_string(),
                ..options()
            };

            // Act
            let converted = convert("test.proto", &options).unwrap();

            // Assert
            let file = format!("{name}{ending}.golden.fbs");
            assert_eq!(converted.schema, golden(&file), "{file}");
            assert!(converted.warnings.is_empty(), "{file}");
        }
    }
}

#[test]
fn a_converted_schema_compiles() {
    for oneof_union in [false, true] {
        for keep_ids in [false, true] {
            // Arrange
            let options = ProtoOptions {
                inline_imports: true,
                oneof_union,
                keep_ids,
                ..options()
            };
            let schema = convert("test.proto", &options).unwrap().schema;

            // Act
            let compiled = compile_single(&schema);

            // Assert
            assert!(compiled.is_ok(), "{oneof_union} {keep_ids}");
        }
    }
}

#[test]
fn unusable_field_ids_are_errors() {
    // Arrange
    let files = [
        ("non-positive-id.proto", "non positive number"),
        ("twice-id.proto", "an id twice"),
        ("use-reserved-id.proto", "reserved ids"),
    ];

    for (file, expected) in files {
        // Act
        let error = convert(file, &options()).unwrap_err().to_string();

        // Assert
        assert!(error.contains(expected), "{file}: {error}");
    }
}

#[test]
fn a_gap_between_field_ids_is_an_error_on_request() {
    // Arrange
    let options = ProtoOptions {
        id_gaps: IdGapAction::Fail,
        ..options()
    };

    // Act
    let error = convert("test.proto", &options).unwrap_err().to_string();

    // Assert
    assert!(error.contains("gap between ids"), "{error}");
}

#[test]
fn a_gap_between_field_ids_is_a_warning_by_default() {
    // Act
    let converted = convert("test.proto", &ProtoOptions::default()).unwrap();

    // Assert
    let expected = "Fields in struct ProtoMessage have gap between ids";
    assert!(converted.warnings.iter().any(|w| w == expected));
}

#[test]
fn a_missing_import_is_an_error() {
    // Act
    let result = convert_text("import \"missing.proto\";", &options());

    // Assert
    assert!(matches!(result, Err(ProtoError::Io { .. })));
}

#[test]
fn malformed_proto_files_are_errors() {
    // Arrange
    let nested = format!("{}{}", "message M {".repeat(200), "}".repeat(200));
    let sources = [
        "",
        "message M { int32 x; }",
        "message M { int32 a = 1;",
        "message M { X x = 1; }",
        "message M { int32 x = 1; int32 x = 2; }",
        "message M {} message M {}",
        "message M { reserved -1; }",
        "extend M { int32 x = 1; } message M {}",
        "enum E { A = 0; A = 1; }",
        "enum E { A = 2147483648; }",
        "option x = { a",
        &nested,
    ];

    for source in sources {
        // Act
        let result = convert_text(source, &options());

        // Assert
        assert!(result.is_err(), "{source}");
    }
}

#[test]
fn truncated_proto_files_do_not_panic() {
    // Arrange
    let source = golden("test.proto");

    // Act
    let ends = (0..source.len()).step_by(7);
    let failed = ends.filter(|&end| {
        let part = source.get(..end).unwrap_or_default();
        convert_text(part, &options()).is_err()
    });

    // Assert
    assert!(failed.count() > 0);
}

#[test]
fn an_enum_may_follow_the_field_that_uses_it() {
    // Arrange
    let source = r#"syntax = "proto3";
        package test.forward.enum;
        message TestMessage { MyEnum field = 1; enum MyEnum { A = 0; B = 1; } }"#;

    // Act
    let converted = convert_text(source, &options()).unwrap();

    // Assert
    assert!(converted
        .schema
        .contains("field:test.forward.enum.TestMessage_.MyEnum"));
}

#[test]
fn a_message_may_follow_the_fields_that_use_it() {
    // Arrange
    let source = r#"syntax = "proto3";
        package test.forward.msg;
        message TestMessage {
          NestedMsg field = 1;
          repeated NestedMsg items = 2;
          message NestedMsg { int32 x = 1; }
        }"#;

    // Act
    let converted = convert_text(source, &options()).unwrap();

    // Assert
    let name = "test.forward.msg.TestMessage_.NestedMsg";
    assert!(converted.schema.contains(&format!("field:{name}")));
    assert!(converted.schema.contains(&format!("items:[{name}]")));
}

#[test]
fn types_next_to_a_nested_message_are_found() {
    // Arrange
    let source = r#"syntax = "proto3";
        package test.sibling.scope;
        message Outer {
          enum SiblingEnum { A = 0; }
          message SiblingMessage { int32 x = 1; }
          message Consumer { SiblingEnum e = 1; SiblingMessage m = 2; }
        }"#;

    // Act
    let converted = convert_text(source, &options()).unwrap();

    // Assert
    let scope = "test.sibling.scope.Outer_";
    assert!(converted.schema.contains(&format!("e:{scope}.SiblingEnum")));
    assert!(converted
        .schema
        .contains(&format!("m:{scope}.SiblingMessage")));
}

#[test]
fn a_reserved_range_may_end_at_the_largest_id() {
    // Arrange
    let source = "message M { reserved 65530 to 65535; optional int32 a = 1; }";

    // Act
    let converted = convert_text(source, &options());

    // Assert
    assert!(converted.is_ok());
}

#[test]
fn the_definitions_of_a_file_can_be_listed() {
    // Arrange
    let source = b"package p; message M { E e = 1; repeated N n = 2; enum E { A = 0; } \
        message N { int32 x = 1; } }";

    // Act
    let proto = ParsedProto::parse(source, None, &options()).unwrap();

    // Assert
    let (tables, enums) = (proto.tables(), proto.enums());
    let message = tables
        .iter()
        .find(|table| table.full_name == "p.M")
        .unwrap();
    let [e, n] = &message.fields[..] else {
        panic!("{message:?}");
    };
    assert_eq!(enums[e.enumeration.unwrap()].full_name, "p.M.E");
    assert_eq!(tables[n.table.unwrap()].name, "N");
    assert!(n.is_repeated);
}
