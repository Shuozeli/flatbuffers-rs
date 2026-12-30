// The cases of upstream `tests/test.cpp`, `json_test.cpp`, `monster_test.cpp`,
// `evolution_test.cpp`, `reflection_test.cpp` and `alignment_test.cpp`,
// FlatBuffers v26.12.11, that are not about the C++ API.
// Copyright 2014 Google Inc., Apache License 2.0.

//! Schemas, binary schemas and JSON from the upstream files.

use std::path::{Path, PathBuf};

use flatc_rs_compiler::schema::resolved::ResolvedSchema;
use flatc_rs_compiler::{
    bfbs::{deserialize_resolved_schema, serialize_schema, set_project_root},
    check_private_leak, compile, compile_single,
    conform::check_conform,
    flexbuffers::Reference,
    json::{binary_to_json, format_json_text, json_to_binary, parse_json_text, JsonOptions},
    CompilerOptions,
};

macro_rules! generated {
    ($name:ident) => {
        #[allow(
            dead_code,
            unused_imports,
            non_camel_case_types,
            non_snake_case,
            clippy::all
        )]
        mod $name {
            include!(concat!(
                env!("OUT_DIR"),
                "/",
                stringify!($name),
                "_generated.rs"
            ));
        }
    };
}
generated!(monster_test);
generated!(monster_extra);
generated!(alignment_test);
generated!(evolution_v1);
generated!(evolution_v2);
generated!(optional_scalars);
generated!(arrays_test);

use monster_test::my_game::example::{self, Color, Monster, MonsterArgs};

fn data() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../testdata/upstream")
}

