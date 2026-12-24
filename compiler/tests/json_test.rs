//! Tests for JSON <-> binary conversion.

use flatc_rs_compiler::{
    compile_single,
    json::{
        binary_to_json, format_json_with_layout, json_to_binary, json_to_binary_with_opts,
        object_to_json, parse_json_text, EncoderOptions, JsonError, JsonLayout, JsonOptions,
        JsonTextOptions,
    },
};
use serde_json::{json, Value};
#[cfg(feature = "cli")]
use std::process::Command;

fn default_opts() -> JsonOptions {
    JsonOptions {
        strict_json: false,
        output_defaults: false,
        output_enum_identifiers: true,
        size_prefixed: false,
        raw_binary: false,
        ..JsonOptions::default()
    }
}

#[test]
fn official_json_fixture_is_compatible_in_both_directions() {
    // Arrange
    let schema_source = include_str!("../testdata/official_json_compat/schema.fbs");
    let input_source = include_str!("../testdata/official_json_compat/input.json");
    let official_binary = include_bytes!("../testdata/official_json_compat/official.bin");
    let official_json: Value = serde_json::from_str(include_str!(
        "../testdata/official_json_compat/official.json"
    ))
    .unwrap();
    let schema = compile_single(schema_source).unwrap().schema;
    let options = JsonOptions {
        output_defaults: true,
        ..default_opts()
    };

    // Act
    let decoded_official =
        binary_to_json(official_binary, &schema, "compat.Root", &options).unwrap();
    let parsed_input = parse_json_text(input_source, false).unwrap();
    let encoded_by_us = json_to_binary(&parsed_input, &schema, "compat.Root").unwrap();
    let decoded_by_us = binary_to_json(&encoded_by_us, &schema, "compat.Root", &options).unwrap();

    // Assert
    assert_eq!(decoded_official, official_json);
    assert_eq!(decoded_by_us, official_json);
}

/// The order of fields, the padding and the sharing of vtables, too.
#[test]
fn json_becomes_the_bytes_of_the_official_compiler() {
    // Arrange
    let schema_source = include_str!("../testdata/official_json_layout/schema.fbs");
    let input_source = include_str!("../testdata/official_json_layout/input.json");
    let schema = compile_single(schema_source).unwrap().schema;
    let root = schema.objects[schema.root_table_index.unwrap()].fully_qualified_name();
    let input = parse_json_text(input_source, false).unwrap();

    // Act
    let binary = json_to_binary(&input, &schema, &root).unwrap();

    // Assert
    assert_eq!(
        binary,
        include_bytes!("../testdata/official_json_layout/official.bin")
    );
}

// ---------------------------------------------------------------------------
// Round-trip: JSON -> binary -> JSON
// ---------------------------------------------------------------------------

#[test]
fn round_trip_simple_table() {
    let result = compile_single(
        "table Monster { name:string; hp:short = 100; mana:short = 150; }
         root_type Monster;",
    )
    .unwrap();

    let input = json!({
        "name": "Orc",
        "hp": 80,
        "mana": 200
    });

    let bin = json_to_binary(&input, &result.schema, "Monster").unwrap();
    let output = binary_to_json(&bin, &result.schema, "Monster", &default_opts()).unwrap();

    assert_eq!(output["name"], "Orc");
    assert_eq!(output["hp"], 80);
    assert_eq!(output["mana"], 200);
}

#[test]
fn round_trip_with_struct() {
    let result = compile_single(
        "struct Vec3 { x:float; y:float; z:float; }
         table Monster { name:string; pos:Vec3; }
         root_type Monster;",
    )
    .unwrap();

    let input = json!({
        "name": "Dragon",
        "pos": { "x": 1.0, "y": 2.0, "z": 3.0 }
    });

    let bin = json_to_binary(&input, &result.schema, "Monster").unwrap();
    let output = binary_to_json(&bin, &result.schema, "Monster", &default_opts()).unwrap();

    assert_eq!(output["name"], "Dragon");
    let pos = &output["pos"];
    assert_eq!(pos["x"], 1.0);
    assert_eq!(pos["y"], 2.0);
    assert_eq!(pos["z"], 3.0);
}

#[test]
fn round_trip_with_vector_of_scalars() {
    let result = compile_single(
        "table Stats { values:[int]; }
         root_type Stats;",
    )
    .unwrap();

    let input = json!({
        "values": [10, 20, 30, 40]
    });

    let bin = json_to_binary(&input, &result.schema, "Stats").unwrap();
    let output = binary_to_json(&bin, &result.schema, "Stats", &default_opts()).unwrap();

    assert_eq!(output["values"], json!([10, 20, 30, 40]));
}

#[test]
fn round_trip_with_vector_of_strings() {
    let result = compile_single(
        "table Names { items:[string]; }
         root_type Names;",
    )
    .unwrap();

    let input = json!({
        "items": ["Alice", "Bob", "Charlie"]
    });

    let bin = json_to_binary(&input, &result.schema, "Names").unwrap();
    let output = binary_to_json(&bin, &result.schema, "Names", &default_opts()).unwrap();

    assert_eq!(output["items"], json!(["Alice", "Bob", "Charlie"]));
}

#[test]
fn round_trip_with_nested_table() {
    let result = compile_single(
        "table Weapon { name:string; damage:int; }
         table Monster { name:string; weapon:Weapon; }
         root_type Monster;",
    )
    .unwrap();

    let input = json!({
        "name": "Orc",
        "weapon": { "name": "Axe", "damage": 15 }
    });

    let bin = json_to_binary(&input, &result.schema, "Monster").unwrap();
    let output = binary_to_json(&bin, &result.schema, "Monster", &default_opts()).unwrap();

    assert_eq!(output["name"], "Orc");
    assert_eq!(output["weapon"]["name"], "Axe");
    assert_eq!(output["weapon"]["damage"], 15);
}

