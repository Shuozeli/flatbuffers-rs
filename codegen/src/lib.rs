mod code_writer;
mod enum_gen;
mod flatc;
mod idl_model;
mod namespace_tree;
mod python_gen;
mod rust_gen;
mod rust_runtime_gen;
mod rust_table_gen;
mod struct_gen;
mod ts_enum_gen;
mod ts_gen;
mod ts_names;
mod ts_struct_gen;
mod ts_table_gen;
mod ts_type_map;
pub mod type_map;

pub use code_writer::CodeWriter;
pub use flatc::{
    generate_flatc, generate_grpc, CaseStyle, GrpcLanguage, IdlOptions, Language, MiniReflect,
};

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

/// How the owned types of the Object API are named (--object-prefix,
/// --object-suffix).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectNames {
    pub prefix: String,
    pub suffix: String,
}

impl Default for ObjectNames {
    fn default() -> Self {
        Self {
            prefix: String::new(),
            suffix: "T".to_string(),
        }
    }
}

impl ObjectNames {
    /// The name for the type `name`, which may have a `::` path.
    pub(crate) fn of(&self, name: &str) -> String {
        let (path, name) = name.split_at(name.rfind("::").map_or(0, |at| at + 2));
        format!("{path}{}{name}{}", self.prefix, self.suffix)
    }
}

/// Options for Rust code generation.
#[derive(Default)]
pub struct CodeGenOptions {
    /// Generate fully-qualified name constants on tables and structs (--gen-name-strings).
    pub gen_name_constants: bool,
    /// Generate Object API types (owned `*T` structs with `pack`/`unpack` methods).
    /// Requires `--gen-object-api` to enable (matches C++ flatc behavior).
    pub gen_object_api: bool,
    pub object_names: ObjectNames,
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
    pub object_names: ObjectNames,
    /// Import modules without the extension `.js` (--ts-no-import-ext).
    pub no_import_ext: bool,
    /// Don't generate modules that only export other modules
    /// (--ts-omit-entrypoint).
    pub omit_entrypoint: bool,
    /// Give `undefined` instead of `null` for what a buffer does not have
    /// (--ts-undefined-for-optionals).
    pub undefined_for_optionals: bool,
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
    /// Generate the object API: a class per table that owns its values
    /// (--gen-object-api).
    pub gen_object_api: bool,
    pub object_names: ObjectNames,
    /// Make all types `Encodable`, for `JSONEncoder` (--gen-json-emit).
    pub gen_json_emit: bool,
    /// Import the runtime for the implementation only and make all types
    /// `internal` (--swift-implementation-only).
    pub implementation_only: bool,
}

/// Options for Java code generation.
#[derive(Default)]
pub struct JavaCodeGenOptions {
    /// When set, only generate code for types whose `declaration_file` matches
    /// one of these paths. When `None`, generate for all types (--gen-all).
    pub gen_only_files: Option<HashSet<String>>,
    /// Generate `mutate*` methods (--gen-mutable).
    pub gen_mutable: bool,
    /// Generate the object API: mutable `*T` classes with `pack` and `unpack`
    /// (--gen-object-api).
    pub gen_object_api: bool,
    pub object_names: ObjectNames,
    /// Name of the file for all types, without extension (--gen-onefile).
    pub one_file: Option<String>,
    /// Extension of the files if not the default one (--filename-ext).
    pub filename_extension: Option<String>,
    /// Package that contains the packages of all types
    /// (--java-package-prefix).
    pub package_prefix: String,
    /// Annotate accessors with `@Nullable` (--gen-nullable).
    pub gen_nullable: bool,
    /// Annotate classes with `@Generated` (--gen-generated).
    pub gen_generated: bool,
    /// Annotate accessors with `@Pure` (--java-checkerframework).
    pub checkerframework: bool,
    /// Generate constants with the vtable offsets of scalar fields
    /// (--java-primitive-has-method).
    pub primitive_has_method: bool,
}

