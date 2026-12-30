//! The parser is as strict as upstream's: it accepts and rejects the same
//! schemas.

use flatc_rs_compiler::compile_single;

/// Small schemas, each with what the official `flatc -b --schema` made of it:
/// `ok` or `err`, then the schema as a JSON string.
const VERDICTS: &str = include_str!("../../testdata/upstream/generated/schema_verdicts.txt");

/// Accepted upstream only because it takes a name that is not declared yet for
/// a table and does not look again.
const REJECTED_ON_PURPOSE: [&str; 2] = [
    "rpc_service S {m(T):T;} struct T {x:int;}",
    "table A { b:T; } root_type T; struct T {x:int;}",
];

#[test]
fn the_same_schemas_are_accepted_as_upstream() {
    // Arrange
    let cases = VERDICTS.lines().map(|line| {
        let (verdict, source) = line.split_once(' ').unwrap();
        let source: String = serde_json::from_str(source.trim_start()).unwrap();
        (verdict == "ok", source)
    });

    // Act
    let different: Vec<_> = cases
        .filter(|(is_accepted, source)| {
            let is_exception = REJECTED_ON_PURPOSE.contains(&source.as_str());
            compile_single(source).is_ok() != *is_accepted && !is_exception
        })
        .collect();

    // Assert
    assert!(different.is_empty(), "{different:#?}");
}

#[test]
fn a_name_that_turns_out_to_be_a_struct_is_an_error() {
    for source in REJECTED_ON_PURPOSE {
        // Act
        let error = compile_single(source).err().unwrap().to_string();

        // Assert
        assert!(error.contains("table"), "{source}: {error}");
    }
}
