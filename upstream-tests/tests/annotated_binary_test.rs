//! Annotated binaries, compared with the `.afb` files of `flatc --annotate`.

use std::path::{Path, PathBuf};

use flatc_rs_compiler::annotator::{annotate_binary, AnnotateOptions};
use flatc_rs_compiler::schema::resolved::ResolvedSchema;
use flatc_rs_compiler::{compile, json::json_to_binary, CompilerOptions};
use serde_json::json;

fn data() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../testdata/upstream")
}

fn read(name: &str) -> Vec<u8> {
    let path = data().join(name);
    std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn load(name: &str) -> ResolvedSchema {
    let options = CompilerOptions {
        include_paths: vec![data().join("include_test")],
        ignore_root_type: false,
    };
    compile(&[data().join(name)], &options).unwrap().schema
}

/// The text without the names of the files.
fn body(text: &str) -> Vec<String> {
    text.lines()
        .skip_while(|line| line.starts_with("//"))
        .map(str::to_string)
        .collect()
}

fn annotate(schema: &ResolvedSchema, binary: &[u8], options: AnnotateOptions) -> Vec<String> {
    let root = schema.root_table_index.unwrap();
    let root = schema.objects[root].fully_qualified_name();
    let text = annotate_binary(binary, schema, &root, "schema", "binary", options).unwrap();
    body(&text)
}

fn upstream(name: &str) -> Vec<String> {
    body(&String::from_utf8_lossy(&read(name)))
}

fn check(schema: &str, binary: &str, annotated: &str) {
    // Arrange
    let schema = load(schema);
    let binary = read(binary);

    // Act
    let lines = annotate(&schema, &binary, AnnotateOptions::default());

    // Assert
    assert_eq!(lines.join("\n"), upstream(annotated).join("\n"));
}

#[test]
fn a_binary_is_annotated_like_upstream() {
    check(
        "annotated_binary/annotated_binary.fbs",
        "annotated_binary/annotated_binary.bin",
        "annotated_binary/annotated_binary.afb",
    );
}

#[test]
fn the_monster_is_annotated_like_upstream() {
    check(
        "monster_test.fbs",
        "monsterdata_test.mon",
        "monsterdata_test.afb",
    );
}

#[test]
fn a_binary_schema_is_annotated_like_upstream() {
    check(
        "reflection/reflection.fbs",
        "monster_test.bfbs",
        "monster_test.afb",
    );
}

#[test]
fn a_binary_with_64_bit_offsets_is_annotated_like_upstream() {
    check(
        "64bit/test_64bit.fbs",
        "64bit/test_64bit.bin",
        "64bit/test_64bit.afb",
    );
}

/// Upstream reads one byte of these types, although its C++ code writes four.
#[test]
fn types_of_unions_are_annotated_with_their_underlying_type() {
    // Arrange
    let schema = load("union_underlying_type_test.fbs");
    let value = json!({
        "test_union_type": "A",
        "test_union": { "a": 7 },
        "test_vector_of_union_type": ["B", "C"],
        "test_vector_of_union": [{ "b": "x" }, { "c": true }],
    });
    let binary = json_to_binary(&value, &schema, "D").unwrap();

    // Act
    let text = annotate_binary(&binary, &schema, "D", "", "", AnnotateOptions::default());

    // Assert
    let text = text.unwrap();
    for expected in [
        "| 0x0000022B (555)",
        "table field `test_union_type` (UType)",
        "offset to field `test_union` (union of type `A`)",
        "| 0x0000029A (666)",
        "offset to union[0] (`B`)",
        "offset to union[1] (`C`)",
    ] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
    assert!(!text.contains("ERROR"), "{text}");
}

#[test]
fn the_alignment_binaries_are_annotated_like_upstream() {
    // Arrange: the upstream files have the names of an older schema.
    let schema = load("alignment_test.fbs");
    let renamed = |line: String| {
        line.replace("even_structs", "small_structs")
            .replace("EvenSmallStruct", "JustSmallStruct")
    };
    let without_padding = |lines: Vec<String>| -> Vec<String> {
        lines
            .into_iter()
            .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect()
    };

    for name in ["alignment_test_before_fix", "alignment_test_after_fix"] {
        // Act
        let lines = annotate(
            &schema,
            &read(&format!("{name}.bin")),
            AnnotateOptions::default(),
        );

        // Assert
        let lines = lines.into_iter().map(renamed).collect();
        assert_eq!(
            without_padding(lines),
            without_padding(upstream(&format!("{name}.afb"))),
            "{name}"
        );
    }
}

#[test]
fn corrupt_binaries_are_annotated_like_upstream() {
    // Arrange
    let schema = load("annotated_binary/annotated_binary.fbs");
    let tests = data().join("annotated_binary/tests");
    let mut names: Vec<_> = std::fs::read_dir(&tests)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "bin"))
        .map(|path| path.file_stem().unwrap().to_str().unwrap().to_string())
        .collect();
    names.sort();
    assert_eq!(names.len(), 22);

    for name in names {
        // Act
        let binary = read(&format!("annotated_binary/tests/{name}.bin"));
        let lines = annotate(&schema, &binary, AnnotateOptions::default());

        // Assert: after an entry with an error, upstream lists the last entries
        // a second time, as unknown. The schema has all fields of the binary.
        let mut expected = upstream(&format!("annotated_binary/tests/{name}.afb"));
        expected.retain(|line| !line.contains("offset to unknown field"));
        assert_eq!(lines.join("\n"), expected.join("\n"), "{name}");
    }
}

