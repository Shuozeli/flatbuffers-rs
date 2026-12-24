//! Partly ported from upstream `tests/flexbuffers_test.cpp` (Apache-2.0). The
//! bytes that the builder must write are from upstream's C++ builder.

use super::{
    json_to_flexbuffer, BitWidth, Builder, FlexBufferError, FlexType, Reference, TextOptions,
};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn from_json(json: &str) -> Vec<u8> {
    json_to_flexbuffer(json.as_bytes(), false, false).unwrap()
}

fn to_text(buffer: &[u8]) -> Result<String, FlexBufferError> {
    Reference::root(buffer)?.to_text(&TextOptions::default())
}

fn child<'a>(parent: &Reference<'a>, key: &str) -> Reference<'a> {
    parent.get(key).unwrap().unwrap()
}

fn element<'a>(parent: &Reference<'a>, index: usize) -> Reference<'a> {
    parent.index(index).unwrap().unwrap()
}

/// `{ vec: [ -100, "Fred", 4.0, <blob>, false, 4.0 ], bar: [ 1, 2, 300 ], ... }`
/// with every kind of vector.
fn mixed() -> Vec<u8> {
    let mut builder = Builder::new();
    let map = builder.start();
    builder.key(b"vec");
    let vector = builder.start();
    builder.int(-100);
    builder.string(b"Fred");
    builder.indirect_float(4.0);
    let shared = builder.last_value().unwrap();
    builder.blob(&[77]);
    builder.bool(false);
    builder.reuse_value(shared);
    builder.end_vector(vector).unwrap();
    builder.key(b"bar");
    let vector = builder.start();
    for value in [1, 2, 300] {
        builder.int(value);
    }
    builder.end_typed_vector(vector).unwrap();
    builder.key(b"bar3");
    let vector = builder.start();
    for value in [1, 2, 3] {
        builder.int(value);
    }
    builder.end_fixed_vector(vector).unwrap();
    builder.key(b"fl");
    let vector = builder.start();
    builder.double(1.5);
    builder.double(0.1);
    builder.end_fixed_vector(vector).unwrap();
    builder.key(b"bools");
    let vector = builder.start();
    builder.bool(true);
    builder.bool(false);
    builder.end_typed_vector(vector).unwrap();
    builder.key(b"foo");
    builder.double(100.0);
    builder.key(b"mymap");
    let inner = builder.start();
    builder.key(b"foo");
    builder.string(b"Fred");
    builder.end_map(inner).unwrap();
    builder.end_map(map).unwrap();
    builder.finish().unwrap()
}

#[test]
fn a_map_with_all_kinds_of_vectors_has_the_official_bytes() {
    // Act
    let buffer = mixed();

    // Assert
    assert_eq!(
        hex(&buffer),
        "76656300044672656400000000008040014d069c0f0905000c04142264682262617200000300010002002c\
         016261723300010203666c0000000000000000f83f9a9999999999b93f626f6f6c7300020100666f6f006d\
         796d617000010b0101015b140744381d321613690000090000000100000007000000520000004b00000031\
         0000004c0000000000c8422c0000007d0000002d4c904b0e2428232601"
    );
}

#[test]
fn indirect_values_have_the_official_bytes() {
    // Arrange
    let mut builder = Builder::new();
    let start = builder.start();
    builder.indirect_int(-70000);
    builder.indirect_uint(200);
    builder.indirect_uint(1 << 40);
    builder.indirect_double(0.1);
    builder.uint(65535);
    builder.null();
    builder.key("k\u{e9}".as_bytes());
    builder.float(0.1);
    builder.end_vector(start).unwrap();

    // Act
    let buffer = builder.finish().unwrap();

    // Assert
    assert_eq!(hex(&buffer), INDIRECT);
}

const INDIRECT: &str = "90eefeffc800000000000000000100009a9999999999b93f6bc3a900080000002000000020000000200000001c000000ffff00000000000020000000cdcccc3d1a1c1f230a02100e282a01";

#[test]
fn an_indirect_double_that_fits_into_a_float_keeps_its_value() {
    // Arrange
    let mut builder = Builder::new();
    builder.indirect_double(0.5);

    // Act
    let buffer = builder.finish().unwrap();

    // Assert
    let root = Reference::root(&buffer).unwrap();
    assert_eq!(root.as_f64(), Ok(Some(0.5)));
}

#[test]
fn a_minimum_width_gives_the_official_bytes() {
    // Arrange
    let mut builder = Builder::new();
    builder.force_minimum_width(BitWidth::W32);
    let outer = builder.start();
    builder.int(1);
    let keys = builder.start();
    for key in [b"a", b"b", b"a"] {
        builder.key(key);
    }
    builder.end_typed_vector(keys).unwrap();
    let empty = builder.start();
    builder.end_typed_vector(empty).unwrap();
    builder.end_vector(outer).unwrap();

    // Act
    let buffer = builder.finish().unwrap();

    // Assert
    assert_eq!(
        hex(&buffer),
        "6100620003000000080000000a00000010000000000000000300000001000000180000000c000000063a3a\
         0f2a01"
    );
}