fn text(name: &str) -> String {
    let path = data().join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn bytes(name: &str) -> Vec<u8> {
    let path = data().join(name);
    std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn try_load(name: &str) -> Result<ResolvedSchema, String> {
    let options = CompilerOptions {
        include_paths: vec![data(), data().join("include_test")],
        ignore_root_type: false,
    };
    compile(&[data().join(name)], &options)
        .map(|result| result.schema)
        .map_err(|error| error.to_string())
}

fn load(name: &str) -> ResolvedSchema {
    try_load(name).unwrap()
}

fn load_binary(name: &str) -> ResolvedSchema {
    deserialize_resolved_schema(&bytes(name)).unwrap()
}

fn root(schema: &ResolvedSchema) -> String {
    schema.objects[schema.root_table_index.unwrap()].fully_qualified_name()
}

fn encode(schema: &ResolvedSchema, json: &str) -> Result<Vec<u8>, String> {
    let value = parse_json_text(json, false)?;
    json_to_binary(&value, schema, &root(schema)).map_err(|error| error.to_string())
}

fn decode(schema: &ResolvedSchema, binary: &[u8], options: &JsonOptions) -> String {
    let value = binary_to_json(binary, schema, &root(schema), options).unwrap();
    format_json_text(&value, options.strict_json).unwrap() + "\n"
}

fn with_defaults() -> JsonOptions {
    JsonOptions {
        output_defaults: true,
        ..Default::default()
    }
}

/// A monster with only a name and a color.
fn monster_with_color(color: Color) -> Vec<u8> {
    let mut builder = flatbuffers::FlatBufferBuilder::new();
    let name = Some(builder.create_string("monster"));
    let args = MonsterArgs {
        name,
        color,
        ..Default::default()
    };
    let monster = Monster::create(&mut builder, &args);
    example::finish_monster_buffer(&mut builder, monster);
    builder.finished_data().to_vec()
}

// ---------------------------------------------------------------------------
// json_test.cpp
// ---------------------------------------------------------------------------

#[test]
fn defaults_are_written_on_request() {
    // Arrange
    let schema = load("monster_test.fbs");
    let monster = monster_with_color(Color::Blue);

    // Act
    let json = decode(&schema, &monster, &with_defaults());

    // Assert
    assert!(json.contains("color: \"Blue\""), "{json}");
    assert!(json.contains("testf: 3.14159,"), "{json}");
}

#[test]
fn a_combination_of_flags_is_written_by_name() {
    // Arrange
    let schema = load("monster_test.fbs");
    let monster = monster_with_color(Color::Blue | Color::Red);

    // Act
    let json = decode(&schema, &monster, &JsonOptions::default());

    // Assert
    assert!(json.contains("color: \"Red Blue\""), "{json}");
}

#[test]
fn a_combination_with_an_unknown_flag_is_written_as_a_number() {
    // Arrange
    let schema = load("monster_test.fbs");
    let monster = monster_with_color(Color::from_bits_retain(1 << 2) | Color::Blue | Color::Red);

    // Act
    let json = decode(&schema, &monster, &JsonOptions::default());

    // Assert
    assert!(json.contains("color: 13"), "{json}");
}

#[test]
fn optional_scalars_are_written_as_they_were_read() {
    // Arrange
    let schema = load("optional_scalars.fbs");
    let json = text("optional_scalars.json");

    // Act
    let binary = encode(&schema, &json).unwrap();

    // Assert
    optional_scalars::optional_scalars::root_as_scalar_stuff(&binary).unwrap();
    assert_eq!(decode(&schema, &binary, &JsonOptions::default()), json);
}

#[test]
fn absent_optional_scalars_are_written_as_null_with_the_defaults() {
    // Arrange
    let schema = load("optional_scalars.fbs");
    let json = text("optional_scalars_defaults.json");

    // Act
    let binary = encode(&schema, &json).unwrap();

    // Assert
    assert_eq!(decode(&schema, &binary, &with_defaults()), json);
}

#[test]
fn a_name_that_is_not_a_string_is_rejected() {
    // Arrange
    let schema = load_binary("monster_test.bfbs");
    let invalid = [
        "",
        "{name: 1}",
        "{name:+1}",
        "{name:-1}",
        "{name:-f}",
        "{name:+f}",
    ];

    // Act
    let accepted: Vec<_> = invalid
        .iter()
        .filter(|json| encode(&schema, json).is_ok())
        .collect();

    // Assert
    assert!(accepted.is_empty(), "accepted: {accepted:?}");
    encode(&schema, "{name:\"monster\"}").unwrap();
}

#[test]
fn a_vector_of_keyed_tables_is_sorted_for_lookup() {
    // Arrange
    let schema = load_binary("monster_test.bfbs");
    let json = r#"{
        "name": "lookupTest",
        "testarrayoftables": [{"name": "aaa"}, {"name": "ccc"}, {"name": "bbb"}]
    }"#;

    // Act
    let binary = encode(&schema, json).unwrap();

    // Assert
    let monster = example::root_as_monster(&binary).unwrap();
    let monsters = monster.testarrayoftables().unwrap();
    for name in ["aaa", "bbb", "ccc"] {
        let found = monsters.lookup_by_key(name, |m, key| m.key_compare_with_value(key));
        assert!(found.is_some(), "{name}");
    }
}

#[test]
fn a_struct_in_a_union_is_written_as_it_was_read() {
    // Arrange
    let schema = compile_single(
        "struct MyStruct { field: int; }
         union UnionWithStruct { MyStruct }
         table JsonUnionStructTest { union_with_struct: UnionWithStruct; }
         root_type JsonUnionStructTest;",
    )
    .unwrap()
    .schema;
    let json = "{
  union_with_struct_type: \"MyStruct\",
  union_with_struct: {
    field: 12345
  }
}
";

    // Act
    let binary = encode(&schema, json).unwrap();

    // Assert
    assert_eq!(decode(&schema, &binary, &JsonOptions::default()), json);
}

// ---------------------------------------------------------------------------
// test.cpp
// ---------------------------------------------------------------------------

#[test]
fn a_vector_of_keyed_structs_is_sorted() {
    // Arrange
    let schema = load("monster_test.fbs");

    // Act
    let binary = encode(&schema, &text("monsterdata_test.json")).unwrap();

    // Assert
    let monster = example::root_as_monster(&binary).unwrap();
    let abilities = monster.testarrayofsortedstruct().unwrap();
    let read: Vec<_> = abilities.iter().map(|a| (a.id(), a.distance())).collect();
    assert_eq!(read, [(0, 45), (1, 21), (5, 12)]);
}