#[test]
fn round_trip_with_vector_of_tables() {
    let result = compile_single(
        "table Item { name:string; count:int; }
         table Inventory { items:[Item]; }
         root_type Inventory;",
    )
    .unwrap();

    let input = json!({
        "items": [
            { "name": "Sword", "count": 1 },
            { "name": "Shield", "count": 2 }
        ]
    });

    let bin = json_to_binary(&input, &result.schema, "Inventory").unwrap();
    let output = binary_to_json(&bin, &result.schema, "Inventory", &default_opts()).unwrap();

    let items = output["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["name"], "Sword");
    assert_eq!(items[0]["count"], 1);
    assert_eq!(items[1]["name"], "Shield");
    assert_eq!(items[1]["count"], 2);
}

#[test]
fn round_trip_with_enum() {
    let result = compile_single(
        "enum Color:byte { Red = 0, Green = 1, Blue = 2 }
         table Monster { name:string; color:Color; }
         root_type Monster;",
    )
    .unwrap();

    // Enum as string name
    let input = json!({
        "name": "Goblin",
        "color": "Green"
    });

    let bin = json_to_binary(&input, &result.schema, "Monster").unwrap();
    let output = binary_to_json(&bin, &result.schema, "Monster", &default_opts()).unwrap();

    assert_eq!(output["name"], "Goblin");
    assert_eq!(output["color"], "Green");
}

#[test]
fn round_trip_with_enum_as_number() {
    let result = compile_single(
        "enum Color:byte { Red = 0, Green = 1, Blue = 2 }
         table Monster { name:string; color:Color; }
         root_type Monster;",
    )
    .unwrap();

    // Enum as integer
    let input = json!({
        "name": "Goblin",
        "color": 2
    });

    let bin = json_to_binary(&input, &result.schema, "Monster").unwrap();

    // With enum identifiers enabled, should output name
    let output = binary_to_json(&bin, &result.schema, "Monster", &default_opts()).unwrap();
    assert_eq!(output["color"], "Blue");

    // With enum identifiers disabled, should output number
    let mut opts = default_opts();
    opts.output_enum_identifiers = false;
    let output = binary_to_json(&bin, &result.schema, "Monster", &opts).unwrap();
    assert_eq!(output["color"], 2);
}

#[test]
fn round_trip_with_bool() {
    let result = compile_single(
        "table Config { enabled:bool; count:int; }
         root_type Config;",
    )
    .unwrap();

    let input = json!({
        "enabled": true,
        "count": 42
    });

    let bin = json_to_binary(&input, &result.schema, "Config").unwrap();
    let output = binary_to_json(&bin, &result.schema, "Config", &default_opts()).unwrap();

    assert_eq!(output["enabled"], true);
    assert_eq!(output["count"], 42);
}

#[test]
fn round_trip_with_vector_of_structs() {
    let result = compile_single(
        "struct Vec2 { x:float; y:float; }
         table Path { points:[Vec2]; }
         root_type Path;",
    )
    .unwrap();

    let input = json!({
        "points": [
            { "x": 1.0, "y": 2.0 },
            { "x": 3.0, "y": 4.0 }
        ]
    });

    let bin = json_to_binary(&input, &result.schema, "Path").unwrap();
    let output = binary_to_json(&bin, &result.schema, "Path", &default_opts()).unwrap();

    let points = output["points"].as_array().unwrap();
    assert_eq!(points.len(), 2);
    assert_eq!(points[0]["x"], 1.0);
    assert_eq!(points[0]["y"], 2.0);
    assert_eq!(points[1]["x"], 3.0);
    assert_eq!(points[1]["y"], 4.0);
}

#[test]
fn round_trip_sparse_table() {
    // Test that omitted fields remain absent (not output as default)
    let result = compile_single(
        "table Monster { name:string; hp:short = 100; mana:short = 150; }
         root_type Monster;",
    )
    .unwrap();

    let input = json!({
        "name": "Orc"
    });

    let bin = json_to_binary(&input, &result.schema, "Monster").unwrap();
    let output = binary_to_json(&bin, &result.schema, "Monster", &default_opts()).unwrap();

    assert_eq!(output["name"], "Orc");
    // hp and mana not present in binary, should not appear
    assert!(output.get("hp").is_none());
    assert!(output.get("mana").is_none());
}

#[test]
fn round_trip_with_defaults_option() {
    let result = compile_single(
        "table Monster { name:string; hp:short = 100; mana:short = 150; }
         root_type Monster;",
    )
    .unwrap();

    let input = json!({
        "name": "Orc"
    });

    let bin = json_to_binary(&input, &result.schema, "Monster").unwrap();

    let mut opts = default_opts();
    opts.output_defaults = true;
    let output = binary_to_json(&bin, &result.schema, "Monster", &opts).unwrap();

    assert_eq!(output["name"], "Orc");
    // With defaults enabled, missing fields should appear with default values
    assert_eq!(output["hp"], 100);
    assert_eq!(output["mana"], 150);
}

#[test]
fn a_float_default_has_the_precision_of_the_field() {
    // Arrange
    let schema = "table T { single:float = 2020038038; short:float = 0.1; \
                  double:double = 2020038038; } root_type T;";
    let schema = compile_single(schema).unwrap().schema;
    let binary = json_to_binary(&json!({}), &schema, "T").unwrap();
    let options = JsonOptions {
        output_defaults: true,
        ..default_opts()
    };

    // Act
    let output = binary_to_json(&binary, &schema, "T", &options).unwrap();

    // Assert
    let expected = json!({"single": 2020038000.0, "short": 0.1, "double": 2020038038.0});
    assert_eq!(output, expected);
}

#[test]
#[allow(clippy::approx_constant)]
fn round_trip_all_scalar_types() {
    let result = compile_single(
        "table AllScalars {
            f_bool:bool;
            f_byte:byte;
            f_ubyte:ubyte;
            f_short:short;
            f_ushort:ushort;
            f_int:int;
            f_uint:uint;
            f_long:long;
            f_ulong:ulong;
            f_float:float;
            f_double:double;
         }
         root_type AllScalars;",
    )
    .unwrap();

    let input = json!({
        "f_bool": true,
        "f_byte": -42,
        "f_ubyte": 200,
        "f_short": -1000,
        "f_ushort": 60000,
        "f_int": -100000,
        "f_uint": 3000000000u64,
        "f_long": -9000000000000i64,
        "f_ulong": 18000000000000000000u64,
        "f_float": 1.23,
        "f_double": 1.41
    });

    let bin = json_to_binary(&input, &result.schema, "AllScalars").unwrap();
    let output = binary_to_json(&bin, &result.schema, "AllScalars", &default_opts()).unwrap();

    assert_eq!(output["f_bool"], true);
    assert_eq!(output["f_byte"], -42);
    assert_eq!(output["f_ubyte"], 200);
    assert_eq!(output["f_short"], -1000);
    assert_eq!(output["f_ushort"], 60000);
    assert_eq!(output["f_int"], -100000);
    assert_eq!(output["f_uint"], 3000000000u64);
    assert_eq!(output["f_long"], -9000000000000i64);
    assert_eq!(output["f_ulong"], 18000000000000000000u64);

    // Float precision: f32 round-trip may lose precision
    let f = output["f_float"].as_f64().unwrap();
    assert!((f - 1.23).abs() < 0.001);

    let d = output["f_double"].as_f64().unwrap();
    assert!((d - 1.41).abs() < 1e-9);
}

#[test]
fn round_trip_union() {
    let result = compile_single(
        "table Sword { damage:int; }
         table Shield { defense:int; }
         union Equipment { Sword, Shield }
         table Hero { name:string; equipment:Equipment; }
         root_type Hero;",
    )
    .unwrap();

    let input = json!({
        "name": "Knight",
        "equipment_type": "Sword",
        "equipment": { "damage": 25 }
    });

    let bin = json_to_binary(&input, &result.schema, "Hero").unwrap();
    let output = binary_to_json(&bin, &result.schema, "Hero", &default_opts()).unwrap();

    assert_eq!(output["name"], "Knight");
    assert_eq!(output["equipment_type"], "Sword");
    assert_eq!(output["equipment"]["damage"], 25);
}

#[test]
fn null_values_are_treated_as_absent_and_optional_defaults_are_null() {
    // Arrange
    let result = compile_single(
        "table Root {
           maybe:int = null;
           child:Child;
           name:string;
           values:[int];
         }
         table Child { value:int; }
         root_type Root;",
    )
    .unwrap();
    let input = json!({
        "maybe": null,
        "child": null,
        "name": null,
        "values": null
    });

    // Act
    let bytes = json_to_binary(&input, &result.schema, "Root").unwrap();
    let without_defaults = binary_to_json(&bytes, &result.schema, "Root", &default_opts()).unwrap();
    let with_defaults = binary_to_json(
        &bytes,
        &result.schema,
        "Root",
        &JsonOptions {
            output_defaults: true,
            ..default_opts()
        },
    )
    .unwrap();
    let explicit_bytes = json_to_binary(&json!({"maybe": 0}), &result.schema, "Root").unwrap();
    let explicit =
        binary_to_json(&explicit_bytes, &result.schema, "Root", &default_opts()).unwrap();

    // Assert
    assert_eq!(without_defaults, json!({}));
    assert_eq!(with_defaults["maybe"], Value::Null);
    assert!(with_defaults.get("name").is_none());
    assert_eq!(explicit["maybe"], 0);
}