#[test]
fn nested_vectors_have_the_official_size() {
    // Arrange
    let mut builder = Builder::new();
    let outer = builder.start();
    (0..130).for_each(|_| builder.uint(255));
    let inner = builder.start();
    (0..130).for_each(|_| builder.uint(255));
    let empty = builder.start();
    builder.end_vector(empty).unwrap();
    builder.end_vector(inner).unwrap();
    builder.end_vector(outer).unwrap();

    // Act
    let buffer = builder.finish().unwrap();

    // Assert
    assert_eq!(buffer.len(), 664);
}

#[test]
fn values_are_read_by_key_and_index() {
    // Arrange
    let buffer = mixed();

    // Act
    let map = Reference::root(&buffer).unwrap();

    // Assert
    assert_eq!(map.len(), Ok(7));
    let vector = child(&map, "vec");
    assert_eq!(vector.len(), Ok(6));
    assert_eq!(element(&vector, 0).as_i64(), Ok(Some(-100)));
    assert_eq!(element(&vector, 1).as_bytes(), Ok(Some(&b"Fred"[..])));
    assert_eq!(element(&vector, 2).as_f64(), Ok(Some(4.0)));
    assert_eq!(element(&vector, 3).flex_type(), FlexType::Blob);
    assert_eq!(element(&vector, 3).as_bytes(), Ok(Some(&[77][..])));
    assert_eq!(element(&vector, 4).as_bool(), Ok(Some(false)));
    assert_eq!(element(&vector, 5).as_f64(), Ok(Some(4.0)));
    assert!(vector.index(6).unwrap().is_none());
    assert_eq!(element(&child(&map, "bar"), 2).as_i64(), Ok(Some(300)));
    assert_eq!(child(&map, "bar3").len(), Ok(3));
    assert_eq!(element(&child(&map, "bar3"), 2).as_i64(), Ok(Some(3)));
    assert_eq!(child(&map, "bools").flex_type(), FlexType::VectorBool);
    assert_eq!(child(&map, "foo").as_f64(), Ok(Some(100.0)));
    assert!(map.get("unknown").unwrap().is_none());
}

#[test]
fn a_value_of_another_type_is_none() {
    // Arrange
    let buffer = from_json("[\"Fred\", 1]");
    let vector = Reference::root(&buffer).unwrap();

    // Act
    let number = element(&vector, 0).as_i64();
    let text = element(&vector, 1).as_bytes();

    // Assert
    assert_eq!(number, Ok(None));
    assert_eq!(text, Ok(None));
}

#[test]
fn equal_keys_and_strings_are_stored_once() {
    // Arrange
    let buffer = mixed();

    // Act
    let count = |text: &[u8]| buffer.windows(text.len()).filter(|w| *w == text).count();

    // Assert
    assert_eq!(count(b"Fred\0"), 1);
    assert_eq!(count(b"foo\0"), 1);
}

#[test]
fn json_survives_a_round_trip() {
    // Arrange
    let json = "{ a: [ 123, 456.0 ], b: \"hello\", c: true, d: false }";

    // Act
    let text = to_text(&from_json(json));

    // Assert
    assert_eq!(text.unwrap(), json);
}

#[test]
fn indented_text_has_one_value_per_line() {
    // Arrange
    let buffer = from_json("{ a: [ 123, 456.0 ], b: \"hello\", c: true, d: false }");
    let options = TextOptions {
        indent: Some("  ".to_string()),
        ..TextOptions::default()
    };

    // Act
    let text = Reference::root(&buffer).unwrap().to_text(&options);

    // Assert
    assert_eq!(
        text.unwrap(),
        "{\n  a: [\n    123,\n    456.0\n  ],\n  b: \"hello\",\n  c: true,\n  d: false\n}"
    );
}

#[test]
fn an_empty_vector_before_a_key_is_read() {
    // Arrange
    let mut builder = Builder::new();
    let map = builder.start();
    builder.key(b"vec");
    let vector = builder.start();
    builder.end_vector(vector).unwrap();
    builder.key(b"bool");
    builder.bool(true);
    builder.end_map(map).unwrap();

    // Act
    let text = to_text(&builder.finish().unwrap());

    // Assert
    assert_eq!(text.unwrap(), "{ bool: true, vec: [  ] }");
}

#[test]
fn special_floats_are_read_from_json() {
    // Arrange
    let json = "{ a: [1.0, nan, inf, infinity, -inf, +inf, -infinity, 8.0] }";

    // Act
    let buffer = from_json(json);

    // Assert
    let vector = child(&Reference::root(&buffer).unwrap(), "a");
    let values: Vec<f64> = (0..8)
        .map(|index| element(&vector, index).as_f64().unwrap().unwrap())
        .collect();
    assert!(values[1].is_nan());
    let inf = f64::INFINITY;
    assert_eq!(values[2..], [inf, inf, -inf, inf, -inf, 8.0]);
}