/// Options for Kotlin code generation.
#[derive(Default)]
pub struct KotlinCodeGenOptions {
    /// When set, only generate code for types whose `declaration_file` matches
    /// one of these paths. When `None`, generate for all types (--gen-all).
    pub gen_only_files: Option<HashSet<String>>,
    /// Generate `mutate*` methods (--gen-mutable).
    pub gen_mutable: bool,
    /// Generate a table with the names of the values of every enum
    /// (--reflect-names). Java always has it.
    pub reflect_names: bool,
    /// Name of the file for all types, without extension (--gen-onefile).
    pub one_file: Option<String>,
    /// Extension of the files if not the default one (--filename-ext).
    pub filename_extension: Option<String>,
    /// Annotate the functions of companion objects with `@JvmStatic`
    /// (--gen-jvmstatic).
    pub gen_jvmstatic: bool,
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

/// Reject invalid schemas, and the features that only C++ code can represent.
fn require_common_features(schema: &ResolvedSchema) -> Result<(), CodeGenError> {
    schema.validate()?;
    schema.require_32_bit_offsets()?;
    schema.require_ubyte_unions()?;
    Ok(())
}

/// Like [`require_common_features`], but TypeScript also supports unions with
/// an underlying type of up to 32 bits. A wider one would be read as a `bigint`
/// that does not match the values of the generated enum, which are strings.
fn require_typescript_features(schema: &ResolvedSchema) -> Result<(), CodeGenError> {
    schema.validate()?;
    schema.require_32_bit_offsets()?;
    let mut unions = schema.enums.iter().filter(|enum_def| enum_def.is_union);
    match unions.find(|union| union.underlying_type.base_type.scalar_byte_size() > 4) {
        Some(union) => Err(CodeGenError::Unsupported(format!(
            "union '{}': TypeScript does not support an underlying type of 64 bits",
            union.name
        ))),
        None => Ok(()),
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
    require_common_features(schema)?;
    require_rust_features(schema)?;
    let gen = RustGenerator::new(schema, opts);
    gen.generate()
}

/// Generate Rust source code as one file per type and a `mod.rs` that contains
/// them all (`--rust-module-root-file`). Paths are relative to the directory
/// that becomes the module. Types of several schemas share the tree.
pub fn generate_rust_modules(
    schemas: &[(&ResolvedSchema, &CodeGenOptions)],
) -> Result<Vec<GeneratedFile>, CodeGenError> {
    for (schema, _) in schemas {
        require_common_features(schema)?;
        require_rust_features(schema)?;
    }
    rust_gen::generate_modules(schemas)
}

/// Reject what the Rust generator cannot write.
fn require_rust_features(schema: &ResolvedSchema) -> Result<(), CodeGenError> {
    require_comparable_keys(schema)?;
    for object in &schema.objects {
        let mut fields = object.fields.iter();
        let is_union = Some(flatc_rs_schema::BaseType::BASE_TYPE_UNION);
        if let Some(field) = fields.find(|field| field.type_.element_type == is_union) {
            return Err(CodeGenError::Unsupported(format!(
                "field '{}.{}': vectors of unions are not supported for Rust",
                object.fully_qualified_name(),
                field.name
            )));
        }
    }
    Ok(())
}

/// Reject keys for which Rust has no order; the code that the official `flatc`
/// writes for them does not compile.
fn require_comparable_keys(schema: &ResolvedSchema) -> Result<(), CodeGenError> {
    for object in &schema.objects {
        let mut keys = object.fields.iter().filter(|field| field.is_key);
        if let Some(key) = keys.find(|key| {
            let base_type = key.type_.base_type;
            !base_type.is_scalar() && base_type != flatc_rs_schema::BaseType::BASE_TYPE_STRING
        }) {
            return Err(CodeGenError::Unsupported(format!(
                "field '{}.{}': only numeric, enum and string keys are supported for Rust",
                object.fully_qualified_name(),
                key.name
            )));
        }
    }
    Ok(())
}

/// Generate TypeScript source code from a fully resolved FlatBuffers schema.
///
/// The generated code is compatible with the `flatbuffers` npm package and
/// includes reader classes, builder static methods, and Object API classes.
pub fn generate_typescript(
    schema: &ResolvedSchema,
    opts: &TsCodeGenOptions,
) -> Result<String, CodeGenError> {
    require_typescript_features(schema)?;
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
    require_typescript_features(schema)?;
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
    require_common_features(schema)?;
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
    KotlinMultiplatform,
}

/// Describe the parts of `schema` that code generated for `language` cannot
/// fully represent. The generators accept them, as upstream `flatc` does.
pub fn runtime_language_warnings(
    schema: &ResolvedSchema,
    language: RuntimeLanguage,
    gen_only_files: &Option<HashSet<String>>,
) -> Vec<String> {
    match language {
        RuntimeLanguage::Swift => flatc::swift::warnings(schema, gen_only_files),
        RuntimeLanguage::Java | RuntimeLanguage::Kotlin => {
            idl_model::union_warnings(schema, gen_only_files)
        }
        RuntimeLanguage::KotlinMultiplatform => {
            idl_model::multiplatform_key_warnings(schema, gen_only_files)
        }
    }
}

/// Describe the services of `schema`, for a language whose generator leaves
/// them out.
pub fn service_warnings(
    schema: &ResolvedSchema,
    gen_only_files: &Option<HashSet<String>>,
) -> Vec<String> {
    idl_model::service_warnings(schema, gen_only_files)
}

/// Describe the parts of `schema` for which the code that `opts` ask for does
/// not compile or work. It is the same as that of the official `flatc`.
pub fn swift_option_warnings(schema: &ResolvedSchema, opts: &SwiftCodeGenOptions) -> Vec<String> {
    flatc::swift::option_warnings(schema, opts)
}

/// Describe what the code of [`generate_grpc`] for Swift gets wrong. It is the
/// same as that of the official `flatc`.
pub fn swift_grpc_warnings(
    schema: &ResolvedSchema,
    gen_only_files: &Option<HashSet<String>>,
) -> Vec<String> {
    flatc::swift_grpc_warnings(schema, gen_only_files)
}

/// Generate Swift source code from a fully resolved FlatBuffers schema.
///
/// The generated code uses the official `FlatBuffers` Swift package. One file
/// holds all types; a namespace `A.B` becomes the type name prefix `A_B_`.
pub fn generate_swift(
    schema: &ResolvedSchema,
    opts: &SwiftCodeGenOptions,
) -> Result<String, CodeGenError> {
    require_common_features(schema)?;
    flatc::swift::generate(schema, opts)
}

/// Generate Java source code from a fully resolved FlatBuffers schema.
///
/// The generated code uses the official `com.google.flatbuffers` runtime.
/// There is one file per type: `A/B/Name.java` for type `Name` in `A.B`.
pub fn generate_java(
    schema: &ResolvedSchema,
    opts: &JavaCodeGenOptions,
) -> Result<Vec<GeneratedFile>, CodeGenError> {
    require_common_features(schema)?;
    let options = IdlOptions {
        gen_only_files: opts.gen_only_files.clone(),
        mutable_buffer: opts.gen_mutable,
        generate_object_based_api: opts.gen_object_api,
        object_prefix: opts.object_names.prefix.clone(),
        object_suffix: opts.object_names.suffix.clone(),
        one_file: opts.one_file.is_some(),
        filename_extension: opts.filename_extension.clone().unwrap_or_default(),
        java_package_prefix: opts.package_prefix.clone(),
        gen_nullable: opts.gen_nullable,
        gen_generated: opts.gen_generated,
        java_checkerframework: opts.checkerframework,
        java_primitive_has_method: opts.primitive_has_method,
        ..IdlOptions::default()
    };
    let file_name = opts.one_file.as_deref().unwrap_or_default();
    generate_flatc(schema, Language::Java, file_name, &options)
}

/// Generate Kotlin source code from a fully resolved FlatBuffers schema.
///
/// The generated code uses the official `com.google.flatbuffers` (Java)
/// runtime. There is one file per type: `A/B/Name.kt` for `Name` in `A.B`.
pub fn generate_kotlin(
    schema: &ResolvedSchema,
    opts: &KotlinCodeGenOptions,
) -> Result<Vec<GeneratedFile>, CodeGenError> {
    require_common_features(schema)?;
    let options = IdlOptions {
        gen_only_files: opts.gen_only_files.clone(),
        mutable_buffer: opts.gen_mutable,
        mini_reflect: if opts.reflect_names {
            MiniReflect::TypesAndNames
        } else {
            MiniReflect::None
        },
        one_file: opts.one_file.is_some(),
        filename_extension: opts.filename_extension.clone().unwrap_or_default(),
        gen_jvmstatic: opts.gen_jvmstatic,
        ..IdlOptions::default()
    };
    let file_name = opts.one_file.as_deref().unwrap_or_default();
    generate_flatc(schema, Language::Kotlin, file_name, &options)
}