#[test]
fn empty_strings_and_vectors_remain_present() {
    // Arrange
    let result =
        compile_single("table Root { name:string; values:[int]; } root_type Root;").unwrap();
    let input = json!({"name": "", "values": []});

    // Act
    let bytes = json_to_binary(&input, &result.schema, "Root").unwrap();
    let output = binary_to_json(&bytes, &result.schema, "Root", &default_opts()).unwrap();

    // Assert
    assert_eq!(output, input);
}

#[test]
fn force_defaults_controls_equal_default_scalar_storage() {
    // Arrange
    let result = compile_single("table Root { count:int = 7; } root_type Root;").unwrap();
    let input = json!({"count": 7});

    // Act
    let omitted =
        json_to_binary_with_opts(&input, &result.schema, "Root", &EncoderOptions::default())
            .unwrap();
    let forced = json_to_binary_with_opts(
        &input,
        &result.schema,
        "Root",
        &EncoderOptions {
            force_defaults: true,
            ..EncoderOptions::default()
        },
    )
    .unwrap();
    let omitted_json = binary_to_json(&omitted, &result.schema, "Root", &default_opts()).unwrap();
    let forced_json = binary_to_json(&forced, &result.schema, "Root", &default_opts()).unwrap();

    // Assert
    assert!(omitted_json.get("count").is_none());
    assert_eq!(forced_json["count"], 7);
}

#[test]
fn fixed_arrays_of_scalars_enums_and_structs_round_trip() {
    // Arrange
    let result = compile_single(
        "enum Color:ubyte { Red, Green }
         struct Pair { x:int; y:int; }
         struct Arrays {
           values:[int:3];
           colors:[Color:2];
           pairs:[Pair:2];
         }
         table Root { arrays:Arrays; }
         root_type Root;",
    )
    .unwrap();
    let input = json!({
        "arrays": {
            "values": [1, 2, 3],
            "colors": ["Red", "Green"],
            "pairs": [{"x": 4, "y": 5}, {"x": 6, "y": 7}]
        }
    });

    // Act
    let bytes = json_to_binary(&input, &result.schema, "Root").unwrap();
    let output = binary_to_json(&bytes, &result.schema, "Root", &default_opts()).unwrap();

    // Assert
    assert_eq!(output, input);
}

#[test]
fn fixed_array_rejects_the_wrong_element_count() {
    // Arrange
    let result = compile_single(
        "struct Values { items:[int:3]; } table Root { values:Values; } root_type Root;",
    )
    .unwrap();

    // Act
    let error = json_to_binary(
        &json!({"values": {"items": [1, 2]}}),
        &result.schema,
        "Root",
    )
    .unwrap_err();

    // Assert
    assert!(matches!(
        error,
        JsonError::FixedArrayLength {
            expected: 3,
            actual: 2,
            ..
        }
    ));
}

#[test]
fn vector_of_enums_round_trips_names() {
    // Arrange
    let result = compile_single(
        "enum Color:ubyte { Red, Green } table Root { colors:[Color]; } root_type Root;",
    )
    .unwrap();
    let input = json!({"colors": ["Red", "Green"]});

    // Act
    let bytes = json_to_binary(&input, &result.schema, "Root").unwrap();
    let output = binary_to_json(&bytes, &result.schema, "Root", &default_opts()).unwrap();

    // Assert
    assert_eq!(output, input);
}

#[test]
fn vector_of_unions_round_trips_discriminants_and_values() {
    // Arrange
    let result = compile_single(
        "table Sword { damage:int; }
         table Shield { defense:int; }
         union Equipment { Sword, Shield }
         table Root { equipment:[Equipment]; }
         root_type Root;",
    )
    .unwrap();
    let input = json!({
        "equipment_type": ["Sword", "Shield"],
        "equipment": [{"damage": 10}, {"defense": 20}]
    });

    // Act
    let bytes = json_to_binary(&input, &result.schema, "Root").unwrap();
    let output = binary_to_json(&bytes, &result.schema, "Root", &default_opts()).unwrap();

    // Assert
    assert_eq!(output, input);
}

#[test]
fn special_float_tokens_are_accepted_in_relaxed_text() {
    // Arrange
    let result = compile_single(
        "table Root { nan_value:double; positive:double; negative:double; } root_type Root;",
    )
    .unwrap();
    let input =
        parse_json_text("{ nan_value: nan, positive: inf, negative: -inf }", false).unwrap();

    // Act
    let encoded = json_to_binary(&input, &result.schema, "Root").unwrap();
    let decoded = binary_to_json(&encoded, &result.schema, "Root", &default_opts()).unwrap();
    let reencoded = json_to_binary(&decoded, &result.schema, "Root");

    // Assert
    assert_eq!(decoded["nan_value"], "nan");
    assert_eq!(decoded["positive"], "inf");
    assert_eq!(decoded["negative"], "-inf");
    assert!(reencoded.is_ok());
}

#[test]
fn required_field_rejects_missing_and_null_values() {
    // Arrange
    let result = compile_single("table Root { name:string (required); } root_type Root;").unwrap();

    // Act
    let missing = json_to_binary(&json!({}), &result.schema, "Root");
    let null = json_to_binary(&json!({"name": null}), &result.schema, "Root");

    // Assert
    assert!(matches!(
        missing,
        Err(JsonError::MissingRequiredField { .. })
    ));
    assert!(matches!(null, Err(JsonError::MissingRequiredField { .. })));
}

// ---------------------------------------------------------------------------
// Cross-compat: read C++ flatc binary data
// ---------------------------------------------------------------------------

#[test]
fn decode_cpp_monsterdata() {
    // The official monsterdata_test.mon is built by C++ flatc
    let mon_path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../original-flatc/tests/monsterdata_test.mon"
    );
    let schema_path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../testdata/reference/schemas/monster_test.fbs"
    );
    let include_dir = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../testdata/reference/schemas/include_test"
    );

    let buf = match std::fs::read(mon_path) {
        Ok(b) => b,
        Err(_) => {
            eprintln!("skipping decode_cpp_monsterdata: monsterdata_test.mon not found");
            return;
        }
    };

    let schema_file = std::path::PathBuf::from(schema_path);
    let opts = flatc_rs_compiler::CompilerOptions {
        include_paths: vec![
            schema_file.parent().unwrap().to_path_buf(),
            std::path::PathBuf::from(include_dir),
        ],
    };
    let result = flatc_rs_compiler::compile(&[schema_file], &opts).unwrap();

    // The schema has two "Monster" objects (MyGame.Example2.Monster and
    // MyGame.Example.Monster), so use the declared root's FQN.
    assert!(result.schema.root_table_index.is_some());
    let root_idx = result.schema.root_table_index.unwrap();
    let root_obj = &result.schema.objects[root_idx];
    let root_name = root_obj.fully_qualified_name();
    assert!(
        root_obj.fields.len() > 5,
        "root Monster should have many fields"
    );

    let json_val = binary_to_json(&buf, &result.schema, &root_name, &default_opts()).unwrap();

    // Verify key fields match the known monsterdata_test values
    assert_eq!(json_val["name"], "MyMonster");
    assert_eq!(json_val["hp"], 80);
    // mana=150 is the default value and not stored in the binary,
    // so it won't appear without output_defaults

    // pos struct
    let pos = &json_val["pos"];
    assert_eq!(pos["x"], 1.0);
    assert_eq!(pos["y"], 2.0);
    assert_eq!(pos["z"], 3.0);

    // inventory vector (byte vector)
    let inv = json_val["inventory"].as_array().unwrap();
    assert_eq!(inv.len(), 5);
    assert_eq!(inv[0], 0);
    assert_eq!(inv[1], 1);
    assert_eq!(inv[2], 2);
    assert_eq!(inv[3], 3);
    assert_eq!(inv[4], 4);

    // testarrayofstring
    let strings = json_val["testarrayofstring"].as_array().unwrap();
    assert!(strings.len() >= 2);
    assert_eq!(strings[0], "test1");
    assert_eq!(strings[1], "test2");
}

