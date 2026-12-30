use std::fs;
use std::path::PathBuf;

use flatc_rs_compiler::schema::BaseType;
use flatc_rs_compiler::{
    compile, compile_inputs, compile_single, compile_virtual, CompilerError, CompilerOptions,
    VirtualFile,
};

#[test]
fn compile_single_schema() {
    let result =
        compile_single("table Monster { name:string; hp:short; }\nroot_type Monster;").unwrap();
    let schema = &result.schema;

    assert_eq!(schema.objects.len(), 1);
    assert_eq!(schema.objects[0].name, "Monster");
    assert!(schema.root_table_index.is_some());
    assert_eq!(
        schema.objects[schema.root_table_index.unwrap()].name,
        "Monster"
    );
}

#[test]
fn compile_with_include() {
    let dir = tempfile::tempdir().unwrap();

    fs::write(
        dir.path().join("vec3.fbs"),
        "struct Vec3 { x:float; y:float; z:float; }\n",
    )
    .unwrap();

    fs::write(
        dir.path().join("monster.fbs"),
        "include \"vec3.fbs\";\ntable Monster { pos:Vec3; name:string; }\nroot_type Monster;\n",
    )
    .unwrap();

    let result = compile(
        &[dir.path().join("monster.fbs")],
        &CompilerOptions::default(),
    )
    .unwrap();
    let schema = &result.schema;

    // Should have Vec3 struct + Monster table
    assert_eq!(schema.objects.len(), 2);

    // Vec3 should be a struct with layout computed
    let vec3 = &schema.objects[0];
    assert_eq!(vec3.name, "Vec3");
    assert!(vec3.is_struct);
    assert_eq!(vec3.byte_size, Some(12));
    assert_eq!(vec3.min_align, Some(4));

    // Monster should reference Vec3 as STRUCT with index 0
    let monster = &schema.objects[1];
    let pos_field = &monster.fields[0];
    let pos_type = &pos_field.type_;
    assert_eq!(pos_type.base_type, BaseType::BASE_TYPE_STRUCT);
    assert_eq!(pos_type.index, Some(0));

    // Root table should be set
    assert_eq!(
        schema.objects[schema.root_table_index.unwrap()].name,
        "Monster"
    );
}

#[test]
fn compile_inputs_isolates_direct_roots_and_reuses_shared_includes() {
    // Arrange
    let dir = tempfile::tempdir().unwrap();
    let shared = dir.path().join("shared.fbs");
    let schema_a = dir.path().join("a.fbs");
    let schema_b = dir.path().join("b.fbs");
    fs::write(&shared, "table Shared { value:int; }\n").unwrap();
    fs::write(
        &schema_a,
        "include \"shared.fbs\";\nfile_identifier \"AONE\";\nfile_extension \"one\";\ntable Root { a:Shared; }\nroot_type Root;\n",
    )
    .unwrap();
    fs::write(
        &schema_b,
        "include \"shared.fbs\";\nfile_identifier \"BTWO\";\nfile_extension \"two\";\ntable Root { b:Shared; }\nroot_type Root;\n",
    )
    .unwrap();

    // Act
    let results = compile_inputs(
        &[schema_a.clone(), schema_b.clone()],
        &CompilerOptions::default(),
    )
    .unwrap();

    // Assert
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].input_file, fs::canonicalize(&schema_a).unwrap());
    assert_eq!(results[1].input_file, fs::canonicalize(&schema_b).unwrap());
    assert_eq!(
        results[0].source_files,
        vec![
            fs::canonicalize(&shared).unwrap(),
            fs::canonicalize(&schema_a).unwrap(),
        ]
    );
    assert_eq!(
        results[1].source_files,
        vec![
            fs::canonicalize(&shared).unwrap(),
            fs::canonicalize(&schema_b).unwrap(),
        ]
    );
    assert_eq!(results[0].schema.file_ident.as_deref(), Some("AONE"));
    assert_eq!(results[1].schema.file_ident.as_deref(), Some("BTWO"));
    assert_eq!(results[0].schema.file_ext.as_deref(), Some("one"));
    assert_eq!(results[1].schema.file_ext.as_deref(), Some("two"));

    for (result, field_name) in results.iter().zip(["a", "b"]) {
        assert_eq!(result.schema.objects.len(), 2);
        let root_index = result.schema.root_table_index.unwrap();
        let root = &result.schema.objects[root_index];
        assert_eq!(root.name, "Root");
        assert_eq!(root.fields[0].name, field_name);
        assert!(result
            .schema
            .objects
            .iter()
            .any(|object| object.name == "Shared"));
    }
}

