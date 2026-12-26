// The cases of upstream `tests/parser_test.cpp`, FlatBuffers v26.12.11.
// Copyright 2014 Google Inc., Apache License 2.0.

//! Which schemas and JSON texts are valid, and the values that are read.

use flatc_rs_compiler::schema::resolved::ResolvedSchema;
use flatc_rs_compiler::{
    compile_single,
    json::{
        binary_to_json, format_json, json_to_binary, json_to_binary_with_opts, parse_json_source,
        parse_json_text, EncoderOptions, JsonOptions, JsonTextOptions,
    },
};
use serde_json::{json as value, Value};

struct Case {
    schema: &'static str,
    json: Option<&'static str>,
    strict: bool,
}

const fn schema(schema: &'static str) -> Case {
    Case {
        schema,
        json: None,
        strict: false,
    }
}

const fn json(schema: &'static str, json: &'static str) -> Case {
    Case {
        schema,
        json: Some(json),
        strict: false,
    }
}

const fn strict(schema: &'static str, json: &'static str) -> Case {
    Case {
        schema,
        json: Some(json),
        strict: true,
    }
}

/// The name of the table given by `root_type`.
fn root_name(schema: &ResolvedSchema) -> Result<String, String> {
    let index = schema.root_table_index.ok_or("no root_type")?;
    Ok(schema.objects[index].name.clone())
}

fn read(case: &Case) -> Result<(), String> {
    let compiled = compile_single(case.schema).map_err(|error| error.to_string())?;
    let Some(text) = case.json else {
        return Ok(());
    };
    let parsed = parse_json_text(text, case.strict)?;
    let root = root_name(&compiled.schema)?;
    json_to_binary(&parsed, &compiled.schema, &root)
        .map(|_| ())
        .map_err(|error| error.to_string())
}

fn accepted(cases: &[Case]) -> Vec<(&str, Option<&str>)> {
    cases
        .iter()
        .filter(|case| read(case).is_ok())
        .map(|case| (case.schema, case.json))
        .collect()
}