// ---------------------------------------------------------------------------
// Error cases
// ---------------------------------------------------------------------------

#[test]
fn decode_empty_buffer_fails() {
    let result = compile_single("table Monster { name:string; } root_type Monster;").unwrap();

    let err = binary_to_json(&[], &result.schema, "Monster", &default_opts());
    assert!(err.is_err());
}

#[test]
fn file_identifier_is_validated_unless_raw_binary_is_enabled() {
    // Arrange
    let result =
        compile_single("table Root { value:int; } root_type Root; file_identifier \"TEST\";")
            .unwrap();
    let valid = json_to_binary(&json!({"value": 1}), &result.schema, "Root").unwrap();
    let mut invalid = valid.clone();
    invalid[4..8].copy_from_slice(b"FAIL");

    // Act
    let valid_result = binary_to_json(&valid, &result.schema, "Root", &default_opts());
    let invalid_result = binary_to_json(&invalid, &result.schema, "Root", &default_opts());
    let raw_result = binary_to_json(
        &invalid,
        &result.schema,
        "Root",
        &JsonOptions {
            raw_binary: true,
            ..default_opts()
        },
    );

    // Assert
    assert!(valid_result.is_ok());
    assert!(matches!(
        invalid_result,
        Err(JsonError::FileIdentifierMismatch { .. })
    ));
    assert!(raw_result.is_ok());
}

fn read_u16_at(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap())
}