#[test]
fn compile_inputs_keeps_file_metadata_when_schemas_include_each_other() {
    // Arrange
    let dir = tempfile::tempdir().unwrap();
    let schema_a = dir.path().join("a.fbs");
    let schema_b = dir.path().join("b.fbs");
    fs::write(
        &schema_a,
        "include \"b.fbs\";\nfile_identifier \"AAAA\";\ntable RootA { value:int; }\nroot_type RootA;\n",
    )
    .unwrap();
    fs::write(
        &schema_b,
        "include \"a.fbs\";\nfile_identifier \"BBBB\";\ntable RootB { value:int; }\nroot_type RootB;\n",
    )
    .unwrap();

    // Act
    let results = compile_inputs(&[schema_a, schema_b], &CompilerOptions::default()).unwrap();

    // Assert
    for (result, identifier, root_name) in [
        (&results[0], "AAAA", "RootA"),
        (&results[1], "BBBB", "RootB"),
    ] {
        assert_eq!(result.source_files.len(), 2);
        assert_eq!(result.schema.objects.len(), 2);
        assert_eq!(result.schema.file_ident.as_deref(), Some(identifier));
        let root_index = result.schema.root_table_index.unwrap();
        assert_eq!(result.schema.objects[root_index].name, root_name);
    }
}

#[test]
fn compile_with_include_search_path() {
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("sub");
    fs::create_dir(&sub).unwrap();

    fs::write(
        sub.join("types.fbs"),
        "enum Color:byte { Red, Green, Blue }\n",
    )
    .unwrap();

    fs::write(
        dir.path().join("main.fbs"),
        "include \"types.fbs\";\ntable Widget { color:Color; }\n",
    )
    .unwrap();

    // Without include path, should fail
    let err = compile(&[dir.path().join("main.fbs")], &CompilerOptions::default());
    assert!(err.is_err());

    // With include path pointing to sub/, should succeed
    let options = CompilerOptions {
        include_paths: vec![sub.clone()],
        ignore_root_type: false,
    };
    let result = compile(&[dir.path().join("main.fbs")], &options).unwrap();
    let schema = &result.schema;

    assert_eq!(schema.enums.len(), 1);
    assert_eq!(schema.enums[0].name, "Color");

    // Color field should be resolved to enum's underlying type
    let widget = &schema.objects[0];
    let color_field = &widget.fields[0];
    let color_type = &color_field.type_;
    assert_eq!(color_type.base_type, BaseType::BASE_TYPE_BYTE);
    assert_eq!(color_type.index, Some(0));
}

#[test]
fn compile_resolves_types_of_schemas_that_include_each_other() {
    // Arrange
    let dir = tempfile::tempdir().unwrap();
    let schema_a = dir.path().join("a.fbs");
    fs::write(
        &schema_a,
        "include \"b.fbs\";\ntable TableA { b:TableB; }\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("b.fbs"),
        "include \"a.fbs\";\ntable TableB { a:TableA; }\n",
    )
    .unwrap();

    // Act
    let schema = compile(&[schema_a], &CompilerOptions::default())
        .unwrap()
        .schema;

    // Assert
    assert_eq!(schema.objects.len(), 2);
    for object in &schema.objects {
        let target = object.fields[0].type_.index.unwrap() as usize;
        assert_ne!(schema.objects[target].name, object.name);
    }
}

#[test]
fn compile_accepts_a_schema_that_includes_itself() {
    // Arrange
    let files = [VirtualFile::new(
        "a.fbs",
        "include \"a.fbs\"; table A { value:int; }",
    )];

    // Act
    let result = compile_virtual(
        PathBuf::from("a.fbs").as_path(),
        &files,
        &CompilerOptions::default(),
    )
    .unwrap();

    // Assert
    assert_eq!(result.schema.objects.len(), 1);
}

#[test]
fn compile_virtual_nested_includes() {
    let files = vec![
        VirtualFile::new(
            "schemas/main.fbs",
            "include \"model/monster.fbs\"; root_type Monster;",
        ),
        VirtualFile::new(
            "schemas/model/monster.fbs",
            "include \"types.fbs\"; table Monster { pos:Vec3; }",
        ),
        VirtualFile::new(
            "shared/types.fbs",
            "struct Vec3 { x:float; y:float; z:float; }",
        ),
    ];
    let options = CompilerOptions {
        include_paths: vec![PathBuf::from("shared")],
        ignore_root_type: false,
    };

    let result = compile_virtual(
        PathBuf::from("schemas/main.fbs").as_path(),
        &files,
        &options,
    )
    .expect("nested virtual includes should compile");

    assert_eq!(result.schema.objects.len(), 2);
    assert!(result
        .schema
        .objects
        .iter()
        .any(|object| object.name == "Vec3"));
    assert!(result
        .schema
        .objects
        .iter()
        .any(|object| object.name == "Monster"));
}

