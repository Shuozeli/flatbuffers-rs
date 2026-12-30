//! Compiles generated Rust in crates of its own and runs it: defaults that need
//! escapes, arrays of more than 32 elements, and code in several files.

use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::TempDir;

/// Fields with a string default: name, literal in the schema, value.
const TEXTS: &[(&str, &str, &str)] = &[
    ("quotes", r#""a\"b\\c'd""#, "a\"b\\c'd"),
    ("lines", r#""a\nb\r\tc""#, "a\nb\r\tc"),
    ("controls", r#""\x001\x7f\u0085""#, "\u{0}1\u{7f}\u{85}"),
    ("direction", r#""\u202eabc\u2066""#, "\u{202e}abc\u{2066}"),
    (
        "unicode",
        "\"\u{e9}\u{4ed9}\u{1f600}\"",
        "\u{e9}\u{4ed9}\u{1f600}",
    ),
    (
        "code",
        r#""\"); compile_error!(\"no\"); (\"""#,
        "\"); compile_error!(\"no\"); (\"",
    ),
    ("comment", r#""*/ // {} {0}""#, "*/ // {} {0}"),
    ("path", r#""super::super::a""#, "super::super::a"),
    ("empty", r#""""#, ""),
];

struct Crate {
    dir: TempDir,
}

impl Crate {
    /// A crate that keeps the code of `schema` in `src/generated/`.
    fn new(schema: &str, options: &[&str]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let compiler = workspace().join("compiler");
        let manifest = format!(
            r#"
[package]
name = "generated"
version = "0.1.0"
edition = "2021"

[dependencies]
flatbuffers = {{ version = "26.12.11", features = ["serialize"] }}
flatc-rs-compiler = {{ path = {compiler:?}, default-features = false, features = ["runtime"] }}
serde = {{ version = "1", features = ["derive"] }}
serde_json = "1"
"#
        );
        std::fs::write(dir.path().join("Cargo.toml"), manifest).unwrap();
        std::fs::write(dir.path().join("schema.fbs"), schema).unwrap();
        let generated = Self { dir };
        generated.generate(&["schema.fbs"], options);
        generated
    }

    fn generate(&self, schemas: &[&str], options: &[&str]) {
        let output = Command::new(env!("CARGO_BIN_EXE_flatc"))
            .current_dir(self.dir.path())
            .args(["--rust", "-o", "src/generated"])
            .args(options)
            .args(schemas)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn cargo(&self, command: &str) {
        let output = Command::new("cargo")
            .args([command, "--quiet"])
            .current_dir(self.dir.path())
            .env("CARGO_INCREMENTAL", "0")
            .env_remove("CARGO_TARGET_DIR")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn write(&self, path: &str, text: &str) {
        std::fs::write(self.dir.path().join(path), text).unwrap();
    }

    /// Runs `body` as the main function of a program.
    fn run(&self, items: &str, body: &str) {
        self.write(
            "src/main.rs",
            &format!("{items}\nfn main() {{\n{body}\n}}\n"),
        );
        self.cargo("run");
    }
}

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn texts_schema() -> String {
    let fields: String = TEXTS
        .iter()
        .map(|(name, literal, _)| format!("  {name}:string = {literal};\n"))
        .collect();
    format!("namespace game.text;\ntable Texts {{\n{fields}}}\nroot_type Texts;\n")
}

/// Assertions that compare the bytes, so that they need no escapes.
fn text_assertions(accessor: impl Fn(&str) -> String) -> String {
    TEXTS
        .iter()
        .map(|(name, _, value)| {
            let bytes = value.as_bytes();
            let actual = accessor(name);
            format!(
                "    let expected: &[u8] = &{bytes:?};\n    \
                 assert_eq!({actual}.as_bytes(), expected, {name:?});\n"
            )
        })
        .collect()
}

const ONE_FILE: &str = "\
#[allow(dead_code, unused_imports)]
mod generated { include!(\"generated/schema_generated.rs\"); }
use generated::game::text::*;";

#[test]
fn string_defaults_of_the_reader_keep_their_value() {
    // Arrange
    let generated = Crate::new(&texts_schema(), &[]);
    let assertions = text_assertions(|name| format!("texts.{name}()"));

    // Act and assert
    generated.run(
        ONE_FILE,
        &format!("    let texts = flatbuffers::root::<Texts>(&[0; 4]).unwrap();\n{assertions}"),
    );
}

#[test]
fn string_defaults_of_the_object_api_keep_their_value() {
    // Arrange
    let generated = Crate::new(&texts_schema(), &["--gen-object-api", "--rust-serialize"]);
    let assertions = text_assertions(|name| format!("texts.{name}"));

    // Act and assert
    generated.run(
        ONE_FILE,
        &format!("    let texts = TextsT::default();\n{assertions}"),
    );
}

#[test]
fn string_defaults_keep_their_value_with_a_module_root_file() {
    // Arrange
    let generated = Crate::new(
        &texts_schema(),
        &["--rust-module-root-file", "--gen-object-api"],
    );
    let assertions = text_assertions(|name| format!("texts.{name}()"));

    // Act and assert
    generated.run(
        "#[allow(dead_code, unused_imports)]\nmod generated;\nuse generated::game::text::*;",
        &format!("    let texts = flatbuffers::root::<Texts>(&[0; 4]).unwrap();\n{assertions}"),
    );
}

#[test]
fn defaults_of_a_pluggable_reader_keep_their_value() {
    // Arrange
    let schema = texts_schema().replace("table Texts {", "table Texts {\n  numbers:[int] = [];");
    let generated = Crate::new(&schema, &["--rust-pluggable-buffer"]);
    let assertions = text_assertions(|name| format!("texts.{name}()"));

    // Act and assert
    generated.run(
        "include!(\"generated/schema_generated.rs\");\nuse game::text::*;",
        &format!(
            "    let buffer = [0u8; 4];\n    \
             let texts = root_as_texts(&buffer[..]).unwrap();\n    \
             assert!(texts.numbers().is_empty());\n    \
             assert_eq!(texts.numbers().iter().count(), 0);\n{assertions}"
        ),
    );
}

#[test]
fn a_pluggable_vector_is_searched_by_key() {
    // Arrange
    let schema = "\
namespace game.text;
struct Item { id:uint (key); count:uint; }
table Texts { items:[Item]; }
root_type Texts;
";
    let generated = Crate::new(schema, &["--rust-pluggable-buffer"]);

    // Act and assert
    generated.run(
        "include!(\"generated/schema_generated.rs\");\nuse game::text::*;",
        "    let mut builder = flatbuffers::FlatBufferBuilder::new();
    let items = builder.create_vector(&[Item::new(1, 10), Item::new(3, 30), Item::new(5, 50)]);
    let table = builder.start_table();
    builder.push_slot_always(4, items);
    let root = builder.end_table(table);
    builder.finish(flatbuffers::WIPOffset::<()>::new(root.value()), None);
    let buffer = builder.finished_data();
    let texts = root_as_texts(buffer).unwrap();
    let items = texts.items().unwrap();
    let find = |id: u32| items.lookup_index_by_key(id, |item, id| item.key_compare_with_value(*id));
    assert_eq!([0, 1, 2, 3, 4, 5, 6].map(find), [None, Some(0), None, Some(1), None, Some(2), None]);
    let item = items.lookup_by_key(3u32, |item, id| item.key_compare_with_value(*id));
    assert_eq!(item.unwrap().count(), 30);",
    );
}

const ARRAYS: &str = "\
namespace game.text;
enum Kind:ubyte { type, Other }
struct Point { x:short; y:short; }
struct Arrays {
  numbers:[int:33];
  flags:[bool:64];
  kinds:[Kind:40];
  points:[Point:50];
  few:[ulong:2];
  kind:Kind;
}
table Texts { arrays:Arrays; kind:Kind = type; }
root_type Texts;
";

#[test]
fn the_object_api_has_a_default_for_large_arrays() {
    // Arrange
    let generated = Crate::new(ARRAYS, &["--gen-object-api"]);

    // Act and assert
    generated.run(
        ONE_FILE,
        "    let mut arrays = ArraysT::default();
    assert_eq!(arrays.numbers, [0; 33]);
    assert_eq!(arrays.points[49], PointT::default());
    arrays.numbers[32] = 7;
    arrays.kinds = [Kind::Other; 40];
    let texts = TextsT { arrays: Some(arrays), ..Default::default() };
    assert_eq!(texts.kind, Kind::type_);
    let mut builder = flatbuffers::FlatBufferBuilder::new();
    let offset = texts.pack(&mut builder);
    builder.finish(offset, None);
    let read = flatbuffers::root::<Texts>(builder.finished_data()).unwrap();
    assert_eq!(read.unpack(), texts);",
    );
}

#[test]
fn serde_writes_readers_and_reads_enums() {
    // Arrange
    let generated = Crate::new(ARRAYS, &["--gen-object-api", "--rust-serialize"]);

    // Act and assert
    generated.run(
        ONE_FILE,
        "    let mut arrays = ArraysT { kinds: [Kind::Other; 40], ..Default::default() };
    arrays.numbers[32] = 7;
    let texts = TextsT { arrays: Some(arrays), ..Default::default() };
    let mut builder = flatbuffers::FlatBufferBuilder::new();
    let offset = texts.pack(&mut builder);
    builder.finish(offset, None);
    let read = flatbuffers::root::<Texts>(builder.finished_data()).unwrap();
    let json = serde_json::to_value(&read).unwrap();
    assert_eq!(json[\"arrays\"][\"numbers\"][32], 7);
    let kind = json[\"arrays\"][\"kinds\"][0].to_string();
    assert_eq!(serde_json::from_str::<Kind>(&kind).unwrap(), Kind::Other);",
    );
}

#[test]
fn a_file_with_several_namespaces_compiles_without_the_standard_library() {
    // Arrange
    let schema = "\
namespace one;
table Inner { name:string; values:[string]; }
namespace one.two;
table Middle { inner:one.Inner; inners:[one.Inner]; name:string = \"a\"; }
namespace three;
table Outer { middle:one.two.Middle; bytes:[ubyte]; }
root_type Outer;
";
    let generated = Crate::new(schema, &["--gen-object-api"]);

    // Act and assert
    generated.write(
        "src/lib.rs",
        "#![no_std]\n#![allow(dead_code, unused_imports)]\ninclude!(\"generated/schema_generated.rs\");\n",
    );
    generated.cargo("check");
}

/// Upstream's `include_test.rs` compiles this code, but does not use it.
#[test]
fn module_root_files_of_schemas_that_include_each_other_compile() {
    // Arrange
    let schemas = workspace().join("testdata/upstream");
    let include = schemas.join("include_test");
    let include = include.to_str().unwrap();
    let generated = Crate::new("table Unused { a:int; }", &[]);
    for (name, schema) in [
        ("include_test1", "include_test/include_test1.fbs"),
        ("include_test2", "include_test/sub/include_test2.fbs"),
        ("cross_namespace_pack", "cross_namespace_pack_test.fbs"),
        ("union_name", "union_name_test.fbs"),
        ("even_more_defaults", "even_more_defaults.fbs"),
    ] {
        let out = format!("src/{name}");
        let schema = schemas.join(schema);
        generated.generate(
            &[schema.to_str().unwrap()],
            &[
                "--rust-module-root-file",
                "--gen-all",
                "--gen-object-api",
                "-I",
                include,
                "-o",
                &out,
            ],
        );
    }

    // Act and assert
    generated.write(
        "src/lib.rs",
        "#![allow(dead_code, unused_imports, non_camel_case_types)]
mod cross_namespace_pack;
mod even_more_defaults;
mod include_test1;
mod include_test2;
mod union_name;
",
    );
    generated.cargo("check");
}