fn read_u32_at(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn table_field_position(bytes: &[u8], field_id: usize) -> usize {
    let root = read_u32_at(bytes, 0) as usize;
    let vtable_distance = i32::from_le_bytes(bytes[root..root + 4].try_into().unwrap());
    let vtable = root - usize::try_from(vtable_distance).unwrap();
    let field_offset = read_u16_at(bytes, vtable + 4 + field_id * 2) as usize;
    root + field_offset
}

fn corrupt_vector_count(bytes: &mut [u8], field_id: usize) {
    let field_position = table_field_position(bytes, field_id);
    let vector = field_position + read_u32_at(bytes, field_position) as usize;
    bytes[vector..vector + 4].copy_from_slice(&u32::MAX.to_le_bytes());
}

#[test]
fn malformed_root_and_offset_targets_are_rejected() {
    // Arrange
    let result = compile_single(
        "table Child { value:int; }
         table Root { name:string; child:Child; }
         root_type Root;",
    )
    .unwrap();
    let input = json!({"name": "value", "child": {"value": 1}});
    let valid = json_to_binary(&input, &result.schema, "Root").unwrap();
    let mut invalid_root = valid.clone();
    invalid_root[0..4].copy_from_slice(&u32::MAX.to_le_bytes());
    let mut invalid_string = valid.clone();
    let string_position = table_field_position(&invalid_string, 0);
    invalid_string[string_position..string_position + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    let mut invalid_table = valid;
    let table_position = table_field_position(&invalid_table, 1);
    invalid_table[table_position..table_position + 4].copy_from_slice(&u32::MAX.to_le_bytes());

    // Act
    let invalid_root_result =
        binary_to_json(&invalid_root, &result.schema, "Root", &default_opts());
    let invalid_string_result =
        binary_to_json(&invalid_string, &result.schema, "Root", &default_opts());
    let invalid_table_result =
        binary_to_json(&invalid_table, &result.schema, "Root", &default_opts());

    // Assert
    assert!(invalid_root_result.is_err());
    assert!(invalid_string_result.is_err());
    assert!(invalid_table_result.is_err());
}

#[test]
fn malformed_vector_counts_are_rejected_before_allocation() {
    // Arrange
    let cases = [
        (
            "scalar",
            "table Root { values:[int]; } root_type Root;",
            json!({ "values": [] }),
            0,
        ),
        (
            "string",
            "table Root { values:[string]; } root_type Root;",
            json!({ "values": [] }),
            0,
        ),
        (
            "table",
            "table Child { value:int; } table Root { values:[Child]; } root_type Root;",
            json!({ "values": [] }),
            0,
        ),
        (
            "struct",
            "struct Child { value:int; } table Root { values:[Child]; } root_type Root;",
            json!({ "values": [] }),
            0,
        ),
        (
            "union",
            "table Child { value:int; } union Item { Child } table Root { values:[Item]; } root_type Root;",
            json!({ "values_type": [], "values": [] }),
            1,
        ),
    ];

    // Act / Assert
    for (name, source, input, field_id) in cases {
        let result = compile_single(source).unwrap();
        let mut bytes = json_to_binary(&input, &result.schema, "Root").unwrap();
        corrupt_vector_count(&mut bytes, field_id);

        let error = binary_to_json(&bytes, &result.schema, "Root", &default_opts());
        assert!(
            matches!(
                error,
                Err(JsonError::OutOfBounds { .. }
                    | JsonError::ArithmeticOverflow { .. }
                    | JsonError::UnionVectorLengthMismatch { .. })
            ),
            "{name} vector did not fail structural validation: {error:?}"
        );
    }
}

#[test]
fn vector_element_limit_is_configurable() {
    // Arrange
    let result = compile_single("table Root { values:[int]; } root_type Root;").unwrap();
    let bytes = json_to_binary(&json!({ "values": [1, 2, 3] }), &result.schema, "Root").unwrap();
    let options = JsonOptions {
        max_vector_elements: 2,
        ..default_opts()
    };

    // Act
    let error = binary_to_json(&bytes, &result.schema, "Root", &options);

    // Assert
    assert!(matches!(
        error,
        Err(JsonError::VectorElementLimitExceeded { count: 3, max: 2 })
    ));
}

#[test]
fn valid_large_vector_still_decodes() {
    // Arrange
    const ELEMENT_COUNT: usize = 100_000;
    let result = compile_single("table Root { values:[uint]; } root_type Root;").unwrap();
    let values: Vec<u32> = (0..ELEMENT_COUNT as u32).collect();
    let bytes = json_to_binary(&json!({ "values": values }), &result.schema, "Root").unwrap();

    // Act
    let decoded = binary_to_json(&bytes, &result.schema, "Root", &default_opts()).unwrap();

    // Assert
    assert_eq!(decoded["values"].as_array().unwrap().len(), ELEMENT_COUNT);
}

#[test]
fn encode_wrong_root_type_fails() {
    let result = compile_single("table Monster { name:string; } root_type Monster;").unwrap();

    let input = json!({"name": "test"});
    let err = json_to_binary(&input, &result.schema, "NonExistent");
    assert!(err.is_err());
}

#[test]
fn namespaced_roots_require_an_fqn_when_the_short_name_is_ambiguous() {
    let result = compile_single(
        "namespace A.Nested; table Root { a:int; } namespace B; table Root { b:string; }",
    )
    .unwrap();

    let a_binary = json_to_binary(&json!({ "a": 7 }), &result.schema, "A.Nested.Root").unwrap();
    let b_binary = json_to_binary(&json!({ "b": "value" }), &result.schema, "B.Root").unwrap();
    let a_json =
        binary_to_json(&a_binary, &result.schema, "A.Nested.Root", &default_opts()).unwrap();
    let b_json = binary_to_json(&b_binary, &result.schema, "B.Root", &default_opts()).unwrap();

    assert_eq!(a_json["a"], 7);
    assert_eq!(b_json["b"], "value");
    for error in [
        json_to_binary(&json!({ "a": 7 }), &result.schema, "Root").unwrap_err(),
        binary_to_json(&a_binary, &result.schema, "Root", &default_opts()).unwrap_err(),
    ] {
        assert!(matches!(
            error,
            JsonError::AmbiguousRootType {
                ref name,
                ref candidates,
            } if name == "Root"
                && candidates == &["A.Nested.Root".to_string(), "B.Root".to_string()]
        ));
    }
}

#[test]
#[cfg(feature = "cli")]
fn cli_uses_declared_root_fqn_but_rejects_an_explicit_ambiguous_short_name() {
    let tmp = tempfile::tempdir().unwrap();
    let schema = tmp.path().join("namespaced.fbs");
    let input_a = tmp.path().join("a.json");
    let input_b = tmp.path().join("b.json");
    std::fs::write(
        &schema,
        "namespace A; table Root { a:int; } root_type Root; namespace B; table Root { b:string; }",
    )
    .unwrap();
    std::fs::write(&input_a, r#"{"a":7}"#).unwrap();
    std::fs::write(&input_b, r#"{"b":"value"}"#).unwrap();

    let declared = Command::new(env!("CARGO_BIN_EXE_flatc"))
        .arg("-b")
        .arg("-o")
        .arg(tmp.path().join("declared"))
        .arg(&schema)
        .arg("--")
        .arg(&input_a)
        .output()
        .unwrap();
    let ambiguous = Command::new(env!("CARGO_BIN_EXE_flatc"))
        .arg("-b")
        .arg("--root-type")
        .arg("Root")
        .arg("-o")
        .arg(tmp.path().join("ambiguous"))
        .arg(&schema)
        .arg("--")
        .arg(&input_a)
        .output()
        .unwrap();
    let explicit = Command::new(env!("CARGO_BIN_EXE_flatc"))
        .arg("-b")
        .arg("--root-type")
        .arg("B.Root")
        .arg("-o")
        .arg(tmp.path().join("explicit"))
        .arg(&schema)
        .arg("--")
        .arg(&input_b)
        .output()
        .unwrap();

    assert!(
        declared.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&declared.stderr)
    );
    assert!(!ambiguous.status.success());
    let stderr = String::from_utf8_lossy(&ambiguous.stderr);
    assert!(stderr.contains("ambiguous"), "stderr: {stderr}");
    assert!(stderr.contains("A.Root"), "stderr: {stderr}");
    assert!(stderr.contains("B.Root"), "stderr: {stderr}");
    assert!(
        explicit.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&explicit.stderr)
    );
}

#[test]
#[cfg(feature = "cli")]
fn cli_round_trips_relaxed_and_strict_json_with_file_identifier() {
    // Arrange
    let tmp = tempfile::tempdir().unwrap();
    let schema = tmp.path().join("schema.fbs");
    let input = tmp.path().join("data.json");
    let encoded_dir = tmp.path().join("encoded");
    let relaxed_dir = tmp.path().join("relaxed");
    let strict_dir = tmp.path().join("strict");
    std::fs::write(
        &schema,
        "enum Color:ubyte { Red, Green }
         table Root { name:string; color:Color; values:[int]; }
         root_type Root;
         file_identifier \"TEST\";",
    )
    .unwrap();
    std::fs::write(
        &input,
        "{ // fixture\n name: \"hero\", color: Green, values: [1, 2,], }",
    )
    .unwrap();

    // Act
    let encoded = Command::new(env!("CARGO_BIN_EXE_flatc"))
        .args(["-b", "-o"])
        .arg(&encoded_dir)
        .arg(&schema)
        .arg("--")
        .arg(&input)
        .output()
        .unwrap();
    let binary = encoded_dir.join("data.bin");
    let relaxed = Command::new(env!("CARGO_BIN_EXE_flatc"))
        .args(["-t", "-o"])
        .arg(&relaxed_dir)
        .arg(&schema)
        .arg("--")
        .arg(&binary)
        .output()
        .unwrap();
    let strict = Command::new(env!("CARGO_BIN_EXE_flatc"))
        .args(["-t", "--strict-json", "-o"])
        .arg(&strict_dir)
        .arg(&schema)
        .arg("--")
        .arg(&binary)
        .output()
        .unwrap();
    let strict_input = Command::new(env!("CARGO_BIN_EXE_flatc"))
        .args(["-b", "--strict-json", "-o"])
        .arg(tmp.path().join("strict-input"))
        .arg(&schema)
        .arg("--")
        .arg(&input)
        .output()
        .unwrap();

    // Assert
    assert!(
        encoded.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&encoded.stderr)
    );
    assert!(relaxed.status.success());
    assert!(strict.status.success());
    assert!(!strict_input.status.success());
    let bytes = std::fs::read(binary).unwrap();
    assert_eq!(&bytes[4..8], b"TEST");
    let relaxed_text = std::fs::read_to_string(relaxed_dir.join("data.json")).unwrap();
    assert!(relaxed_text.contains("name: \"hero\""));
    assert!(relaxed_text.contains("color: \"Green\""));
    let strict_text = std::fs::read_to_string(strict_dir.join("data.json")).unwrap();
    let strict_value: Value = serde_json::from_str(&strict_text).unwrap();
    assert_eq!(strict_value["values"], json!([1, 2]));
}

#[test]
fn encode_wrong_json_type_fails() {
    let result = compile_single("table Monster { name:string; } root_type Monster;").unwrap();

    let input = json!("not an object");
    let err = json_to_binary(&input, &result.schema, "Monster");
    assert!(err.is_err());
}

fn integer_schema() -> flatc_rs_compiler::ResolvedSchema {
    compile_single(
        "table Scalars {
            b:byte;
            ub:ubyte;
            s:short;
            us:ushort;
            i:int;
            ui:uint;
            l:long;
            ul:ulong;
         }
         root_type Scalars;",
    )
    .unwrap()
    .schema
}

fn assert_integer_accepted(schema: &flatc_rs_compiler::ResolvedSchema, field: &str, value: Value) {
    // Arrange
    let input = json!({ field: value });

    // Act
    let result = json_to_binary(&input, schema, "Scalars");

    // Assert
    assert!(result.is_ok(), "{field} rejected {}", input[field]);
}

fn assert_integer_rejected(schema: &flatc_rs_compiler::ResolvedSchema, field: &str, value: Value) {
    // Arrange
    let expected_value = value.to_string();
    let input = json!({ field: value });

    // Act
    let error = json_to_binary(&input, schema, "Scalars").unwrap_err();

    // Assert
    match error {
        JsonError::NumberOutOfRange {
            field_name, value, ..
        } => {
            assert_eq!(field_name, field);
            assert_eq!(value, expected_value);
        }
        other => panic!("expected NumberOutOfRange for {field}, got {other}"),
    }
}

