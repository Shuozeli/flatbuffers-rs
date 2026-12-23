mod code_writer;
mod enum_gen;
mod idl_model;
mod java_gen;
mod kotlin_gen;
mod namespace_tree;
mod python_gen;
mod rust_gen;
mod rust_runtime_gen;
mod rust_table_gen;
mod struct_gen;
mod swift_gen;
mod ts_enum_gen;
mod ts_gen;
mod ts_names;
mod ts_struct_gen;
mod ts_table_gen;
mod ts_type_map;
pub mod type_map;

pub use code_writer::CodeWriter;

use std::collections::HashSet;

use flatc_rs_schema::resolved::{
    ResolveError, ResolvedEnumVal, ResolvedField, ResolvedObject, ResolvedSchema, ResolvedType,
};
use flatc_rs_schema::Attributes;
use python_gen::PythonGenerator;
use rust_gen::RustGenerator;
pub use ts_gen::TsFile;
use ts_gen::TsGenerator;

/// Errors that can occur during code generation.
#[derive(Debug, thiserror::Error)]
pub enum CodeGenError {
    #[error("invalid resolved schema: {0}")]
    InvalidSchema(#[from] ResolveError),

    #[error("internal codegen error: {0}")]
    Internal(String),

    /// The schema is valid but uses a feature the target language backend
    /// cannot generate correct code for.
    #[error("unsupported schema feature: {0}")]
    Unsupported(String),
}

// -- Schema access helpers --
// These helpers replace bare `.unwrap()` calls with descriptive messages.
// After the analyzer validates the schema, these fields should always be present.
// A failure here indicates a bug in the analyzer, not a user error.

/// Get the enum/object index from a field's type.
fn field_type_index(field: &ResolvedField) -> Result<usize, CodeGenError> {
    let index = field.type_.index.ok_or_else(|| {
        CodeGenError::Internal(format!("field '{}' type has no index", field.name))
    })?;
    usize::try_from(index).map_err(|_| {
        CodeGenError::Internal(format!(
            "field '{}' has negative type index {index}",
            field.name
        ))
    })
}

/// Get the enum/object index from a Type descriptor.
fn type_index(ty: &ResolvedType, context: &str) -> Result<usize, CodeGenError> {
    let index = ty
        .index
        .ok_or_else(|| CodeGenError::Internal(format!("type has no index in {context}")))?;
    usize::try_from(index).map_err(|_| {
        CodeGenError::Internal(format!("type has negative index {index} in {context}"))
    })
}

/// Get the type index for a union variant's type.
fn union_variant_type_index(val: &ResolvedEnumVal) -> Result<usize, CodeGenError> {
    val.union_type
        .as_ref()
        .and_then(|t| t.index)
        .and_then(|i| usize::try_from(i).ok())
        .ok_or_else(|| {
            CodeGenError::Internal(format!("union variant '{}' has no type index", val.name))
        })
}

/// Get the byte_size of an object (struct).
fn obj_byte_size(obj: &ResolvedObject) -> Result<usize, CodeGenError> {
    usize::try_from(
        obj.byte_size.ok_or_else(|| {
            CodeGenError::Internal(format!("object '{}' has no byte_size", obj.name))
        })?,
    )
    .map_err(|_| CodeGenError::Internal(format!("object '{}' has negative byte_size", obj.name)))
}

/// Get the min_align of an object (struct).
fn obj_min_align(obj: &ResolvedObject) -> Result<usize, CodeGenError> {
    usize::try_from(
        obj.min_align.ok_or_else(|| {
            CodeGenError::Internal(format!("object '{}' has no min_align", obj.name))
        })?,
    )
    .map_err(|_| CodeGenError::Internal(format!("object '{}' has negative min_align", obj.name)))
}

/// Get a struct field's byte offset.
fn field_offset(field: &ResolvedField) -> Result<usize, CodeGenError> {
    field
        .offset
        .map(|o| o as usize)
        .ok_or_else(|| CodeGenError::Internal(format!("field '{}' has no offset", field.name)))
}

/// Get a table field's ID.
fn field_id(field: &ResolvedField) -> Result<u32, CodeGenError> {
    field
        .id
        .ok_or_else(|| CodeGenError::Internal(format!("field '{}' has no id", field.name)))
}

/// Options for Rust code generation.
#[derive(Default)]
pub struct CodeGenOptions {
    /// Generate fully-qualified name constants on tables (--gen-name-strings).
    pub gen_name_constants: bool,
    /// Generate Object API types (owned `*T` structs with `pack`/`unpack` methods).
    /// Requires `--gen-object-api` to enable (matches C++ flatc behavior).
    pub gen_object_api: bool,
    /// Implement serde::Serialize/Deserialize on generated Rust types (--rust-serialize).
    /// Generates manual Serialize/Deserialize for enums and bitflags, derived impls
    /// for Object API types, and manual Serialize for struct readers.
    pub rust_serialize: bool,
    /// When set, only generate code for types whose `declaration_file` matches
    /// one of these paths. When `None`, generate for all types (--gen-all).
    pub gen_only_files: Option<HashSet<String>>,
    /// Don't generate `use` import statements for dependent schemas (--no-includes).
    pub no_includes: bool,
    /// Generate `pub(crate)` instead of `pub` for types with `(private)` attribute.
    /// Also validates that public types don't expose private types through fields.
    pub no_leak_private: bool,
    /// Generate Rust readers over a pluggable byte-buffer abstraction.
    pub rust_pluggable_buffer: bool,
}

/// Return the Rust visibility keyword for a type based on its attributes and options.
///
/// When `opts.no_leak_private` is true and the type has a `(private)` attribute,
/// returns `"pub(crate)"`. Otherwise returns `"pub"`.
pub fn type_visibility(attrs: Option<&Attributes>, opts: &CodeGenOptions) -> &'static str {
    if opts.no_leak_private {
        if let Some(attrs) = attrs {
            if attrs.has("private") {
                return "pub(crate)";
            }
        }
    }
    "pub"
}