const ERROR_TEST: &[Case] = &[
    json("table X { Y:byte; } root_type X;", "{ Y: 999 }"),
    schema("\"\u{0}"),
    schema("\"\\q"),
    schema("table ///"),
    schema("@"),
    schema("table 1"),
    schema("table X { Y:[[int]]; }"),
    schema("table X { Y:1; }"),
    schema("table X { Y:int; Y:int; }"),
    schema("table Y {} table X { Y:int; }"),
    schema("struct X { Y:string; }"),
    schema("struct X { a:uint = 42; }"),
    schema("enum Y:byte { Z = 1 } table X { y:Y; }"),
    schema("struct X { Y:int (deprecated); }"),
    json(
        "union Z { X } table X { Y:Z; } root_type X;",
        "{ Y: {}, A:1 }",
    ),
    json(
        "union Z { X } table X { Y:Z; } root_type X;",
        "{ Y_type: 99, Y: {",
    ),
    json("table X { Y:int; } root_type X;", "{ Z:"),
    strict("table X { Y:int; } root_type X;", "{ Y:"),
    strict("table X { Y:int; } root_type X;", "{ \"Y\":1, }"),
    json(
        "struct X { Y:int; Z:int; } table W { V:X; } root_type W;",
        "{ V:{ Y:1 } }",
    ),
    json("enum E:byte { A } table X { Y:E; } root_type X;", "{ Y:U }"),
    json("table X { Y:byte; } root_type X;", "{ Y:; }"),
    schema("enum X:byte { Y } enum X {"),
    schema("enum X:float {}"),
    schema("enum X:byte { Y, Y }"),
    schema("enum X:byte { Y=2, Z=2 }"),
    schema("enum X:byte (force_align: 4) { Y }"),
    schema("table X { Y:int; } table X {"),
    schema("table X { } union X { }"),
    schema("union X { } table X { }"),
    schema("namespace A; table X { } namespace A; union X { }"),
    schema("namespace A; union X { } namespace A; table X { }"),
    schema("struct X (force_align: 7) { Y:int; }"),
    schema("struct X {}"),
    json("", "{}"),
    json("table X { Y:byte; } root_type X;", "{ Y:1 } { Y:1 }"),
    json(
        "table X { Y:byte; } root_type X;",
        "{ Y:1 } table Y{ Z:int }",
    ),
    schema("root_type X;"),
    schema("struct X { Y:int; } root_type X;"),
    schema("union X { Y }"),
    schema("table X { Y:[int]; YLength:int; }"),
    json("table X { Y:byte; } root_type X;", "{ Y:1, Y:2 }"),
    schema("enum X:bool { Y = true }"),
    schema("table X { x:int; } struct Y { y:[X:2]; }"),
    schema("table X { Y: int; } root_type Y: {Y:1.0}"),
    schema("table X { y: string = 1; }"),
    schema("table X { y: string = []; }"),
    schema("table X { y: [int] = [1]; }"),
    schema("table X { y: [int] = [; }"),
    schema("table X { y: [int] = \"\"; }"),
    schema("table X { -Y: int; } root_type Y: {Y:1.0}"),
    schema("table X { +Y: int; } root_type Y: {Y:1.0}"),
    schema("table X { a:int (vector64); }"),
    schema("table X { a:int (offset64); }"),
    schema("table X { a:string (vector64); }"),
    schema("table y { a:int; } table X { a:y (offset64); }"),
    schema("struct y { a:int; } table X { a:y (offset64); }"),
    schema("table y { a:int; } table X { a:y (vector64); }"),
    schema("union Y { } table X { ys:Y (offset64); }"),
    schema("table Y { a:int; } table X { ys:[Y] (offset64); }"),
    schema("table Y { a:int; } table X { ys:[Y] (vector64); }"),
    schema("union Y { } table X { ys:[Y] (vector64); }"),
    schema("table X { y:[string] (offset64); }"),
    schema("table X { y:[string] (vector64); }"),
    schema("enum X:byte {Z} table X { y:[X] (offset64); }"),
];
const ENUM_OUT_OF_RANGE_TEST: &[Case] = &[
    schema("enum X:byte { Y = 128 }"),
    schema("enum X:byte { Y = -129 }"),
    schema("enum X:byte { Y = 126, Z0, Z1 }"),
    schema("enum X:ubyte { Y = -1 }"),
    schema("enum X:ubyte { Y = 256 }"),
    schema("enum X:ubyte { Y = 255, Z }"),
    schema("table Y{} union X { Y = -1 }"),
    schema("table Y{} union X { Y = 256 }"),
    schema("table Y{} union X { Y = 255, Z:Y }"),
    schema("enum X:int { Y = -2147483649 }"),
    schema("enum X:int { Y = 2147483648 }"),
    schema("enum X:uint { Y = -1 }"),
    schema("enum X:uint { Y = 4294967297 }"),
    schema("enum X:long { Y = 9223372036854775808 }"),
    schema("enum X:long { Y = 9223372036854775807, Z }"),
    schema("enum X:ulong { Y = -1 }"),
    schema("enum X:ubyte (bit_flags) { Y=8 }"),
    schema("enum X:byte (bit_flags) { Y=7 }"),
    schema("enum X:ubyte (bit_flags) { Y0,Y1,Y2,Y3,Y4,Y5,Y6,Y7,Y8 }"),
];
const INTEGER_OUT_OF_RANGE_TEST: &[Case] = &[
    json("table T { F:byte; } root_type T;", "{ F:128 }"),
    json("table T { F:byte; } root_type T;", "{ F:-129 }"),
    json("table T { F:ubyte; } root_type T;", "{ F:256 }"),
    json("table T { F:ubyte; } root_type T;", "{ F:-1 }"),
    json("table T { F:short; } root_type T;", "{ F:32768 }"),
    json("table T { F:short; } root_type T;", "{ F:-32769 }"),
    json("table T { F:ushort; } root_type T;", "{ F:65536 }"),
    json("table T { F:ushort; } root_type T;", "{ F:-1 }"),
    json("table T { F:int; } root_type T;", "{ F:2147483648 }"),
    json("table T { F:int; } root_type T;", "{ F:-2147483649 }"),
    json("table T { F:uint; } root_type T;", "{ F:4294967296 }"),
    json("table T { F:uint; } root_type T;", "{ F:-1 }"),
    json("table X { Y:uint8; } root_type X;", "{ Y: -1 }"),
    json("table X { Y:uint8; } root_type X;", "{ Y: 256 }"),
    json("table X { Y:uint16; } root_type X;", "{ Y: -1 }"),
    json("table X { Y:uint16; } root_type X;", "{ Y: 65536 }"),
    json("table X { Y:uint32; } root_type X;", "{ Y: -1 }"),
    json("table X { Y:uint32; } root_type X;", "{ Y: 4294967296 }"),
    json("table X { Y:uint64; } root_type X;", "{ Y: -1 }"),
    json(
        "table X { Y:uint64; } root_type X;",
        "{ Y: -9223372036854775809 }",
    ),
    json(
        "table X { Y:uint64; } root_type X;",
        "{ Y: 18446744073709551616 }",
    ),
    json("table X { Y:int8; } root_type X;", "{ Y: -129 }"),
    json("table X { Y:int8; } root_type X;", "{ Y: 128 }"),
    json("table X { Y:int16; } root_type X;", "{ Y: -32769 }"),
    json("table X { Y:int16; } root_type X;", "{ Y: 32768 }"),
    json("table X { Y:int32; } root_type X;", "{ Y: -2147483649 }"),
    json("table X { Y:int32; } root_type X;", "{ Y: 2147483648 }"),
    json(
        "table X { Y:int64; } root_type X;",
        "{ Y: -9223372036854775809 }",
    ),
    json(
        "table X { Y:int64; } root_type X;",
        "{ Y: 9223372036854775808 }",
    ),
    json(
        "table X { Y:int8; } root_type X;",
        "{ Y: -9223372036854775809 }",
    ),
    json(
        "table X { Y:int8; } root_type X;",
        "{ Y: 9223372036854775808 }",
    ),
    json(
        "table X { Y:int64=-9223372036854775809; } root_type X;",
        "{}",
    ),
    json(
        "table X { Y:int64= 9223372036854775808; } root_type X;",
        "{}",
    ),
    json("table X { Y:uint64; } root_type X;", "{ Y: -1 }"),
    json(
        "table X { Y:uint64=-9223372036854775809; } root_type X;",
        "{}",
    ),
    json(
        "table X { Y:uint64= 18446744073709551616; } root_type X;",
        "{}",
    ),
];
const INVALID_FLOAT_TEST: &[Case] = &[
    json("table T { F:float; } root_type T;", "{ F:1,0 }"),
    json("table T { F:float; } root_type T;", "{ F:. }"),
    json("table T { F:float; } root_type T;", "{ F:- }"),
    json("table T { F:float; } root_type T;", "{ F:+ }"),
    json("table T { F:float; } root_type T;", "{ F:-. }"),
    json("table T { F:float; } root_type T;", "{ F:+. }"),
    json("table T { F:float; } root_type T;", "{ F:.e }"),
    json("table T { F:float; } root_type T;", "{ F:-e }"),
    json("table T { F:float; } root_type T;", "{ F:+e }"),
    json("table T { F:float; } root_type T;", "{ F:-.e }"),
    json("table T { F:float; } root_type T;", "{ F:+.e }"),
    json("table T { F:float; } root_type T;", "{ F:-e1 }"),
    json("table T { F:float; } root_type T;", "{ F:+e1 }"),
    json("table T { F:float; } root_type T;", "{ F:1.0e+ }"),
    json("table T { F:float; } root_type T;", "{ F:1.0e- }"),
    json("table T { F:float; } root_type T;", "{ F:-0x. }"),
    json("table T { F:float; } root_type T;", "{ F:0x. }"),
    json("table T { F:float; } root_type T;", "{ F:\"0Xe\" }"),
    json("table T { F:float; } root_type T;", "{ F:\"nan(1)\" }"),
    json("table T { F:float; } root_type T;", "{ F:0x0.0e+ }"),
    json("table T { F:float; } root_type T;", "{ F:0x0.0e- }"),
    json("table T { F:float; } root_type T;", "{ F:0x0.0p }"),
    json("table T { F:float; } root_type T;", "{ F:0x0.0p+ }"),
    json("table T { F:float; } root_type T;", "{ F:0x0.0p- }"),
    json("table T { F:float; } root_type T;", "{ F:0x0.0pa1 }"),
    json("table T { F:float; } root_type T;", "{ F:0x0.0e+ }"),
    json("table T { F:float; } root_type T;", "{ F:0x0.0e- }"),
    json("table T { F:float; } root_type T;", "{ F:0x0.0e+0 }"),
    json("table T { F:float; } root_type T;", "{ F:0x0.0e-0 }"),
    json("table T { F:float; } root_type T;", "{ F:0x0.0ep+ }"),
    json("table T { F:float; } root_type T;", "{ F:0x0.0ep- }"),
    json("table T { F:float; } root_type T;", "{ F:1.2.3 }"),
    json("table T { F:float; } root_type T;", "{ F:1.2.e3 }"),
    json("table T { F:float; } root_type T;", "{ F:1.2e.3 }"),
    json("table T { F:float; } root_type T;", "{ F:1.2e0.3 }"),
    json("table T { F:float; } root_type T;", "{ F:1.2e3. }"),
    json("table T { F:float; } root_type T;", "{ F:1.2e3.0 }"),
    json("table T { F:float; } root_type T;", "{ F:+-1.0 }"),
    json("table T { F:float; } root_type T;", "{ F:1.0e+-1 }"),
    json("table T { F:float; } root_type T;", "{ F:\"1.0e+-1\" }"),
    json("table T { F:float; } root_type T;", "{ F:1.e0e }"),
    json("table T { F:float; } root_type T;", "{ F:0x1.p0e }"),
    json("table T { F:float; } root_type T;", "{ F:\" 0x10 \" }"),
    json("table T { F:float; } root_type T;", "{ F:\"1,2.\" }"),
    json("table T { F:float; } root_type T;", "{ F:\"1.2e3.\" }"),
    json("table T { F:float; } root_type T;", "{ F:\"0x1.p0e\" }"),
    json("table T { F:float; } root_type T;", "{ F:\"0x1.0\" }"),
    json("table T { F:float; } root_type T;", "{ F:\" 0x1.0\" }"),
    json("table T { F:float; } root_type T;", "{ F:\"+ 0\" }"),
    json("table T { F:float; } root_type T;", "{ F:\"\\f1.2e3.\" }"),
    json("table T { F:float; } root_type T;", "{ F:\"\\t1.2e3.\" }"),
    json("table T { F:float; } root_type T;", "{ F:\"\\n1.2e3.\" }"),
    json("table T { F:float; } root_type T;", "{ F:\"\\r1.2e3.\" }"),
    json("table T { F:float; } root_type T;", "{ F:\"4\\x005\" }"),
    json("table T { F:float; } root_type T;", "{ F:\"'12'\" }"),
    json("table T { F:float; } root_type T;", "{ F:\"null\" }"),
];
const UNICODE_INVALID_SURROGATES_TEST: &[Case] = &[
    json("table T { F:string; }root_type T;", "{ F:\"\\uD800\"}"),
    json("table T { F:string; }root_type T;", "{ F:\"\\uD800abcd\"}"),
    json("table T { F:string; }root_type T;", "{ F:\"\\uD800\\n\"}"),
    json(
        "table T { F:string; }root_type T;",
        "{ F:\"\\uD800\\uD800\"}",
    ),
    json("table T { F:string; }root_type T;", "{ F:\"\\uDC00\"}"),
];