#[test]
fn the_same_names_in_the_namespaces_of_two_files_are_accepted() {
    // Act
    let result = try_load("name_clash_test/valid_test1.fbs");

    // Assert
    assert!(result.is_ok(), "{result:?}");
}

#[test]
fn a_table_and_a_union_of_the_same_name_in_two_files_are_rejected() {
    // Act
    let result = try_load("name_clash_test/invalid_test1.fbs");

    // Assert
    assert!(result.is_err());
}

#[test]
fn an_unknown_enum_value_in_a_nested_buffer_is_rejected() {
    // Arrange
    let schema = load("monster_test.fbs");
    let json = |color: &str| {
        format!(
            "{{ name: \"Bender\", testnestedflatbuffer: {{ name: \"Leela\", color: \"{color}\"}}}}"
        )
    };

    // Act
    let result = encode(&schema, &json("nonexistent"));

    // Assert
    assert!(result.unwrap_err().contains("nonexistent"));
    encode(&schema, &json("Red")).unwrap();
}

#[test]
fn a_vector_of_unions_with_structs_and_strings_is_written_as_it_was_read() {
    // Arrange
    let schema = load("union_vector/union_vector.fbs");
    let json = "{
  main_character_type: \"Rapunzel\",
  main_character: {
    hair_length: 6
  },
  characters_type: [
    \"Belle\",
    \"MuLan\",
    \"BookFan\",
    \"Other\",
    \"Unused\"
  ],
  characters: [
    {
      books_read: 7
    },
    {
      sword_attack_damage: 5
    },
    {
      books_read: 2
    },
    \"Other\",
    \"Unused\"
  ]
}
";

    // Act
    let binary = encode(&schema, &text("union_vector/union_vector.json")).unwrap();

    // Assert
    assert_eq!(decode(&schema, &binary, &JsonOptions::default()), json);
}

#[test]
fn a_struct_in_a_union_is_named_without_quotes() {
    // Arrange
    let schema = compile_single(
        "struct Bool { b:bool; } union Any { Bool } table Root { a:Any; } root_type Root;",
    )
    .unwrap()
    .schema;

    // Act
    let result = encode(&schema, "{a_type:Bool,a:{b:true}}");

    // Assert
    assert!(result.is_ok(), "{result:?}");
}

fn check_fixed_length_arrays(schema: &ResolvedSchema) {
    // Arrange
    let first = encode(schema, &text("arrays_test.golden")).unwrap();
    let json = decode(schema, &first, &JsonOptions::default());

    // Act
    let second = encode(schema, &json).unwrap();

    // Assert
    arrays_test::my_game::example::root_as_array_table(&first).unwrap();
    assert_eq!(first, second);
}

#[test]
fn fixed_length_arrays_are_written_as_they_were_read() {
    check_fixed_length_arrays(&load("arrays_test.fbs"));
}

#[test]
fn fixed_length_arrays_are_written_as_they_were_read_with_a_binary_schema() {
    check_fixed_length_arrays(&load_binary("arrays_test.bfbs"));
}

const NO_LEAK: &[&str] = &[
    "table Monster (private) { mana: int; } struct ABC (private) { mana: int; }",
    "table Monster { mana: int; } struct ABC { mana: int; }",
    "table Monster (private) { mana: int; } struct ABC (private) { mana: int; }
     union Any (private) { Monster, ABC }",
    "table Monster { mana: int; } struct ABC { mana: int; } union Any { Monster, ABC }",
    "table Monster (private) { mana: int; } struct ABC (private) { mana: int; }
     enum Race:byte (private) { None = -1, Human = 0, }",
    "table Monster { mana: int; } struct ABC { mana: int; }
     enum Race:byte { None = -1, Human = 0, }",
    "table Monster (private) { mana: int; } struct ABC (private) { mana: int; }
     enum Race:byte (private) { None = -1, Human = 0, } union Any (private) { Monster, ABC }",
    "table Monster { mana: int; } struct ABC { mana: int; }
     enum Race:byte { None = -1, Human = 0, } union Any { Monster, ABC }",
    "table Monster (private) { mana: int; } struct ABC { mana: int; }",
    "table Monster (private) { mana: int; } struct ABC { mana: int; }
     enum Race:byte { None = -1, Human = 0, }",
    "enum Race:byte { None = -1, Human = 0, } table Monster { mana: int; }
     struct ABC { mana: int; type: Race; }",
];

