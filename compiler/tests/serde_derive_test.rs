extern crate flatbuffers;
extern crate serde;
extern crate serde_json;

#[allow(dead_code, unused_imports, non_camel_case_types, non_snake_case)]
mod serde_test_generated {
    include!("../testdata/serde_codegen_golden/serde_test.expected");
}

#[test]
fn test_enum_serialization() {
    use serde_test_generated::serde_test::Color;
    let c = Color::Red;
    let json = serde_json::to_string(&c).unwrap();
    assert_eq!(json, r#""Red""#);

    let c2: Color = serde_json::from_str(r#""Green""#).unwrap();
    assert_eq!(c2, Color::Green);
}

#[test]
fn test_bitflags_serialization() {
    use serde_test_generated::serde_test::Flags;
    let f = Flags::A | Flags::C;
    let json = serde_json::to_string(&f).unwrap();
    assert_eq!(json, "5");
}

#[test]
fn test_struct_serialization() {
    use serde_test_generated::serde_test::Vec3;
    let v = Vec3::new(1.0, 2.0, 3.0);
    let json = serde_json::to_string(&v).unwrap();
    assert!(json.contains(r#""x":1.0"#));
    assert!(json.contains(r#""y":2.0"#));
    assert!(json.contains(r#""z":3.0"#));
}