/// Upstream rejects these and this compiler accepts them on purpose: the values
/// are exact, `null` stands for an absent field, and structs in unions are
/// supported by every generator here that has unions.
const ACCEPTED_ON_PURPOSE: &[Case] = &[
    json("table T { F:float; } root_type T;", "{ F:0Xe }"),
    json("table T { F:float; } root_type T;", "{ F:0x0 }"),
    json("table T { F:float; } root_type T;", "{ F:null }"),
    json("table X { Y:int; } root_type X;", "{ Y:1.0 }"),
    json("table X { Y:bool; } root_type X;", "{ Y:1.0 }"),
    schema("union Z { X } struct X { Y:int; }"),
];

#[test]
fn invalid_schemas_and_json_are_rejected() {
    // Arrange
    let cases = ERROR_TEST;

    // Act
    let accepted = accepted(cases);

    // Assert
    assert!(accepted.is_empty(), "accepted: {accepted:#?}");
}

#[test]
fn enum_values_out_of_range_are_rejected() {
    // Arrange
    let cases = ENUM_OUT_OF_RANGE_TEST;

    // Act
    let accepted = accepted(cases);

    // Assert
    assert!(accepted.is_empty(), "accepted: {accepted:#?}");
}

#[test]
fn integers_out_of_range_are_rejected() {
    // Arrange
    let cases = INTEGER_OUT_OF_RANGE_TEST;

    // Act
    let accepted = accepted(cases);

    // Assert
    assert!(accepted.is_empty(), "accepted: {accepted:#?}");
}