const LEAK: &[&str] = &[
    "table Monster (private) { mana: int; } struct ABC { mana: int; }
     union Any { Monster, ABC }",
    "table Monster (private) { mana: int; } struct ABC (private) { mana: int; }
     enum Race:byte { None = -1, Human = 0, } union Any { Monster, ABC }",
    "table Monster { mana: int; ab: ABC; } struct ABC (private) { mana: int; }",
    "enum Race:byte (private) { None = -1, Human = 0, } table Monster { mana: int; }
     struct ABC { mana: int; type: Race; }",
];

fn leaks(source: &str) -> bool {
    let schema = compile_single(source).unwrap().schema;
    check_private_leak(&schema).is_err()
}

#[test]
fn private_types_in_private_types_are_accepted() {
    // Act
    let rejected: Vec<_> = NO_LEAK.iter().filter(|source| leaks(source)).collect();

    // Assert
    assert!(rejected.is_empty(), "rejected: {rejected:#?}");
}

#[test]
fn private_types_in_public_types_are_rejected() {
    // Act
    let accepted: Vec<_> = LEAK.iter().filter(|source| !leaks(source)).collect();

    // Assert
    assert!(accepted.is_empty(), "accepted: {accepted:#?}");
}

// ---------------------------------------------------------------------------
// monster_test.cpp
// ---------------------------------------------------------------------------

fn check_monster_text(schema: &ResolvedSchema) {
    // Arrange
    let json = text("monsterdata_test.golden");

    // Act
    let binary = encode(schema, &json).unwrap();

    // Assert
    let monster = example::root_as_monster(&binary).unwrap();
    let nested = monster.testnestedflatbuffer_nested_flatbuffer().unwrap();
    assert_eq!(nested.name(), "NestedMonster");
    let flex = Reference::root(monster.flex().unwrap().bytes()).unwrap();
    assert_eq!(flex.as_i64(), Ok(Some(1234)));
    assert_eq!(decode(schema, &binary, &JsonOptions::default()), json);
}

#[test]
fn a_monster_is_written_as_it_was_read() {
    check_monster_text(&load("monster_test.fbs"));
}

#[test]
fn a_monster_is_written_as_it_was_read_with_a_binary_schema() {
    check_monster_text(&load_binary("monster_test.bfbs"));
}

#[test]
fn unicode_text_is_written_without_escapes() {
    // Arrange
    let schema = load("monster_test.fbs");
    let json = text("unicode_test.json");
    let options = JsonOptions {
        strict_json: true,
        ..Default::default()
    };

    // Act
    let binary = encode(&schema, &json).unwrap();

    // Assert
    assert_eq!(decode(&schema, &binary, &options), json);
}

#[test]
fn an_upstream_binary_with_unicode_text_is_read() {
    // Arrange
    let schema = load("monster_test.fbs");
    let expected = parse_json_text(&text("unicode_test.json"), true).unwrap();

    // Act
    let read = binary_to_json(
        &bytes("unicode_test.mon"),
        &schema,
        &root(&schema),
        &JsonOptions::default(),
    );

    // Assert
    assert_eq!(read.unwrap(), expected);
}

#[test]
fn defaults_that_are_not_numbers_are_written() {
    // Arrange
    let schema = load("monster_extra.fbs");
    let mut builder = flatbuffers::FlatBufferBuilder::new();
    let extra = monster_extra::my_game::MonsterExtra::create(&mut builder, &Default::default());
    monster_extra::my_game::finish_monster_extra_buffer(&mut builder, extra);

    // Act
    let json = decode(&schema, builder.finished_data(), &with_defaults());

    // Assert: `flatc` writes them without quotes, and reads both.
    for (field, value) in [
        ("f0", "nan"),
        ("f1", "nan"),
        ("f2", "inf"),
        ("f3", "-inf"),
        ("d0", "nan"),
        ("d1", "nan"),
        ("d2", "inf"),
        ("d3", "-inf"),
    ] {
        assert!(
            json.contains(&format!("{field}: \"{value}\"")),
            "{field}: {json}"
        );
    }
}