#[test]
fn integer_scalar_boundaries_are_checked_without_narrowing() {
    // Arrange
    let schema = integer_schema();
    let below_i64: Value = serde_json::from_str("-9223372036854775809").unwrap();
    let above_u64: Value = serde_json::from_str("18446744073709551616").unwrap();
    let cases = [
        ("b", json!(-128), json!(127), json!(-129), json!(128)),
        ("ub", json!(0), json!(255), json!(-1), json!(256)),
        (
            "s",
            json!(-32768),
            json!(32767),
            json!(-32769),
            json!(32768),
        ),
        ("us", json!(0), json!(65535), json!(-1), json!(65536)),
        (
            "i",
            json!(-2147483648i64),
            json!(2147483647i64),
            json!(-2147483649i64),
            json!(2147483648u64),
        ),
        (
            "ui",
            json!(0),
            json!(4294967295u64),
            json!(-1),
            json!(4294967296u64),
        ),
        (
            "l",
            json!(i64::MIN),
            json!(i64::MAX),
            below_i64,
            json!(9223372036854775808u64),
        ),
        ("ul", json!(0), json!(u64::MAX), json!(-1), above_u64),
    ];

    // Act / Assert
    for (field, min, max, below, above) in cases {
        assert_integer_accepted(&schema, field, min);
        assert_integer_accepted(&schema, field, max);
        assert_integer_accepted(&schema, field, json!(1.0));
        assert_integer_rejected(&schema, field, below);
        assert_integer_rejected(&schema, field, above);
        assert_integer_rejected(&schema, field, json!(1.5));
    }
    assert_integer_accepted(&schema, "i", json!(1e3));
    assert_integer_rejected(&schema, "l", json!(9007199254740993.0));
}

#[test]
fn numeric_enum_values_use_the_underlying_integer_range() {
    // Arrange
    let result = compile_single(
        "enum EB:byte { Zero = 0 }
         enum EUB:ubyte { Zero = 0 }
         enum ES:short { Zero = 0 }
         enum EUS:ushort { Zero = 0 }
         enum EI:int { Zero = 0 }
         enum EUI:uint { Zero = 0 }
         enum EL:long { Zero = 0 }
         enum EUL:ulong { Zero = 0 }
         table Enums { b:EB; ub:EUB; s:ES; us:EUS; i:EI; ui:EUI; l:EL; ul:EUL; }
         root_type Enums;",
    )
    .unwrap();
    let accepted = json!({
        "b": 127,
        "ub": 255,
        "s": 32767,
        "us": 65535,
        "i": 2147483647,
        "ui": 4294967295u64,
        "l": i64::MAX,
        "ul": u64::MAX
    });

    // Act
    let encoded = json_to_binary(&accepted, &result.schema, "Enums");

    // Assert
    assert!(encoded.is_ok());
    for (field, value) in [
        ("b", json!(128)),
        ("ub", json!(256)),
        ("s", json!(32768)),
        ("us", json!(65536)),
        ("i", json!(2147483648u64)),
        ("ui", json!(4294967296u64)),
        ("l", json!(9223372036854775808u64)),
        ("ul", json!(-1)),
    ] {
        let error = json_to_binary(&json!({ field: value }), &result.schema, "Enums");
        assert!(
            matches!(error, Err(JsonError::NumberOutOfRange { .. })),
            "enum field {field} did not enforce its underlying range"
        );
    }
    let fractional = json_to_binary(&json!({ "b": 1.5 }), &result.schema, "Enums");
    assert!(matches!(
        fractional,
        Err(JsonError::NumberOutOfRange { .. })
    ));
}

#[test]
fn numeric_union_discriminants_are_checked() {
    // Arrange
    let result = compile_single(
        "table Payload { value:int; }
         union Choice { Payload }
         table Root { choice:Choice; }
         root_type Root;",
    )
    .unwrap();

    // Act
    let too_large = json_to_binary(
        &json!({ "choice_type": 256, "choice": { "value": 1 } }),
        &result.schema,
        "Root",
    );
    let fractional = json_to_binary(
        &json!({ "choice_type": 1.5, "choice": { "value": 1 } }),
        &result.schema,
        "Root",
    );

    // Assert
    assert!(matches!(too_large, Err(JsonError::NumberOutOfRange { .. })));
    assert!(matches!(
        fractional,
        Err(JsonError::NumberOutOfRange { .. })
    ));
}

#[test]
#[cfg(feature = "cli")]
fn cli_reports_the_out_of_range_field_and_value() {
    // Arrange
    let tmp = tempfile::tempdir().unwrap();
    let schema = tmp.path().join("scalars.fbs");
    let input = tmp.path().join("invalid.json");
    std::fs::write(&schema, "table Scalars { b:byte; } root_type Scalars;").unwrap();
    std::fs::write(&input, r#"{"b":128}"#).unwrap();

    // Act
    let output = Command::new(env!("CARGO_BIN_EXE_flatc"))
        .arg("-b")
        .arg("-o")
        .arg(tmp.path().join("out"))
        .arg(&schema)
        .arg("--")
        .arg(&input)
        .output()
        .unwrap();

    // Assert
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("field 'b'"), "stderr: {stderr}");
    assert!(stderr.contains("128"), "stderr: {stderr}");
}

// ---------------------------------------------------------------------------
// --unknown-json flag tests
// ---------------------------------------------------------------------------

#[test]
fn unknown_json_field_errors_by_default() {
    let result =
        compile_single("table Monster { name:string; hp:int; } root_type Monster;").unwrap();

    let input = json!({
        "name": "Orc",
        "hp": 100,
        "unknown_field": 42
    });

    // Default: strict mode should error on unknown fields
    let err = json_to_binary(&input, &result.schema, "Monster");
    assert!(err.is_err());
    let err_msg = format!("{}", err.unwrap_err());
    assert!(
        err_msg.contains("unknown_field"),
        "error should mention the unknown field name"
    );
}

#[test]
fn unknown_json_field_skipped_with_flag() {
    let result =
        compile_single("table Monster { name:string; hp:int; } root_type Monster;").unwrap();

    let input = json!({
        "name": "Orc",
        "hp": 100,
        "unknown_field": 42,
        "another_unknown": "ignored"
    });

    // With unknown_json=true, unknown fields should be silently skipped
    let opts = EncoderOptions {
        unknown_json: true,
        ..Default::default()
    };
    let bin = json_to_binary_with_opts(&input, &result.schema, "Monster", &opts).unwrap();
    let output = binary_to_json(&bin, &result.schema, "Monster", &default_opts()).unwrap();

    assert_eq!(output["name"], "Orc");
    assert_eq!(output["hp"], 100);
    // Unknown fields should not appear in round-tripped output
    assert!(output.get("unknown_field").is_none());
    assert!(output.get("another_unknown").is_none());
}

// ---------------------------------------------------------------------------
// --size-prefixed flag tests
// ---------------------------------------------------------------------------