#[test]
fn invalid_floats_are_rejected() {
    // Arrange
    let cases = INVALID_FLOAT_TEST;

    // Act
    let accepted = accepted(cases);

    // Assert
    assert!(accepted.is_empty(), "accepted: {accepted:#?}");
}

#[test]
fn invalid_surrogates_are_rejected() {
    // Arrange
    let cases = UNICODE_INVALID_SURROGATES_TEST;

    // Act
    let accepted = accepted(cases);

    // Assert
    assert!(accepted.is_empty(), "accepted: {accepted:#?}");
}

#[test]
fn deliberate_differences_from_upstream_are_accepted() {
    // Arrange
    let cases = ACCEPTED_ON_PURPOSE;

    // Act
    let accepted = accepted(cases);

    // Assert
    assert_eq!(accepted.len(), cases.len(), "accepted: {accepted:#?}");
}

/// Read `json`, or the default if it is `None`, into a field `y`, as the
/// upstream helper `TestValue` does.
fn field_value(json: Option<&str>, type_and_default: &str, declarations: &str) -> Value {
    let source = format!("{declarations} table X {{ y:{type_and_default}; }} root_type X;");
    let schema = compile_single(&source).unwrap().schema;
    let parsed = parse_json_text(json.unwrap_or("{}"), false).unwrap();
    let options = EncoderOptions {
        force_defaults: true,
        ..Default::default()
    };
    let binary = json_to_binary_with_opts(&parsed, &schema, "X", &options).unwrap();
    let options = JsonOptions {
        output_defaults: true,
        output_enum_identifiers: false,
        ..Default::default()
    };
    binary_to_json(&binary, &schema, "X", &options).unwrap()["y"].clone()
}

type ValueCase<'a> = (Option<&'a str>, &'a str, Value);

/// The cases that read another value than the expected one, with that value.
fn mismatches<'a>(
    cases: &'a [ValueCase<'a>],
    declarations: &str,
) -> Vec<(&'a ValueCase<'a>, Value)> {
    cases
        .iter()
        .map(|case| (case, field_value(case.0, case.1, declarations)))
        .filter(|(case, actual)| *actual != case.2)
        .collect()
}

