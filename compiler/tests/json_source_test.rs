//! JSON text as the command line reads and writes it: FlexBuffers, strings that
//! are not UTF-8 and nested buffers given as bytes. The expected text is that of
//! the official compiler, in `testdata/upstream/generated/json/`.

use std::path::{Path, PathBuf};

use flatc_rs_compiler::{
    compile_single,
    flexbuffers::{json_to_flexbuffer, Reference},
    json::{
        binary_to_json, flexbuffer_fields, format_json, json_to_binary, json_to_binary_with_opts,
        parse_json_source, EncoderOptions, JsonOptions, JsonTextOptions,
    },
    CompilationResult,
};
use serde_json::{json, Value};

const SCHEMA: &str = include_str!("../../testdata/upstream/generated/schemas/json_text.fbs");
const SOURCE: &[u8] = include_bytes!("../../testdata/upstream/generated/schemas/json_text.json");

fn schema() -> CompilationResult {
    compile_single(SCHEMA).unwrap()
}

fn text_options(schema: &CompilationResult) -> JsonTextOptions {
    JsonTextOptions {
        flexbuffer_fields: flexbuffer_fields(&schema.schema),
        ..JsonTextOptions::default()
    }
}

fn decoder_options() -> JsonOptions {
    JsonOptions {
        allow_non_utf8: true,
        verbatim_flexbuffers: true,
        ..JsonOptions::default()
    }
}

fn encode(
    source: &[u8],
    options: &JsonTextOptions,
    encoder: &EncoderOptions,
) -> Result<Vec<u8>, String> {
    let value = parse_json_source(source, options)?;
    json_to_binary_with_opts(&value, &schema().schema, "T", encoder)
        .map_err(|error| error.to_string())
}

/// JSON to binary and back.
fn round_trip(source: &str) -> Result<String, String> {
    let options = text_options(&schema());
    let binary = encode(source.as_bytes(), &options, &EncoderOptions::default())?;
    let value = binary_to_json(&binary, &schema().schema, "T", &decoder_options()).unwrap();
    format_json(&value, &options)
}

fn official_text(case: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../testdata/upstream/generated/json");
    let path: PathBuf = root.join(case).join("expected/json_text.json");
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn encoded_json_has_the_official_text() {
    // Arrange
    let schema = schema();
    let lenient = JsonTextOptions {
        allow_non_utf8: true,
        ..text_options(&schema)
    };
    let natural = JsonTextOptions {
        natural_utf8: true,
        ..lenient.clone()
    };
    let strict = JsonTextOptions {
        strict: true,
        ..lenient.clone()
    };

    // Act
    let binary = encode(SOURCE, &lenient, &EncoderOptions::default()).unwrap();

    // Assert
    for (case, options) in [
        ("text", &lenient),
        ("natural_text", &natural),
        ("strict_text", &strict),
    ] {
        let decoder = JsonOptions {
            strict_json: options.strict,
            ..decoder_options()
        };
        let value = binary_to_json(&binary, &schema.schema, "T", &decoder).unwrap();
        let text = format_json(&value, options).unwrap();
        assert_eq!(text, official_text(case), "{case}");
    }
}

#[test]
fn a_flexbuffer_field_holds_the_bytes_of_the_converted_json() {
    // Arrange
    let expected = json_to_flexbuffer(b"{ a: [1, 2.5], b: 0x10 }", false, false).unwrap();
    let source = b"{ name: \"x\", flex: { a: [1, 2.5], b: 0x10 } }";

    // Act
    let binary = encode(source, &text_options(&schema()), &EncoderOptions::default()).unwrap();

    // Assert
    let mut found = binary.windows(expected.len());
    assert!(found.any(|window| window == expected));
}

#[test]
fn a_flexbuffer_field_can_be_given_and_read_as_a_value() {
    // Arrange
    let value = json!({"name": "x", "flex": {"b": [1, -2, 2.5], "a": null}});

    // Act
    let binary = json_to_binary(&value, &schema().schema, "T").unwrap();

    // Assert
    let decoded = binary_to_json(&binary, &schema().schema, "T", &JsonOptions::default()).unwrap();
    assert_eq!(decoded["flex"], value["flex"]);
}

#[test]
fn invalid_utf8_is_an_error_by_default() {
    // Arrange
    let sources: [&[u8]; 3] = [
        br#"{ name: "\xff" }"#,
        b"{ name: \"\xff\" }",
        br#"{ name: "x", flex: "\xff" }"#,
    ];

    for source in sources {
        // Act
        let result = encode(source, &text_options(&schema()), &EncoderOptions::default());

        // Assert
        assert!(result.is_err());
    }
}

#[test]
fn malformed_flexbuffer_fields_are_errors() {
    for source in [
        "{ name: \"x\", flex: foo }",
        "{ name: \"x\", flex: {a:1,a:2} }",
    ] {
        // Act
        let result = round_trip(source);

        // Assert
        assert!(result.is_err(), "{source}");
    }
}

#[test]
fn a_damaged_flexbuffer_field_is_an_error() {
    // Arrange: a type byte that does not exist.
    let schema = schema();
    let source = b"{ name: \"x\", flex: 77 }";
    let mut binary = encode(source, &text_options(&schema), &EncoderOptions::default()).unwrap();
    let start = binary.windows(3).position(|bytes| bytes == [77, 4, 1]);
    binary[start.unwrap() + 1] = 0xFC;

    // Act
    let result = binary_to_json(&binary, &schema.schema, "T", &decoder_options());

    // Assert
    assert!(result.is_err());
}

#[test]
fn nested_buffers_are_read_from_bytes_only_on_request() {
    // Arrange
    let schema = compile_single("table Inner { x:int; } root_type Inner;").unwrap();
    let inner = json_to_binary(&json!({"x": 5}), &schema.schema, "Inner").unwrap();
    let source = Value::from(inner).to_string();
    let source = format!("{{ name: \"x\", nested: {source} }}");
    let options = text_options(&self::schema());
    let lenient = EncoderOptions {
        json_nested_bytes: true,
        ..EncoderOptions::default()
    };

    // Act
    let refused = encode(source.as_bytes(), &options, &EncoderOptions::default());
    let accepted = encode(source.as_bytes(), &options, &lenient);

    // Assert
    assert!(refused.unwrap_err().contains("--json-nested-bytes"));
    let decoded = binary_to_json(
        &accepted.unwrap(),
        &self::schema().schema,
        "T",
        &JsonOptions::default(),
    );
    assert_eq!(decoded.unwrap()["nested"], json!({"x": 5}));
}

#[test]
fn the_official_flexbuffer_example_is_read() {
    // Arrange
    let example = include_bytes!("../../testdata/upstream/gold_flexbuffer_example.bin");

    // Act
    let root = Reference::root(example).unwrap();

    // Assert
    let vector = root.get("vec").unwrap().unwrap();
    assert_eq!(vector.index(0).unwrap().unwrap().as_i64(), Ok(Some(-100)));
}