#[test]
fn size_prefixed_binary_decode() {
    let result =
        compile_single("table Monster { name:string; hp:int; } root_type Monster;").unwrap();

    let input = json!({
        "name": "Dragon",
        "hp": 200
    });

    // Encode to binary (not size-prefixed)
    let bin = json_to_binary(&input, &result.schema, "Monster").unwrap();

    // Create a size-prefixed version: 4-byte little-endian length + binary
    let len = bin.len() as u32;
    let mut prefixed = len.to_le_bytes().to_vec();
    prefixed.extend_from_slice(&bin);

    // Decode with size_prefixed=true
    let mut opts = default_opts();
    opts.size_prefixed = true;
    let output = binary_to_json(&prefixed, &result.schema, "Monster", &opts).unwrap();

    assert_eq!(output["name"], "Dragon");
    assert_eq!(output["hp"], 200);
}

#[test]
fn size_prefixed_binary_encode() {
    // Arrange
    let schema = compile_single("table T { x:long; } root_type T; file_identifier \"ABCD\";")
        .unwrap()
        .schema;
    let options = EncoderOptions {
        size_prefixed: true,
        ..EncoderOptions::default()
    };

    // Act
    let buffer = json_to_binary_with_opts(&json!({ "x": 5 }), &schema, "T", &options).unwrap();

    // Assert
    let size = u32::from_le_bytes(buffer[..4].try_into().unwrap());
    assert_eq!(size as usize, buffer.len() - 4);
    assert_eq!(&buffer[8..12], b"ABCD");
    assert_eq!(buffer.len() % 8, 0);
    let mut options = default_opts();
    options.size_prefixed = true;
    let value = binary_to_json(&buffer, &schema, "T", &options).unwrap();
    assert_eq!(value, json!({ "x": 5 }));
}

#[test]
fn size_prefixed_false_rejects_prefixed_binary() {
    let result =
        compile_single("table Monster { name:string; hp:int; } root_type Monster;").unwrap();

    let input = json!({ "name": "Orc", "hp": 50 });
    let bin = json_to_binary(&input, &result.schema, "Monster").unwrap();

    // Size-prefixed binary read without the flag should fail or produce wrong data
    let len = bin.len() as u32;
    let mut prefixed = len.to_le_bytes().to_vec();
    prefixed.extend_from_slice(&bin);

    // Without size_prefixed, the decoder reads from offset 0 which is the length bytes,
    // treating them as the root offset -- this should produce garbage or error
    let result_decode = binary_to_json(&prefixed, &result.schema, "Monster", &default_opts());
    // Either it errors or produces incorrect data (not "Orc")
    match result_decode {
        Err(_) => {} // expected
        Ok(val) => assert_ne!(
            val["name"], "Orc",
            "should not correctly decode without size_prefixed flag"
        ),
    }
}