#[test]
fn numbers_and_bools_are_read_in_every_notation() {
    // Arrange
    let cases = [
        (Some("{ y:0.0314159e+2 }"), "float", value!(3.14159)),
        (Some("{ y:\"0.0314159e+2\" }"), "float", value!(3.14159)),
        (Some("{ y:\"-876\" }"), "int=-123", value!(-876)),
        (Some("{ y:\"876\" }"), "int=-123", value!(876)),
        (Some("{ y:-0x8ea0 }"), "int=-0x8ea0", value!(-36512)),
        (None, "int=-0x8ea0", value!(-36512)),
        (Some("{ y:0x1abcdef }"), "int=0x1", value!(0x1abcdef)),
        (Some("{ y:+0x1abcdef }"), "int=+0x1", value!(0x1abcdef)),
        (Some("{ y:\"0x1abcdef\" }"), "int=+0x1", value!(0x1abcdef)),
        (
            Some("{ y:12335089644688340133 }"),
            "ulong",
            value!(12335089644688340133_u64),
        ),
        (Some("{ y:\"false\" }"), "bool=true", value!(false)),
        (Some("{ y:\"true\" }"), "bool=\"true\"", value!(true)),
        (Some("{ y:'false' }"), "bool=true", value!(false)),
        (Some("{ y:'true' }"), "bool=\"true\"", value!(true)),
        (Some("/*before*/ { y:1 } /*after*/"), "int", value!(1)),
        (Some("//before \n { y:1 } //after"), "int", value!(1)),
    ];

    // Act
    let mismatches = mismatches(&cases, "");

    // Assert
    assert!(mismatches.is_empty(), "{mismatches:#?}");
}

#[test]
fn integers_at_the_limits_of_their_type_are_read() {
    // Arrange
    let cases = [
        (Some("{ y:127 }"), "byte", value!(127)),
        (Some("{ y:-128 }"), "byte", value!(-128)),
        (Some("{ y:255 }"), "ubyte", value!(255)),
        (Some("{ y:0 }"), "ubyte", value!(0)),
        (Some("{ y:32767 }"), "short", value!(32767)),
        (Some("{ y:-32768 }"), "short", value!(-32768)),
        (Some("{ y:65535 }"), "ushort", value!(65535)),
        (Some("{ y:0 }"), "ushort", value!(0)),
        (Some("{ y:2147483647 }"), "int", value!(2147483647)),
        (Some("{ y:-2147483648 }"), "int", value!(-2147483648)),
        (Some("{ y:4294967295 }"), "uint", value!(4294967295_i64)),
        (Some("{ y:0 }"), "uint", value!(0)),
        (
            Some("{ y:9223372036854775807 }"),
            "long",
            value!(9223372036854775807_i64),
        ),
        (Some("{ y:-9223372036854775808 }"), "long", value!(i64::MIN)),
        (
            Some("{ y:18446744073709551615 }"),
            "ulong",
            value!(18446744073709551615_u64),
        ),
        (Some("{ y:0 }"), "ulong", value!(0)),
        (
            Some("{ y: 18446744073709551615 }"),
            "uint64",
            value!(18446744073709551615_u64),
        ),
        (
            None,
            "uint64 = 18446744073709551615",
            value!(18446744073709551615_u64),
        ),
    ];

    // Act
    let mismatches = mismatches(&cases, "");

    // Assert
    assert!(mismatches.is_empty(), "{mismatches:#?}");
}