#[test]
fn values_that_are_not_numbers_are_read() {
    // Arrange
    let schema = load("monster_extra.fbs");

    // Act
    let binary = encode(&schema, &text("monsterdata_extra.json")).unwrap();

    // Assert
    let extra = monster_extra::my_game::root_as_monster_extra(&binary).unwrap();
    assert!(extra.f0().is_nan() && extra.f1().is_nan());
    assert_eq!((extra.f2(), extra.f3()), (f32::INFINITY, f32::NEG_INFINITY));
    assert!(extra.d0().is_nan() && extra.d3().is_nan());
    assert_eq!((extra.d1(), extra.d2()), (f64::INFINITY, f64::NEG_INFINITY));
    let fvec: Vec<_> = extra.fvec().unwrap().iter().collect();
    assert_eq!(fvec[..3], [1.0, f32::NEG_INFINITY, f32::INFINITY]);
    assert!(fvec.len() == 4 && fvec[3].is_nan());
    let dvec: Vec<_> = extra.dvec().unwrap().iter().collect();
    assert_eq!(dvec[..3], [2.0, f64::INFINITY, f64::NEG_INFINITY]);
    assert!(dvec.len() == 4 && dvec[3].is_nan());
}

#[test]
fn a_size_prefixed_monster_is_read_and_a_truncated_one_rejected() {
    // Arrange
    let mut builder = flatbuffers::FlatBufferBuilder::new();
    let name = Some(builder.create_string("bob"));
    let args = MonsterArgs {
        name,
        mana: 200,
        hp: 300,
        ..Default::default()
    };
    let monster = Monster::create(&mut builder, &args);
    example::finish_size_prefixed_monster_buffer(&mut builder, monster);
    let buffer = builder.finished_data();

    // Act
    let monster = example::size_prefixed_root_as_monster(buffer).unwrap();

    // Assert
    assert_eq!((monster.mana(), monster.hp()), (200, 300));
    assert_eq!(monster.name(), "bob");
    let prefix = u32::from_le_bytes(buffer[..4].try_into().unwrap());
    assert_eq!(prefix as usize, buffer.len() - 4);
    let truncated = &buffer[..buffer.len() - 10];
    assert!(example::size_prefixed_root_as_monster(truncated).is_err());
}

#[test]
fn type_aliases_hold_the_limits_of_their_types() {
    // Arrange
    let mut builder = flatbuffers::FlatBufferBuilder::new();
    let args = example::TypeAliasesArgs {
        i8_: i8::MIN,
        u8_: u8::MAX,
        i16_: i16::MIN,
        u16_: u16::MAX,
        i32_: i32::MIN,
        u32_: u32::MAX,
        i64_: i64::MIN,
        u64_: u64::MAX,
        f32_: 2.3,
        f64_: 2.3,
        ..Default::default()
    };
    let aliases = example::TypeAliases::create(&mut builder, &args);
    builder.finish(aliases, None);

    // Act
    let read = flatbuffers::root::<example::TypeAliases>(builder.finished_data()).unwrap();

    // Assert
    assert_eq!((read.i8_(), read.u8_()), (i8::MIN, u8::MAX));
    assert_eq!((read.i16_(), read.u16_()), (i16::MIN, u16::MAX));
    assert_eq!((read.i32_(), read.u32_()), (i32::MIN, u32::MAX));
    assert_eq!((read.i64_(), read.u64_()), (i64::MIN, u64::MAX));
    assert_eq!((read.f32_(), read.f64_()), (2.3, 2.3));
}

// ---------------------------------------------------------------------------
// evolution_test.cpp
// ---------------------------------------------------------------------------

fn evolution(version: u8) -> Vec<u8> {
    let schema = load(&format!("evolution_test/evolution_v{version}.fbs"));
    // `flatc` takes the type of `j`, which the file leaves out, from `c`.
    let json = text(&format!("evolution_test/evolution_v{version}.json"))
        .replace("\"j\":", "\"j_type\": \"TableB\", \"j\":");
    let value = parse_json_text(&json, false).unwrap();
    json_to_binary(&value, &schema, &root(&schema)).unwrap()
}