#[test]
fn a_binary_with_any_changed_byte_is_annotated_in_full() {
    // Arrange
    let schema = load("annotated_binary/annotated_binary.fbs");
    let binary = read("annotated_binary/annotated_binary.bin");

    for position in 0..binary.len() {
        for value in [0, 1, 0x7F, 0xFF] {
            let mut binary = binary.clone();
            binary[position] = value;

            // Act
            let lines = annotate(&schema, &binary, AnnotateOptions::default());

            // Assert
            assert!(!lines.is_empty(), "{value} at {position}");
        }
    }
}

#[test]
fn a_binary_cut_at_any_length_is_annotated() {
    // Arrange
    let schema = load("annotated_binary/annotated_binary.fbs");
    let binary = read("annotated_binary/annotated_binary.bin");

    for length in 12..binary.len() {
        // Act
        let lines = annotate(&schema, &binary[..length], AnnotateOptions::default());

        // Assert
        assert!(!lines.is_empty(), "{length}");
    }
}

#[test]
fn a_size_prefix_is_annotated() {
    // Arrange
    let schema = load("annotated_binary/annotated_binary.fbs");
    let binary = read("annotated_binary/annotated_binary.bin");
    let mut prefixed = (binary.len() as u32).to_le_bytes().to_vec();
    prefixed.extend(&binary);
    let options = AnnotateOptions {
        size_prefixed: true,
        ..Default::default()
    };

    // Act
    let lines = annotate(&schema, &prefixed, options);

    // Assert
    assert_eq!(lines[1], "header:");
    assert!(lines[2].ends_with("| size prefix"), "{}", lines[2]);
    assert!(!lines.iter().any(|line| line.contains("ERROR")));
}

#[test]
fn sparse_vectors_show_the_first_and_the_last_element() {
    // Arrange
    let schema = load("annotated_binary/annotated_binary.fbs");
    let binary = read("annotated_binary/annotated_binary.bin");
    let options = AnnotateOptions {
        sparse_vectors: true,
        ..Default::default()
    };

    // Act
    let lines = annotate(&schema, &binary, options);

    // Assert
    assert!(lines.iter().any(|line| line.ends_with(" regions omitted>")));
}