#[test]
fn floats_are_read_in_every_notation() {
    // Arrange
    let cases = [
        (Some("{ y:+3.4029e+38 }"), "float", value!("inf")),
        (Some("{ y:-3.4029e+38 }"), "float", value!("-inf")),
        (Some("{ y:+1.7977e+308 }"), "double", value!("inf")),
        (Some("{ y:-1.7977e+308 }"), "double", value!("-inf")),
        (Some("{ y:0.0314159e+2 }"), "float", value!(3.14159)),
        (Some("{ y:\" 0.0314159e+2 \" }"), "float", value!(3.14159)),
        (Some("{ y:1 }"), "float", value!(1.0)),
        (Some("{ y:1.0 }"), "float", value!(1.0)),
        (Some("{ y:1. }"), "float", value!(1.0)),
        (Some("{ y:+1. }"), "float", value!(1.0)),
        (Some("{ y:-1. }"), "float", value!(-1.0)),
        (Some("{ y:1.e0 }"), "float", value!(1.0)),
        (Some("{ y:1.e+0 }"), "float", value!(1.0)),
        (Some("{ y:1.e-0 }"), "float", value!(1.0)),
        (Some("{ y:0.125 }"), "float", value!(0.125)),
        (Some("{ y:.125 }"), "float", value!(0.125)),
        (Some("{ y:-.125 }"), "float", value!(-0.125)),
        (Some("{ y:+.125 }"), "float", value!(0.125)),
        (Some("{ y:5 }"), "float", value!(5.0)),
        (Some("{ y:\"5\" }"), "float", value!(5.0)),
        (
            Some("{ y:6.9294956446009195e15 }"),
            "double",
            value!(6929495644600920.0),
        ),
        (Some("{ y:nan }"), "double", value!("nan")),
        (Some("{ y:nan }"), "float", value!("nan")),
        (Some("{ y:\"nan\" }"), "float", value!("nan")),
        (Some("{ y:\"+nan\" }"), "float", value!("nan")),
        (Some("{ y:\"-nan\" }"), "float", value!("nan")),
        (Some("{ y:+nan }"), "float", value!("nan")),
        (Some("{ y:-nan }"), "float", value!("nan")),
        (None, "float=nan", value!("nan")),
        (None, "float=-nan", value!("nan")),
        (Some("{ y:inf }"), "float", value!("inf")),
        (Some("{ y:\"inf\" }"), "float", value!("inf")),
        (Some("{ y:\"-inf\" }"), "float", value!("-inf")),
        (Some("{ y:\"+inf\" }"), "float", value!("inf")),
        (Some("{ y:+inf }"), "float", value!("inf")),
        (Some("{ y:-inf }"), "float", value!("-inf")),
        (None, "float=inf", value!("inf")),
        (None, "float=-inf", value!("-inf")),
        (Some("{ y:0x12.34p-1 }"), "double", value!(9.1015625)),
        (Some("{ y:-0x0.2p0 }"), "float", value!(-0.125)),
        (Some("{ y:-0x.2p1 }"), "float", value!(-0.25)),
        (Some("{ y:0x1.2p3 }"), "float", value!(9.0)),
        (Some("{ y:0x10.1p0 }"), "float", value!(16.0625)),
        (Some("{ y:0x1.2p3 }"), "double", value!(9.0)),
        (Some("{ y:0x10.1p0 }"), "double", value!(16.0625)),
        (Some("{ y:0xC.68p+2 }"), "double", value!(49.625)),
    ];

    // Act
    let mismatches = mismatches(&cases, "");

    // Assert
    assert!(mismatches.is_empty(), "{mismatches:#?}");
}

#[test]
fn vectors_of_floats_are_read_in_every_notation() {
    // Arrange
    let decimal = "{ y: [0.2, .2, 1.0, -1.0, -2., 2., 1e0, -1e0, 1.0e0, -1.0e0, -3.e2, 3.0e2] }";
    let hexadecimal = "{ y: [0x20.4ep1, +0x20.4ep1, -0x20.4ep1] }";

    // Act
    let decimal = field_value(Some(decimal), "[double]", "");
    let hexadecimal = field_value(Some(hexadecimal), "[float]", "");

    // Assert
    assert_eq!(
        decimal,
        value!([0.2, 0.2, 1.0, -1.0, -2.0, 2.0, 1.0, -1.0, 1.0, -1.0, -300.0, 300.0])
    );
    assert_eq!(hexadecimal, value!([64.609375, 64.609375, -64.609375]));
}

#[test]
fn enum_fields_are_read_by_name_and_number() {
    // Arrange
    let cases: [(&str, Option<&str>, &str, Value); 11] = [
        ("enum E:int { V }", Some("{ y:0 }"), "E", value!(0)),
        ("enum E:int { V }", Some("{ y:V }"), "E", value!(0)),
        ("enum E:int { V }", Some("{ }"), "E", value!(0)),
        ("enum E:int { V=5 }", Some("{ y:5 }"), "E=V", value!(5)),
        ("enum E:int { V=5 }", None, "E=V", value!(5)),
        ("enum E:int { Z, V=5 }", Some("{ y:5 }"), "E", value!(5)),
        ("enum E:int { Z, V=5 }", Some("{ y:5 }"), "E=V", value!(5)),
        ("enum E:int { Z, V=5 }", None, "E", value!(0)),
        ("enum E:int { Z, V=5 }", None, "E=V", value!(5)),
        // A value that is not in the enum is kept.
        ("enum E:int { V = 0 }", Some("{ y:7 }"), "E", value!(7)),
        (
            "enum E:int { Z=10, V=5 }",
            Some("{ y:5 }"),
            "E=V",
            value!(5),
        ),
    ];

    // Act
    let actual: Vec<Value> = cases
        .iter()
        .map(|(declaration, json, ty, _)| field_value(*json, ty, declaration))
        .collect();

    // Assert
    let expected: Vec<Value> = cases.iter().map(|case| case.3.clone()).collect();
    assert_eq!(actual, expected);
}

#[test]
fn ulong_enum_values_above_the_long_range_are_read() {
    // Arrange
    let half = "enum E:ulong { V = 13835058055282163712 }";
    let max = "enum E:ulong { V = 18446744073709551615 }";

    // Act
    let half = field_value(None, "E=V", half);
    let max = field_value(None, "E=V", max);

    // Assert
    assert_eq!(half, value!(13835058055282163712_u64));
    assert_eq!(max, value!(u64::MAX));
}

