//! Schemas that include each other. Upstream only compiles their code, as
//! part of `integration_test.rs`; this also uses types of both files.

#[allow(
    dead_code,
    unused_imports,
    non_camel_case_types,
    non_snake_case,
    clippy::all
)]
mod include_test1_generated {
    include!(concat!(env!("OUT_DIR"), "/include_test1_generated.rs"));
}

#[allow(
    dead_code,
    unused_imports,
    non_camel_case_types,
    non_snake_case,
    clippy::all
)]
mod include_test2_generated {
    include!(concat!(env!("OUT_DIR"), "/include_test2_generated.rs"));
}

#[test]
fn a_table_holds_a_table_of_the_file_that_includes_it() {
    use include_test2_generated::my_game::other_name_space::{TableB, TableBArgs};
    use include_test2_generated::{TableA, TableAArgs};

    // Arrange
    let mut builder = flatbuffers::FlatBufferBuilder::new();
    let inner = TableB::create(&mut builder, &TableBArgs { a: None });
    let a = TableA::create(&mut builder, &TableAArgs { b: Some(inner) });
    let b = TableB::create(&mut builder, &TableBArgs { a: Some(a) });
    builder.finish(b, None);

    // Act
    let b = flatbuffers::root::<TableB>(builder.finished_data()).unwrap();

    // Assert
    assert!(b.a().unwrap().b().unwrap().a().is_none());
}