/// Options for TypeScript code generation.
#[derive(Default)]
pub struct TsCodeGenOptions {
    /// Generate Object API types (`*T` classes with `pack`/`unpack` methods).
    /// Requires `--gen-object-api` to enable (matches C++ flatc behavior).
    pub gen_object_api: bool,
    /// When set, only generate code for types whose `declaration_file` matches
    /// one of these paths. When `None`, generate for all types (--gen-all).
    pub gen_only_files: Option<HashSet<String>>,
    /// Generate `mutate_*` methods for scalar fields in TypeScript (--gen-mutable).
    pub gen_mutable: bool,
}

/// Options for Python code generation.
#[derive(Default)]
pub struct PythonCodeGenOptions {
    /// When set, only generate code for types whose `declaration_file` matches
    /// one of these paths. When `None`, generate for all types (--gen-all).
    pub gen_only_files: Option<HashSet<String>>,
}

/// Options for Swift code generation.
#[derive(Default)]
pub struct SwiftCodeGenOptions {
    /// When set, only generate code for types whose `declaration_file` matches
    /// one of these paths. When `None`, generate for all types (--gen-all).
    pub gen_only_files: Option<HashSet<String>>,
    /// Generate `mutate` methods (--gen-mutable).
    pub gen_mutable: bool,
    /// Don't generate `import` statements (--no-includes).
    pub no_includes: bool,
}

/// Options for Java code generation.
#[derive(Default)]
pub struct JavaCodeGenOptions {
    /// When set, only generate code for types whose `declaration_file` matches
    /// one of these paths. When `None`, generate for all types (--gen-all).
    pub gen_only_files: Option<HashSet<String>>,
    /// Generate `mutate*` methods (--gen-mutable).
    pub gen_mutable: bool,
}

/// Options for Kotlin code generation.
#[derive(Default)]
pub struct KotlinCodeGenOptions {
    /// When set, only generate code for types whose `declaration_file` matches
    /// one of these paths. When `None`, generate for all types (--gen-all).
    pub gen_only_files: Option<HashSet<String>>,
    /// Generate `mutate*` methods (--gen-mutable).
    pub gen_mutable: bool,
}

/// A generated source file: path relative to the output directory
/// (`/`-separated) and contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedFile {
    pub path: String,
    pub code: String,
}

/// Check if a type should be included based on its declaration file and the filter.
fn should_generate(declaration_file: Option<&str>, filter: &Option<HashSet<String>>) -> bool {
    match filter {
        None => true,
        Some(files) => match declaration_file {
            Some(df) => files.contains(df),
            // Types without a declaration_file (e.g., from compile_single) always pass.
            None => true,
        },
    }
}