#[test]
fn compile_virtual_reports_include_failures() {
    let missing = vec![VirtualFile::new(
        "main.fbs",
        "include \"missing.fbs\"; table Main { value:int; }",
    )];
    let error = compile_virtual(
        PathBuf::from("main.fbs").as_path(),
        &missing,
        &CompilerOptions::default(),
    )
    .unwrap_err();
    assert!(matches!(error, CompilerError::IncludeNotFound { .. }));

    let escaping = vec![
        VirtualFile::new(
            "schemas/main.fbs",
            "include \"../secret.fbs\"; table Main { value:int; }",
        ),
        VirtualFile::new("secret.fbs", "table Secret { value:string; }"),
    ];
    let error = compile_virtual(
        PathBuf::from("schemas/main.fbs").as_path(),
        &escaping,
        &CompilerOptions::default(),
    )
    .unwrap_err();
    assert!(matches!(error, CompilerError::PathTraversal { .. }));
}

#[test]
fn compile_duplicate_include_deduplication() {
    let dir = tempfile::tempdir().unwrap();

    fs::write(
        dir.path().join("types.fbs"),
        "struct Vec2 { x:float; y:float; }\n",
    )
    .unwrap();

    // Include same file twice
    fs::write(
        dir.path().join("main.fbs"),
        "include \"types.fbs\";\ninclude \"types.fbs\";\ntable Widget { pos:Vec2; }\n",
    )
    .unwrap();

    let result = compile(&[dir.path().join("main.fbs")], &CompilerOptions::default()).unwrap();
    let schema = &result.schema;

    // Vec2 should appear only once (deduplication)
    let vec2_count = schema.objects.iter().filter(|o| o.name == "Vec2").count();
    assert_eq!(vec2_count, 1);
}

#[test]
fn compile_missing_include_error() {
    let dir = tempfile::tempdir().unwrap();

    fs::write(
        dir.path().join("main.fbs"),
        "include \"nonexistent.fbs\";\ntable Foo { x:int; }\n",
    )
    .unwrap();

    let err = compile(&[dir.path().join("main.fbs")], &CompilerOptions::default());

    assert!(err.is_err());
    let msg = err.unwrap_err().to_string();
    assert!(msg.contains("nonexistent.fbs"), "error: {msg}");
}

#[test]
fn compile_missing_file_error() {
    let err = compile(
        &[PathBuf::from("/nonexistent/path/foo.fbs")],
        &CompilerOptions::default(),
    );
    assert!(err.is_err());
}

#[test]
fn compile_cross_file_type_resolution() {
    let dir = tempfile::tempdir().unwrap();

    fs::write(
        dir.path().join("types.fbs"),
        "\
namespace Game;
enum Color:byte { Red, Green, Blue }
struct Vec3 { x:float; y:float; z:float; }
union Equipment { Weapon }
table Weapon { damage:short; }
",
    )
    .unwrap();

    fs::write(
        dir.path().join("monster.fbs"),
        "\
include \"types.fbs\";
namespace Game;
table Monster {
  pos:Vec3;
  color:Color;
  equipped:Equipment;
}
root_type Monster;
",
    )
    .unwrap();

    let result = compile(
        &[dir.path().join("monster.fbs")],
        &CompilerOptions::default(),
    )
    .unwrap();
    let schema = &result.schema;

    // Find Monster table
    let monster = schema.objects.iter().find(|o| o.name == "Monster").unwrap();

    // pos should be resolved to STRUCT
    let pos_type = &monster.fields[0].type_;
    assert_eq!(pos_type.base_type, BaseType::BASE_TYPE_STRUCT);

    // color should be resolved to BYTE (enum underlying type)
    let color_type = &monster.fields[1].type_;
    assert_eq!(color_type.base_type, BaseType::BASE_TYPE_BYTE);

    // equipped_type companion field should be U_TYPE (auto-inserted for unions)
    let equipped_type_field = &monster.fields[2].type_;
    assert_eq!(equipped_type_field.base_type, BaseType::BASE_TYPE_U_TYPE);
    assert_eq!(monster.fields[2].name, "equipped_type");

    // equipped should be resolved to UNION
    let equipped_union = &monster.fields[3].type_;
    assert_eq!(equipped_union.base_type, BaseType::BASE_TYPE_UNION);
}