fn read_string(json: &str) -> Result<String, String> {
    let schema = compile_single("table T { F:string; } root_type T;")
        .unwrap()
        .schema;
    let parsed = parse_json_text(json, false)?;
    let binary = json_to_binary(&parsed, &schema, "T").map_err(|error| error.to_string())?;
    let value = binary_to_json(&binary, &schema, "T", &JsonOptions::default()).unwrap();
    Ok(value["F"].as_str().unwrap().to_string())
}

#[test]
fn unicode_and_byte_escapes_are_read() {
    // Arrange
    let json = r#"{ F:"\u20AC\u00A2\u30E6\u30FC\u30B6\u30FC\u5225\u30B5\u30A4\u30C8\xE2\x82\xAC\u0080\uD83D\uDE0E" }"#;

    // Act
    let text = read_string(json);

    // Assert
    assert_eq!(text.unwrap(), "\u{20AC}\u{A2}\u{30E6}\u{30FC}\u{30B6}\u{30FC}\u{5225}\u{30B5}\u{30A4}\u{30C8}\u{20AC}\u{80}\u{1F60E}");
}

/// Upstream reads this with `allow_non_utf8`; see the next test.
#[test]
fn byte_escapes_that_are_not_utf8_are_rejected() {
    // Arrange
    let json = r#"{ F:"\u20AC\x01\x80\u0080" }"#;

    // Act
    let text = read_string(json);

    // Assert
    assert_eq!(text.unwrap_err(), "illegal UTF-8 sequence");
}

/// From `UnicodeTestAllowNonUTF8`.
#[test]
fn byte_escapes_that_are_not_utf8_are_kept_on_request() {
    // Arrange
    let schema = compile_single("table T { F:string; } root_type T;").unwrap();
    let source = br#"{ F:"\u20AC\u00A2\u30E6\u30FC\u30B6\u30FC\u5225\u30B5\u30A4\u30C8\x01\x80\u0080\uD83D\uDE0E" }"#;
    let text_options = JsonTextOptions {
        allow_non_utf8: true,
        ..JsonTextOptions::default()
    };
    let options = JsonOptions {
        allow_non_utf8: true,
        ..JsonOptions::default()
    };

    // Act
    let parsed = parse_json_source(source, &text_options).unwrap();
    let binary = json_to_binary(&parsed, &schema.schema, "T").unwrap();
    let decoded = binary_to_json(&binary, &schema.schema, "T", &options).unwrap();

    // Assert
    let expected = br"\u20AC\u00A2\u30E6\u30FC\u30B6\u30FC\u5225\u30B5\u30A4\u30C8\u0001\x80\u0080\uD83D\uDE0E";
    let expected = format!("{{\n  F: \"{}\"\n}}\n", String::from_utf8_lossy(expected));
    assert_eq!(format_json(&decoded, &text_options), Ok(expected));
}

#[test]
fn a_surrogate_pair_is_one_character() {
    // Arrange
    let json = r#"{ F:"\uD83D\uDCA9"}"#;

    // Act
    let text = read_string(json);

    // Assert
    assert_eq!(text.unwrap(), "\u{1F4A9}");
}

#[test]
fn unknown_fields_are_skipped_on_request() {
    // Arrange: upstream also repeats two of the unknown fields, which is an
    // error here.
    let schema = compile_single("table T { str:string; i:int;} root_type T;")
        .unwrap()
        .schema;
    let json = r#"{ str:"test", unknown_string:"test", unknown_int:10, unknown_float:1.0,
        unknown_array: [ 1, 2, 3, 4], "unknown_object": { "i": 10 }, i:10}"#;
    let options = EncoderOptions {
        unknown_json: true,
        ..Default::default()
    };

    // Act
    let parsed = parse_json_text(json, false).unwrap();
    let binary = json_to_binary_with_opts(&parsed, &schema, "T", &options).unwrap();

    // Assert
    let read = binary_to_json(&binary, &schema, "T", &JsonOptions::default()).unwrap();
    assert_eq!(read, value!({"str": "test", "i": 10}));
}

#[test]
fn a_union_type_may_follow_the_value() {
    // Arrange
    let case = json(
        "table T { A:int; } union U { T } table V { X:U; } root_type V;",
        "{ X:{ A:1 }, X_type: T }",
    );

    // Act
    let result = read(&case);

    // Assert
    assert_eq!(result, Ok(()));
}

#[test]
fn a_union_value_from_another_namespace_is_named_with_its_namespace() {
    // Arrange
    let case = json(
        "namespace N; table A {} namespace; union U { N.A } table B { e:U; } root_type B;",
        "{ e_type: N_A, e: {} }",
    );

    // Act
    let result = read(&case);

    // Assert
    assert_eq!(result, Ok(()));
}