/// Generate Rust source code from a fully resolved FlatBuffers schema.
///
/// The generated code is compatible with the `flatbuffers` runtime crate and
/// includes readers, builders, and trait implementations for all types.
pub fn generate_rust(
    schema: &ResolvedSchema,
    opts: &CodeGenOptions,
) -> Result<String, CodeGenError> {
    schema.validate()?;
    let gen = RustGenerator::new(schema, opts);
    gen.generate()
}

/// Generate TypeScript source code from a fully resolved FlatBuffers schema.
///
/// The generated code is compatible with the `flatbuffers` npm package and
/// includes reader classes, builder static methods, and Object API classes.
pub fn generate_typescript(
    schema: &ResolvedSchema,
    opts: &TsCodeGenOptions,
) -> Result<String, CodeGenError> {
    schema.validate()?;
    let gen = TsGenerator::new(schema, opts);
    gen.generate()
}

/// Generate TypeScript as one ES module per type (the upstream `flatc --ts`
/// layout): `a/b/name.ts` for type `Name` in namespace `A.B`, a barrel module
/// per namespace (`a/b.ts`, `a.ts`) and `<root_name>.ts` re-exporting the
/// root namespace. Paths are relative to the output directory.
///
/// Unlike [`generate_typescript`] (one file of `export namespace` blocks),
/// this layout lets bundlers drop types an application never imports.
pub fn generate_typescript_modules(
    schema: &ResolvedSchema,
    opts: &TsCodeGenOptions,
    root_name: &str,
) -> Result<Vec<TsFile>, CodeGenError> {
    schema.validate()?;
    ts_gen::generate_modules(schema, opts, root_name)
}

/// Generate Python source code from a fully resolved FlatBuffers schema.
///
/// The generated code is dependency-free model code using dataclasses and
/// IntEnum. It preserves table/struct fields, scalar defaults, enums, unions,
/// vectors, fixed arrays, namespaces, documentation, and keyword-safe names.
pub fn generate_python(
    schema: &ResolvedSchema,
    opts: &PythonCodeGenOptions,
) -> Result<String, CodeGenError> {
    schema.validate()?;
    let gen = PythonGenerator::new(schema, opts);
    gen.generate()
}

/// Languages whose generated code runs on an official FlatBuffers runtime
/// other than the Rust and TypeScript ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeLanguage {
    Swift,
    Java,
    Kotlin,
}

/// Describe the parts of `schema` that code generated for `language` cannot
/// fully represent. The generators accept them, as upstream `flatc` does.
pub fn runtime_language_warnings(
    schema: &ResolvedSchema,
    language: RuntimeLanguage,
    gen_only_files: &Option<HashSet<String>>,
) -> Vec<String> {
    let mut warnings = idl_model::service_warnings(schema, gen_only_files);
    warnings.extend(match language {
        RuntimeLanguage::Swift => swift_gen::enum_warnings(schema, gen_only_files),
        RuntimeLanguage::Java | RuntimeLanguage::Kotlin => {
            idl_model::union_warnings(schema, gen_only_files)
        }
    });
    warnings
}

/// Generate Swift source code from a fully resolved FlatBuffers schema.
///
/// The generated code uses the official `FlatBuffers` Swift package. One file
/// holds all types; a namespace `A.B` becomes the type name prefix `A_B_`.
pub fn generate_swift(
    schema: &ResolvedSchema,
    opts: &SwiftCodeGenOptions,
) -> Result<String, CodeGenError> {
    schema.validate()?;
    swift_gen::generate(schema, opts)
}

/// Generate Java source code from a fully resolved FlatBuffers schema.
///
/// The generated code uses the official `com.google.flatbuffers` runtime.
/// There is one file per type: `A/B/Name.java` for type `Name` in `A.B`.
pub fn generate_java(
    schema: &ResolvedSchema,
    opts: &JavaCodeGenOptions,
) -> Result<Vec<GeneratedFile>, CodeGenError> {
    schema.validate()?;
    java_gen::generate(schema, opts)
}

/// Generate Kotlin source code from a fully resolved FlatBuffers schema.
///
/// The generated code uses the official `com.google.flatbuffers` (Java)
/// runtime. There is one file per type: `A/B/Name.kt` for `Name` in `A.B`.
pub fn generate_kotlin(
    schema: &ResolvedSchema,
    opts: &KotlinCodeGenOptions,
) -> Result<Vec<GeneratedFile>, CodeGenError> {
    schema.validate()?;
    kotlin_gen::generate(schema, opts)
}