/// A table start aligned only to 4 puts an 8-byte scalar at `4 mod 8`, and the
/// official runtime then rejects the entire buffer:
///
///     Type `u64` at position 20 is unaligned.
///
/// Field offsets inside a table are multiples of each field's alignment
/// *relative to the table start*, so the table start itself has to be aligned
/// to the widest field it holds.
#[test]
fn eight_byte_fields_land_on_eight_byte_boundaries() {
    // A leading ubyte is what shifts the table start off 8 in practice.
    let cases: &[(&str, &str, &str)] = &[
        ("lone u64", "table Root { a: uint64; }", r#"{"a":1}"#),
        (
            "ubyte then u64",
            "table Root { p: ubyte; a: uint64; }",
            r#"{"p":1,"a":1234567890123}"#,
        ),
        (
            "three ubytes then u64",
            "table Root { p: ubyte; q: ubyte; r: ubyte; a: uint64; }",
            r#"{"p":1,"q":2,"r":3,"a":1234567890123}"#,
        ),
        (
            "string then double",
            "table Root { s: string; d: double; }",
            r#"{"s":"seven77","d":2.5}"#,
        ),
        (
            "double then long",
            "table Root { d: double; n: int64; }",
            r#"{"d":2.5,"n":-7}"#,
        ),
    ];

    for (name, decls, json) in cases {
        let source = format!("{decls}\nroot_type Root;");
        let schema = compile_single(&source).unwrap().schema;
        let parsed = parse_json_text(json, false).unwrap();
        let bin = json_to_binary(&parsed, &schema, "Root").unwrap();

        let root = u32::from_le_bytes(bin[0..4].try_into().unwrap()) as usize;
        let soffset = i32::from_le_bytes(bin[root..root + 4].try_into().unwrap());
        let vtable = (root as i32 - soffset) as usize;
        let vtable_len = u16::from_le_bytes(bin[vtable..vtable + 2].try_into().unwrap()) as usize;

        // Every eight-byte-wide field this table stores must be 8-aligned.
        let mut checked = 0;
        for field in &schema.objects[0].fields {
            let slot = 4 + 2 * field.id.unwrap() as usize;
            if field.type_.base_type.scalar_byte_size() != 8 || slot >= vtable_len {
                continue;
            }
            let off = u16::from_le_bytes(bin[vtable + slot..vtable + slot + 2].try_into().unwrap())
                as usize;
            if off == 0 {
                continue;
            }
            assert_eq!(
                (root + off) % 8,
                0,
                "{name}: field at table offset {off} sits at absolute {} ({} mod 8)",
                root + off,
                (root + off) % 8
            );
            checked += 1;
        }
        assert!(
            checked > 0,
            "{name}: no wide field found, test proves nothing"
        );
    }
}

/// The official runtime is the authority here, so run its verifier.
#[test]
fn the_official_verifier_accepts_a_table_holding_a_wide_scalar() {
    let schema = compile_single("table Root { p: ubyte; a: uint64; }\nroot_type Root;")
        .unwrap()
        .schema;
    let parsed = parse_json_text(r#"{"p":1,"a":1234567890123}"#, false).unwrap();
    let bin = json_to_binary(&parsed, &schema, "Root").unwrap();

    let opts = flatbuffers::VerifierOptions::default();
    let mut verifier = flatbuffers::Verifier::new(&opts, &bin);
    let root = u32::from_le_bytes(bin[0..4].try_into().unwrap()) as usize;
    let result = verifier
        .visit_table(root)
        .and_then(|t| t.visit_field::<u8>("p", 4, false))
        .and_then(|t| t.visit_field::<u64>("a", 6, false))
        .map(|t| {
            t.finish();
        });
    assert!(result.is_ok(), "official verifier rejected us: {result:?}");
}

const NAMED_DEFAULT_SCHEMA: &str =
    "enum Kind : ubyte { Zero = 0, One = 1, Three = 3 }\ntable Root { k: Kind = Three; n: ubyte; }\nroot_type Root;";

/// An enum field whose default is written by name (`k: Kind = Three`) must still
/// store a value equal to the zero-valued enumerator.
///
/// The encoder compares against `default_integer`, which the analyzer did not
/// fill for named defaults, so the default looked like 0 and `Zero` was dropped
/// as if it were the default. Readers then saw `Three`.
#[test]
fn a_zero_enum_value_is_stored_when_the_named_default_is_not_zero() {
    let schema = compile_single(NAMED_DEFAULT_SCHEMA).unwrap().schema;
    let parsed = parse_json_text(r#"{"k":"Zero","n":1}"#, false).unwrap();
    let bin = json_to_binary(&parsed, &schema, "Root").unwrap();
    let back = binary_to_json(&bin, &schema, "Root", &default_opts()).unwrap();
    assert_eq!(
        back["k"],
        json!("Zero"),
        "Zero was dropped and would read back as Three"
    );
}

/// With `output_defaults`, an absent enum field decodes to its declared default,
/// not to the zero-valued enumerator.
#[test]
fn an_absent_enum_field_decodes_to_its_named_default() {
    let schema = compile_single(NAMED_DEFAULT_SCHEMA).unwrap().schema;
    let parsed = parse_json_text(r#"{"n":1}"#, false).unwrap();
    let bin = json_to_binary(&parsed, &schema, "Root").unwrap();
    let opts = JsonOptions {
        output_defaults: true,
        ..default_opts()
    };
    let back = binary_to_json(&bin, &schema, "Root", &opts).unwrap();
    assert_eq!(back["k"], json!("Three"));
}

#[test]
fn a_qualified_enum_default_resolves_like_the_bare_name() {
    let schema = compile_single(
        "enum Kind : ubyte { Zero = 0, Three = 3 }\ntable Root { k: Kind = Kind.Three; }\nroot_type Root;",
    )
    .unwrap()
    .schema;
    let parsed = parse_json_text(r#"{"k":"Zero"}"#, false).unwrap();
    let bin = json_to_binary(&parsed, &schema, "Root").unwrap();
    let back = binary_to_json(&bin, &schema, "Root", &default_opts()).unwrap();
    assert_eq!(back["k"], json!("Zero"));
}

/// A default naming an enumerator that does not exist is an error, not a
/// silent 0.
#[test]
fn a_default_naming_a_missing_enumerator_is_rejected() {
    let result = compile_single(
        "enum Kind : ubyte { Zero, One }\ntable Root { k: Kind = Nope; }\nroot_type Root;",
    );
    assert!(result.is_err(), "an unknown enum default compiled");
}

#[test]
fn extreme_integer_defaults_are_kept() {
    // Arrange
    let schema = flatc_rs_compiler::compile_single(
        "table T {
            low:long = -9223372036854775808;
            high:ulong = 18446744073709551615;
            hex:ulong = 0xFFFFFFFFFFFFFFFE;
            whole:double = 3;
        }
        root_type T;",
    )
    .unwrap()
    .schema;
    let options = JsonOptions {
        output_defaults: true,
        ..JsonOptions::default()
    };

    // Act
    let binary = json_to_binary(&json!({}), &schema, "T").unwrap();
    let output = binary_to_json(&binary, &schema, "T", &options).unwrap();

    // Assert
    assert_eq!(output["low"], i64::MIN);
    assert_eq!(output["high"], u64::MAX);
    assert_eq!(output["hex"], u64::MAX - 1);
    assert_eq!(output["whole"], 3.0);
}

#[test]
fn integer_defaults_that_do_not_fit_are_rejected() {
    // Arrange
    let schemas = [
        "table T { x:long = 9223372036854775808; }",
        "table T { x:long = -9223372036854775809; }",
        "table T { x:ulong = 18446744073709551616; }",
        "table T { x:ulong = -1; }",
        "enum E:ulong { A } table T { x:E = -1; }",
        "table T { x:int = 99999999999999999999; }",
    ];

    // Act
    let results = schemas.map(flatc_rs_compiler::compile_single);

    // Assert
    for (schema, result) in schemas.iter().zip(results) {
        assert!(result.is_err(), "accepted: {schema}");
    }
}

#[test]
fn bit_flags_are_stored_by_value() {
    // Arrange
    let schema = flatc_rs_compiler::compile_single(
        "enum Small:ubyte (bit_flags) { A, B, Top = 7 }
        enum Wide:ulong (bit_flags) { Low, Top = 63 }
        table T { small:Small; wide:Wide; default_top:Small = Top; }
        root_type T;",
    )
    .unwrap()
    .schema;
    let input = json!({ "small": "Top", "wide": "Top" });
    let options = JsonOptions {
        output_defaults: true,
        output_enum_identifiers: false,
        ..JsonOptions::default()
    };

    // Act
    let binary = json_to_binary(&input, &schema, "T").unwrap();
    let output = binary_to_json(&binary, &schema, "T", &options).unwrap();

    // Assert
    assert_eq!(output["small"], 128);
    assert_eq!(output["wide"], 1u64 << 63);
    assert_eq!(output["default_top"], 128);
}

#[test]
fn elements_are_sorted_by_struct_and_array_keys() {
    // Arrange
    let source = "struct Pair { a:int; b:int; }
        struct Row { cells:[int:3] (key); n:int; }
        table Entry { pair:Pair (key); n:int; }
        table Root { rows:[Row]; entries:[Entry]; }
        root_type Root;";
    let schema = compile_single(source).unwrap().schema;
    let data = serde_json::json!({
        "rows": [
            { "cells": [3, 1, 1], "n": 3 },
            { "cells": [1, -2, 3], "n": 2 },
            { "cells": [1, -3, 3], "n": 1 },
        ],
        "entries": [
            { "pair": { "a": 2, "b": 1 }, "n": 3 },
            { "pair": { "a": 1, "b": 9 }, "n": 2 },
            { "pair": { "a": 1, "b": -9 }, "n": 1 },
        ],
    });

    // Act
    let buffer = json_to_binary(&data, &schema, "Root").unwrap();

    // Assert
    let decoded = binary_to_json(&buffer, &schema, "Root", &JsonOptions::default()).unwrap();
    for name in ["rows", "entries"] {
        let elements = decoded[name].as_array().unwrap();
        let numbers: Vec<_> = elements.iter().map(|e| e["n"].as_i64().unwrap()).collect();
        assert_eq!(numbers, [1, 2, 3], "{name}");
    }
}

#[test]
fn a_table_inside_of_a_buffer_can_be_decoded() {
    // Arrange
    let schema = compile_single("table A { x:int; } table T { a:A; } root_type T;")
        .unwrap()
        .schema;
    let mut buffer = vec![0xFF; 8];
    buffer.extend(json_to_binary(&json!({ "a": { "x": 5 } }), &schema, "T").unwrap());
    let root = 8 + u32::from_le_bytes(buffer[8..12].try_into().unwrap()) as usize;

    // Act
    let value = object_to_json(&buffer, root, &schema, 1, &default_opts()).unwrap();

    // Assert
    assert_eq!(value, json!({ "a": { "x": 5 } }));
}

#[test]
fn an_unknown_union_type_is_an_error() {
    // Arrange
    let source = |members: &str| {
        format!("table A {{ x:int; }} union U {{ {members} }} table T {{ u:U; }} root_type T;")
    };
    let new = compile_single(&source("A, B:A")).unwrap().schema;
    let old = compile_single(&source("A")).unwrap().schema;
    let value = json!({ "u_type": "B", "u": { "x": 1 } });
    let buffer = json_to_binary(&value, &new, "T").unwrap();

    // Act
    let error = binary_to_json(&buffer, &old, "T", &default_opts()).unwrap_err();

    // Assert
    assert!(matches!(
        error,
        JsonError::UnknownUnionType { value: 2, .. }
    ));
}

#[test]
fn the_layout_of_json_text_can_be_chosen() {
    // Arrange
    let value = json!({ "a": [1, 2], "b": { "c": "d" } });
    let options = JsonTextOptions::default();
    let layouts = [Some(0), None].map(|indent| JsonLayout {
        indent,
        ..JsonLayout::default()
    });

    // Act
    let texts = layouts.map(|layout| format_json_with_layout(&value, &options, &layout).unwrap());

    // Assert
    assert_eq!(texts[0], "{\na: [\n1,\n2\n],\nb: {\nc: \"d\"\n}\n}");
    assert_eq!(texts[1], "{a: [1,2],b: {c: \"d\"}}");
}