#[test]
fn an_underlying_type_of_a_union_is_accepted() {
    // Arrange
    let case = json(
        "table A {} table B {} union U : int {A = 1000, B} table C {test_union: U; } root_type C;",
        "{ test_union_type: B, test_union: {} }",
    );

    // Act
    let result = read(&case);

    // Assert
    assert_eq!(result, Ok(()));
}

#[test]
fn strings_and_vectors_of_scalars_and_structs_may_have_64_bit_offsets() {
    // Arrange
    let cases = [
        json(
            "table X { a:[uint8] (vector64); } root_type X;",
            "{ a:[1] }",
        ),
        json(
            "table X { a:[uint8] (offset64); } root_type X;",
            "{ a:[1] }",
        ),
        json("table X { a:string (offset64); } root_type X;", "{ a:'b' }"),
        json(
            "struct S { a:int; } table X { a:[S] (vector64); } root_type X;",
            "{ a:[{ a:1 }] }",
        ),
    ];

    for case in cases {
        // Act
        let result = read(&case);

        // Assert
        assert_eq!(result, Ok(()), "{}", case.schema);
    }
}

/// For the generators that would read such a type as one byte.
#[test]
fn an_underlying_type_of_a_union_other_than_ubyte_can_be_refused() {
    // Arrange
    let source = "table A {} table B {} union U : int {A, B} table C {test_union: U; }";

    let schema = compile_single(source).unwrap().schema;

    // Act
    let error = schema.require_ubyte_unions().unwrap_err().to_string();

    // Assert
    assert!(error.contains("underlying type"), "{error}");
}

/// For the generators of languages whose runtime has only 32-bit offsets.
#[test]
fn a_field_with_64_bit_offsets_can_be_refused() {
    // Arrange
    let source = include_str!("../../testdata/upstream/64bit/test_64bit.fbs");
    let schema = compile_single(source).unwrap().schema;

    // Act
    let error = schema.require_32_bit_offsets().unwrap_err().to_string();

    // Assert
    assert!(
        error.contains("64-bit offsets are not supported"),
        "{error}"
    );
}

#[test]
fn a_name_may_be_used_again_in_another_namespace() {
    // Arrange
    let cases = [
        schema("namespace A; table X {} namespace B; table X {}"),
        schema("namespace A; union X {} namespace B; union X {}"),
        schema("namespace A; table X {} namespace B; union X {}"),
        schema("namespace A; union X {} namespace B; table X {}"),
    ];

    // Act
    let accepted = accepted(&cases);

    // Assert
    assert_eq!(accepted.len(), cases.len(), "accepted: {accepted:#?}");
}

#[test]
fn string_and_vector_defaults_are_accepted() {
    // Arrange
    let cases = [
        schema("table Monster { mana: string = \"\"; }"),
        schema("table Monster { mana: string = \"mystr\"; }"),
        schema("table Monster { mana: string = \"  \"; }"),
        schema("table Monster { mana: string = \"null\"; }"),
        schema("table Monster { mana: [int] = []; }"),
        schema("table Monster { mana: [uint] = [  ]; }"),
        schema("table Monster { mana: [byte] = [\t\t\n]; }"),
        schema("enum E:int{}table Monster{mana:[E]=[];}"),
    ];

    // Act
    let accepted = accepted(&cases);

    // Assert
    assert_eq!(accepted.len(), cases.len(), "accepted: {accepted:#?}");
}

#[test]
fn valid_field_ids_and_names_are_accepted() {
    // Arrange
    let cases = [
        schema("table T{ f: int (id:0); }"),
        schema("union X{} table T{ u: X (id:1); }"),
        schema("union X{} table T{ u: X; }"),
        schema("table T{ nan: string; }"),
        schema("table T{ inf: string; }"),
        schema("table T{ inf: float = inf; }"),
        schema("table T{ nan: float = inf; }"),
    ];

    // Act
    let accepted = accepted(&cases);

    // Assert
    assert_eq!(accepted.len(), cases.len(), "accepted: {accepted:#?}");
}

#[test]
fn invalid_field_ids_are_rejected() {
    // Arrange
    let cases = [
        schema("table T{ f: int (id:text); }"),
        schema("table T{ f: int (id:\"text\"); }"),
        schema("table T{ f: int (id:0text); }"),
        schema("table T{ f: int (id:1.0); }"),
        schema("table T{ f: int (id:-1); g: int (id:0); }"),
        schema("table T{ f: int (id:129496726); }"),
        // A union takes two ids, one for its type.
        schema("union X{} table T{ u: X(id:0); table F{x:int;\n}"),
        schema("union X{} table T{ u: X(id:0); }"),
    ];

    // Act
    let accepted = accepted(&cases);

    // Assert
    assert!(accepted.is_empty(), "accepted: {accepted:#?}");
}