#[test]
fn old_data_is_read_with_a_new_schema() {
    use evolution_v2::evolution::v2;

    // Arrange
    let binary = evolution(1);

    // Act
    let root = v2::root_as_root(&binary).unwrap();

    // Assert
    assert!(root.k().is_none());
    assert_eq!(root.l(), 56);
    assert!(root.e().unwrap().c().is_none());
    assert!(root.c_as_table_c().is_none());
    assert_eq!(root.c_type(), v2::Union::TableB);
    assert_eq!(root.ff().unwrap().a(), 16);
}

#[test]
fn new_data_is_read_with_an_old_schema() {
    use evolution_v1::evolution::v1;

    // Arrange
    let binary = evolution(2);

    // Act
    let root = v1::root_as_root(&binary).unwrap();

    // Assert
    assert_eq!(root.c_type().0, 3);
    assert!(root.c().is_some());
    assert_eq!(root.d().0, 3);
    assert_eq!(root.a(), 0);
    assert_eq!(root.f().unwrap().a(), 35);
}

#[test]
fn a_deprecated_union_has_a_deprecated_type_field() {
    // Arrange
    let schema = load("evolution_test/evolution_v2.fbs");
    let root = &schema.objects[schema.root_table_index.unwrap()];

    // Act
    let field = root.fields.iter().find(|f| f.name == "j_type").unwrap();

    // Assert
    assert!(field.is_deprecated);
}