#[test]
fn long_strings_in_a_typed_vector_are_read_as_keys() {
    // Arrange: the type does not say how wide the sizes of the strings are.
    let long = [b'A'; 300];
    let mut builder = Builder::new();
    let vector = builder.start();
    builder.string(&long);
    builder.string(b"hello");
    builder.end_typed_vector(vector).unwrap();

    // Act
    let buffer = builder.finish().unwrap();

    // Assert
    assert_eq!(buffer.len(), 319);
    assert_eq!(hex(&buffer[302..]), "000568656c6c6f00020036010a00043d01");
    let vector = Reference::root(&buffer).unwrap();
    assert_eq!(element(&vector, 0).flex_type(), FlexType::Key);
    assert_eq!(element(&vector, 0).as_bytes(), Ok(Some(&long[..])));
    assert_eq!(element(&vector, 1).as_bytes(), Ok(Some(&b"hello"[..])));
}

#[test]
fn null_is_a_value() {
    // Arrange
    let buffer = from_json("{\"opt_field\": null }");

    // Act
    let map = Reference::root(&buffer).unwrap();

    // Assert
    assert!(child(&map, "opt_field").is_null());
    assert_eq!(to_text(&buffer).unwrap(), "{ opt_field: null }");
}

#[test]
fn vectors_that_cannot_be_typed_are_errors() {
    // Arrange
    let mut mixed = Builder::new();
    let mixed_start = mixed.start();
    mixed.int(1);
    mixed.bool(true);
    let mut unnamed = Builder::new();
    let unnamed_start = unnamed.start();
    unnamed.int(1);
    unnamed.int(2);

    // Act
    let mixed = mixed.end_typed_vector(mixed_start);
    let unnamed = unnamed.end_map(unnamed_start);

    // Assert
    assert!(matches!(mixed, Err(FlexBufferError::Build(_))));
    assert!(matches!(unnamed, Err(FlexBufferError::Build(_))));
}

#[test]
fn malformed_json_is_an_error() {
    // Arrange
    let nested = format!("{}{}", "[".repeat(65), "]".repeat(65));
    let sources = [
        "",
        "foo",
        "-foo",
        "{a:1 b:2}",
        "{a:1,a:2}",
        "[1",
        "[\"\\xff\"]",
        &nested,
    ];

    for source in sources {
        // Act
        let result = json_to_flexbuffer(source.as_bytes(), false, false);

        // Assert
        assert!(result.is_err(), "{source}");
    }
}

#[test]
fn strict_json_needs_quoted_keys_and_no_trailing_comma() {
    for source in ["{a:1}", "[1,]"] {
        // Act
        let relaxed = json_to_flexbuffer(source.as_bytes(), false, false);
        let strict = json_to_flexbuffer(source.as_bytes(), true, false);

        // Assert
        assert!(relaxed.is_ok(), "{source}");
        assert!(strict.is_err(), "{source}");
    }
}

/// Everything that a reader may do must end, without a panic.
fn read_all(buffer: &[u8]) {
    if let Ok(root) = Reference::root(buffer) {
        let _ = (root.as_i64(), root.as_u64(), root.as_f64(), root.as_bool());
        let _ = (root.as_bytes(), root.len(), root.keys(), root.get("foo"));
        let _ = root.index(1);
    }
    let _ = to_text(buffer);
}

#[test]
fn damaged_buffers_do_not_panic() {
    // Arrange
    let buffer = mixed();

    // Act
    for length in 0..buffer.len() {
        read_all(&buffer[..length]);
        read_all(&buffer[length..]);
    }
    for position in 0..buffer.len() {
        for value in 0..=u8::MAX {
            let mut damaged = buffer.clone();
            damaged[position] = value;
            read_all(&damaged);
        }
    }

    // Assert: a buffer that is cut off at the front has offsets out of it.
    assert!(to_text(&buffer[buffer.len() - 3..]).is_err());
}

#[test]
fn a_vector_that_contains_itself_is_too_deep() {
    // Arrange: a vector with one element, whose offset leads to itself.
    let buffer = [1, 0, 0x28, 2, 0x28, 1];

    // Act
    let text = to_text(&buffer);

    // Assert
    assert!(text.is_err(), "{text:?}");
}

#[test]
fn a_small_buffer_with_a_huge_text_is_refused() {
    // Arrange: each vector holds the previous one ten times.
    let mut builder = Builder::new();
    let start = builder.start();
    builder.end_vector(start).unwrap();
    for _ in 0..30 {
        let value = builder.last_value().unwrap();
        let start = builder.start();
        (0..10).for_each(|_| builder.reuse_value(value));
        // The first one stays on the stack; drop it by putting it inside.
        builder.end_vector(start - 1).unwrap();
    }
    let buffer = builder.finish().unwrap();

    // Act
    let text = to_text(&buffer);

    // Assert
    assert_eq!(text, Err(FlexBufferError::TooLarge));
}