/// The messages for the evolution from the first schema to the second.
fn conform(base: &str, current: &str) -> String {
    let schema = |source| compile_single(source).unwrap().schema;
    match check_conform(&schema(current), &schema(base)) {
        Ok(()) => String::new(),
        Err(errors) => errors
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

#[test]
fn incompatible_changes_are_named() {
    // Arrange
    let base = "table T { A:int; } enum E:byte { A }";
    let base2 = "enum E:byte { A } table T2 { f:E; }";
    let with_32_bit_offsets = "table T { a:[uint8]; b:string; }";
    let cases = [
        (base, "table T { A:byte; }", "types differ for field: T.A"),
        (
            base,
            "table T { B:int; A:int; }",
            "offsets differ for field: T.A",
        ),
        (
            base,
            "table T { A:int = 1; }",
            "defaults differ for field: T.A",
        ),
        (
            base,
            "table T { B:float; }",
            "field renamed to different type: T.B (renamed from T.A)",
        ),
        (base, "enum E:byte { B, A }", "values differ for enum: A"),
        (base, "table T { }", "field deleted: T.A"),
        (base, "table T { B:int; }", ""),
        (
            base2,
            "enum E:int32 { A } table T2 { df:byte; f:E; }",
            "field renamed to different type: T2.df (renamed from T2.f)",
        ),
        (
            "enum E:int32 {A}",
            "enum E: byte {A}",
            "underlying type differ for enum: E",
        ),
        (
            "table A {} table B {} union C {A, B}",
            "table A {} table B {} union C:int32 {A, B}",
            "underlying type differ for union: C",
        ),
        (
            with_32_bit_offsets,
            "table T { a:[uint8] (vector64); b:string; }",
            "types differ for field: T.a",
        ),
        (
            with_32_bit_offsets,
            "table T { a:[uint8] (offset64); b:string; }",
            "offset types differ for field: T.a",
        ),
        (
            with_32_bit_offsets,
            "table T { a:[uint8]; b:string (offset64); }",
            "offset types differ for field: T.b",
        ),
        (
            "table T { a:[uint8] (vector64); b:string; }",
            with_32_bit_offsets,
            "types differ for field: T.a",
        ),
        (
            "table T { a:[uint8] (offset64); b:string; }",
            with_32_bit_offsets,
            "offset types differ for field: T.a",
        ),
        (
            "table T { a:[uint8]; b:string (offset64); }",
            with_32_bit_offsets,
            "offset types differ for field: T.b",
        ),
    ];

    for (base, current, expected) in cases {
        // Act
        let messages = conform(base, current);

        // Assert
        assert!(
            messages.contains(expected) && messages.is_empty() == expected.is_empty(),
            "{current}: {messages}"
        );
    }
}

// ---------------------------------------------------------------------------
// reflection_test.cpp
// ---------------------------------------------------------------------------

/// Our binary schema of the monster, read with the upstream reflection types.
fn with_binary_schema(check: impl Fn(flatc_rs_compiler::reflection::reflection::Schema)) {
    let mut schema = load("monster_test.fbs");
    let project_root = data().canonicalize().unwrap();
    set_project_root(&mut schema, Some(&project_root), false);
    let binary = serialize_schema(&schema).unwrap();
    check(flatc_rs_compiler::reflection::reflection::root_as_schema(&binary).unwrap());
}

#[test]
fn a_binary_schema_names_the_files_of_the_project() {
    with_binary_schema(|schema| {
        // Act
        let files = schema.fbs_files().unwrap();
        let read: Vec<(&str, Vec<&str>)> = files
            .iter()
            .map(|f| {
                (
                    f.filename(),
                    f.included_filenames().unwrap().iter().collect(),
                )
            })
            .collect();

        // Assert
        let test1 = "//include_test/include_test1.fbs";
        let test2 = "//include_test/sub/include_test2.fbs";
        let root = schema.root_table().unwrap();
        assert_eq!(root.name(), "MyGame.Example.Monster");
        assert_eq!(root.declaration_file(), Some("//monster_test.fbs"));
        assert_eq!(
            read,
            [
                (test1, vec![test1, test2]),
                (test2, vec![test1, test2]),
                ("//monster_test.fbs", vec![test1]),
            ]
        );
    });
}

#[test]
fn the_types_of_a_binary_schema_are_found_by_name() {
    with_binary_schema(|schema| {
        // Act
        let object = |name: &str| {
            let found = schema
                .objects()
                .lookup_by_key(name, |o, key| o.key_compare_with_value(key));
            found.unwrap_or_else(|| panic!("{name}"))
        };
        let from_include = schema
            .enums()
            .lookup_by_key("MyGame.OtherNameSpace.FromInclude", |e, key| {
                e.key_compare_with_value(key)
            });

        // Assert
        let test2 = Some("//include_test/sub/include_test2.fbs");
        assert_eq!(
            object("TableA").declaration_file(),
            Some("//include_test/include_test1.fbs")
        );
        assert_eq!(
            object("MyGame.OtherNameSpace.Unused").declaration_file(),
            test2
        );
        assert_eq!(from_include.unwrap().declaration_file(), test2);
    });
}

#[test]
fn the_fields_of_a_binary_schema_are_described() {
    use flatc_rs_compiler::reflection::reflection::BaseType;

    with_binary_schema(|schema| {
        // Arrange
        let fields = schema.root_table().unwrap().fields();
        let field = |name: &str| {
            let found = fields.lookup_by_key(name, |f, key| f.key_compare_with_value(key));
            found.unwrap_or_else(|| panic!("{name}"))
        };

        // Act
        let (hp, friendly, pos) = (field("hp"), field("friendly"), field("pos"));

        // Assert
        assert_eq!((hp.id(), hp.type_().base_type()), (2, BaseType::Short));
        let priority = friendly
            .attributes()
            .unwrap()
            .lookup_by_key("priority", |a, key| a.key_compare_with_value(key));
        assert!(priority.is_some());
        assert_eq!(pos.type_().base_type(), BaseType::Obj);
        let pos_type = schema.objects().get(pos.type_().index() as usize);
        assert_eq!(pos_type.name(), "MyGame.Example.Vec3");
        assert!(!hp.optional() && pos.optional() && !field("name").optional());
    });
}

/// A schema as read back from its binary form, with only the attributes that
/// `flatc` writes: the ones declared by the schema.
fn without_builtin_attributes(mut schema: ResolvedSchema) -> ResolvedSchema {
    const DECLARED: [&str; 1] = ["priority"];
    let objects = schema.objects.iter_mut();
    let fields = objects.flat_map(|object| {
        object.attributes = None;
        object.fields.iter_mut()
    });
    for field in fields {
        if let Some(attributes) = &mut field.attributes {
            attributes
                .entries
                .retain(|a| DECLARED.contains(&a.key.as_deref().unwrap_or("")));
        }
        field.attributes.take_if(|a| a.entries.is_empty());
    }
    for enum_def in &mut schema.enums {
        enum_def.attributes = None;
    }
    schema
}

/// Compares our binary form of `<name>.fbs` with the upstream `<name>.bfbs`.
fn check_binary_schema(name: &str, project_root: &str) {
    // Arrange
    let upstream = without_builtin_attributes(load_binary(&format!("{name}.bfbs")));
    let mut schema = load(&format!("{name}.fbs"));
    let project_root = data().join(project_root).canonicalize().unwrap();
    set_project_root(&mut schema, Some(&project_root), false);

    // Act
    let binary = serialize_schema(&schema).unwrap();

    // Assert: as text, since a default may be NaN.
    let ours = without_builtin_attributes(deserialize_resolved_schema(&binary).unwrap());
    let (ours, upstream) = (format!("{ours:#?}"), format!("{upstream:#?}"));
    let mut lines = ours.lines().zip(upstream.lines()).enumerate();
    if let Some((line, (our, their))) = lines.find(|(_, (our, their))| our != their) {
        let context: Vec<_> = ours
            .lines()
            .skip(line.saturating_sub(12))
            .take(12)
            .collect();
        panic!("{}\n ours: {our}\ntheirs: {their}", context.join("\n"));
    }
    assert_eq!(ours.len(), upstream.len());
}

#[test]
fn the_binary_schema_of_the_monster_is_the_upstream_one() {
    check_binary_schema("monster_test", ".");
}

#[test]
fn the_binary_schema_of_the_arrays_is_the_upstream_one() {
    check_binary_schema("arrays_test", ".");
}

// ---------------------------------------------------------------------------
// alignment_test.cpp
// ---------------------------------------------------------------------------

#[test]
fn vectors_of_small_structs_are_aligned() {
    use alignment_test::{
        BadAlignmentLarge, BadAlignmentRoot, BadAlignmentRootArgs, BadAlignmentSmall, OuterLarge,
        OuterLargeArgs,
    };

    // Arrange
    let mut builder = flatbuffers::FlatBufferBuilder::new();
    let large = BadAlignmentLarge::new(1);
    let outer = OuterLarge::create(
        &mut builder,
        &OuterLargeArgs {
            large: Some(&large),
        },
    );
    let small = builder.create_vector(&[BadAlignmentSmall::new(1, 2, 3); 9]);
    let args = BadAlignmentRootArgs {
        large: Some(outer),
        small: Some(small),
    };
    let root = BadAlignmentRoot::create(&mut builder, &args);
    builder.finish(root, None);

    // Act
    let result = flatbuffers::root::<BadAlignmentRoot>(builder.finished_data());

    // Assert
    assert_eq!(result.unwrap().small().unwrap().len(), 9);
}

#[test]
fn structs_of_two_and_three_bytes_are_read_from_json() {
    // Arrange
    let schema = load("alignment_test.fbs");

    let vectors = r#"{
        even_structs: [{var_0: 2, var_1: 1}, {var_0: 3, var_1: 1}, {var_0: 4, var_1: 1}],
        odd_structs: [
            {var_0: 6, var_1: 5, var_2: 4},
            {var_0: 9, var_1: 8, var_2: 7},
            {var_0: 1, var_1: 2, var_2: 3}
        ]
    }"#;

    // Act
    let binary = encode(&schema, vectors).unwrap();

    // Assert
    let read = alignment_test::root_as_small_structs(&binary).unwrap();
    let even = read.even_structs().unwrap();
    let even: Vec<_> = even.iter().map(|s| (s.var_0(), s.var_1())).collect();
    let odd = read.odd_structs().unwrap();
    let odd: Vec<_> = odd
        .iter()
        .map(|s| (s.var_0(), s.var_1(), s.var_2()))
        .collect();
    assert_eq!(even, [(2, 1), (3, 1), (4, 1)]);
    assert_eq!(odd, [(6, 5, 4), (9, 8, 7), (1, 2, 3)]);
}
