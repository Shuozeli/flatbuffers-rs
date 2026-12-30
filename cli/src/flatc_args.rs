//! Command-line options of the generators that follow upstream `flatc`.

use std::path::Path;

use clap::{ArgAction, Args, ValueEnum};
use flatc_rs_compiler::codegen::{
    CaseStyle, GrpcLanguage, IdlOptions, Language, MiniReflect, ObjectNames,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum FieldCaseStyle {
    Unchanged,
    Upper,
    Lower,
}

#[derive(Args)]
pub struct FlatcArgs {
    /// Generate C++ headers for tables/structs.
    #[arg(short = 'c', long)]
    cpp: bool,

    /// Generate C# classes for tables/structs.
    #[arg(short = 'n', long)]
    csharp: bool,

    /// Generate Dart classes for tables/structs.
    #[arg(short = 'd', long)]
    dart: bool,

    /// Generate Go files for tables/structs.
    #[arg(short = 'g', long)]
    go: bool,

    /// Generate JSON Schema.
    #[arg(long)]
    jsonschema: bool,

    /// Generate Kotlin Multiplatform classes for tables/structs.
    #[arg(long)]
    kotlin_kmp: bool,

    /// Generate Lobster files for tables/structs.
    #[arg(long)]
    lobster: bool,

    /// Generate Lua files for tables/structs.
    #[arg(short = 'l', long)]
    lua: bool,

    /// Generate Nim files for tables/structs.
    #[arg(long)]
    nim: bool,

    /// Generate PHP files for tables/structs.
    #[arg(long)]
    php: bool,

    /// Generate Python files for tables/structs.
    #[arg(short = 'p', long)]
    python: bool,

    /// Generate gRPC interfaces for the selected languages.
    #[arg(long)]
    pub grpc: bool,

    // -- Shared --
    /// Generate a single output file for C#, Go, Java, Kotlin and Python.
    #[arg(long)]
    gen_onefile: bool,

    /// Generate operator== for object-based API types.
    #[arg(long)]
    gen_compare: bool,

    /// Generate AbslHashValue for C++ structs and object-based API types.
    #[arg(long)]
    gen_absl_hash: bool,

    /// Add _Nullable for C++ pointers or @Nullable for Java.
    #[arg(long)]
    gen_nullable: bool,

    /// Add the @Generated annotation for Java.
    #[arg(long)]
    gen_generated: bool,

    /// Generate code that encodes types as JSON (Swift).
    #[arg(long)]
    gen_json_emit: bool,

    /// Add @JvmStatic to methods in Kotlin companion objects.
    #[arg(long)]
    gen_jvmstatic: bool,

    /// Add minimal type reflection to generated C++ code.
    #[arg(long)]
    reflect_types: bool,

    /// Prefix of object-based API types.
    #[arg(long, value_name = "PREFIX", default_value = "")]
    object_prefix: String,

    /// Suffix of object-based API types.
    #[arg(long, value_name = "SUFFIX", default_value = "T")]
    object_suffix: String,

    /// Prefix PATH to generated include statements.
    #[arg(long, value_name = "PATH")]
    include_prefix: Option<String>,

    /// Keep the original prefix of schema include statements.
    #[arg(long)]
    pub keep_prefix: bool,

    /// Write empty strings and vectors when packing object-based API types.
    #[arg(long)]
    force_empty: bool,

    /// Write empty vectors when packing object-based API types.
    #[arg(long)]
    force_empty_vectors: bool,

    /// Generate code that embeds the binary schema (C++).
    #[arg(long)]
    pub bfbs_gen_embed: bool,

    // -- C++ --
    /// Generate C++ enums without the array of values and the table of names.
    #[arg(long)]
    cpp_minify_enums: bool,

    /// Don't prefix enum values with the enum type in C++.
    #[arg(long)]
    no_prefix: bool,

    /// Use C++11 scoped and strongly typed enums.
    #[arg(long)]
    scoped_enums: bool,

    /// Don't generate MIN and MAX values for enums.
    #[arg(long)]
    no_emit_min_max_enum_values: bool,

    /// Don't add the namespace to the names of union members.
    #[arg(long)]
    no_union_value_namespacing: bool,

    /// Pointer type of the C++ object API.
    #[arg(long, value_name = "T", default_value = "std::unique_ptr")]
    cpp_ptr_type: String,

    /// String type of the C++ object API (default: std::string).
    #[arg(long, value_name = "T", default_value = "")]
    cpp_str_type: String,

    /// Construct custom C++ string types from a pointer and a length.
    #[arg(long)]
    cpp_str_flex_ctor: bool,

    /// Case of the fields of C++ object API types.
    #[arg(long, value_name = "STYLE", value_enum, default_value = "unchanged")]
    cpp_field_case_style: FieldCaseStyle,

    /// Don't generate direct copy methods for C++ object API types.
    #[arg(long)]
    no_cpp_direct_copy: bool,

    /// Add an #include to generated C++ files.
    #[arg(long, value_name = "FILE")]
    cpp_include: Vec<String>,

    /// C++ standard of the generated code: C++0x, C++11 or C++17.
    #[arg(long, value_name = "CPP_STD", default_value = "")]
    cpp_std: String,

    /// Generate C++17 compile-time reflection.
    #[arg(long)]
    cpp_static_reflection: bool,

    // -- C# --
    /// Prefix generated C# types with "global::".
    #[arg(long)]
    cs_global_alias: bool,

    /// Allow (de)serialization of C# object API types as JSON.
    #[arg(long, requires = "gen_object_api")]
    cs_gen_json_serializer: bool,

    // -- Java --
    /// Add a prefix to the generated package names of Java.
    #[arg(long, value_name = "PREFIX", default_value = "")]
    java_package_prefix: String,

    /// Add @Pure annotations of the Checker Framework to Java.
    #[arg(long)]
    java_checkerframework: bool,

    /// Generate `has` methods for scalar fields in Java.
    #[arg(long)]
    java_primitive_has_method: bool,

    // -- Go --
    /// Namespace that replaces the one of the schema in Go.
    #[arg(long, value_name = "NAMESPACE", default_value = "")]
    go_namespace: String,

    /// Import path of the FlatBuffers runtime in Go.
    #[arg(long, value_name = "IMPORT", default_value = "")]
    go_import: String,

    /// Module name that prefixes imports between generated Go packages.
    #[arg(long, value_name = "NAME", default_value = "")]
    go_module_name: String,

    // -- Python --
    /// Don't add the type as prefix or suffix to Python functions.
    #[arg(long)]
    python_no_type_prefix_suffix: bool,

    /// Generate Python type annotations.
    #[arg(long)]
    python_typing: bool,

    /// Python version to generate code for, such as 3 or 3.8.
    #[arg(long, value_name = "VERSION", default_value = "")]
    python_version: String,

    /// Decode strings of the Python object API from bytes.
    #[arg(long)]
    python_decode_obj_api_strings: bool,

    /// Generate NumPy helpers in Python (default: true).
    #[arg(long, value_name = "BOOL", num_args = 0..=1, require_equals = true,
          default_value_t = true, default_missing_value = "true",
          action = ArgAction::Set, overrides_with = "no_python_gen_numpy")]
    python_gen_numpy: bool,

    #[arg(long, hide = true)]
    no_python_gen_numpy: bool,

    // -- Swift --
    /// Import the FlatBuffers runtime with @_implementationOnly.
    #[arg(long)]
    swift_implementation_only: bool,

    // -- TypeScript --
    /// Leave out the extension of imports.
    #[arg(long)]
    ts_no_import_ext: bool,

    /// Don't generate the module that exports a whole schema.
    #[arg(long)]
    ts_omit_entrypoint: bool,

    /// Use undefined instead of null for optional fields that are not set.
    #[arg(long)]
    ts_undefined_for_optionals: bool,

    // -- gRPC --
    /// Suffix of generated gRPC files.
    #[arg(long, value_name = "SUFFIX", default_value = ".fb")]
    grpc_filename_suffix: String,

    /// Use <> instead of "" for gRPC includes in C++ (default: true).
    #[arg(long, value_name = "BOOL", num_args = 0..=1, require_equals = true,
          default_value_t = true, default_missing_value = "true",
          action = ArgAction::Set, overrides_with = "no_grpc_use_system_headers")]
    grpc_use_system_headers: bool,

    #[arg(long, hide = true)]
    no_grpc_use_system_headers: bool,

    /// Prefix of gRPC includes in C++.
    #[arg(long, value_name = "PATH", default_value = "")]
    grpc_search_path: String,

    /// Add an #include to generated gRPC files.
    #[arg(long, value_name = "FILE")]
    grpc_additional_header: Vec<String>,

    /// Generate the callback API of gRPC in C++.
    #[arg(long, value_name = "BOOL", num_args = 0..=1, require_equals = true,
          default_value_t = false, default_missing_value = "true",
          action = ArgAction::Set, overrides_with = "no_grpc_callback_api")]
    grpc_callback_api: bool,

    #[arg(long, hide = true)]
    no_grpc_callback_api: bool,

    /// Python gRPC handlers take and return FlatBuffers types.
    #[arg(long, value_name = "BOOL", num_args = 0..=1, require_equals = true,
          default_value_t = false, default_missing_value = "true",
          action = ArgAction::Set, overrides_with = "no_grpc_python_typed_handlers")]
    grpc_python_typed_handlers: bool,

    #[arg(long, hide = true)]
    no_grpc_python_typed_handlers: bool,
}

/// Options that other parts of the command line also use.
pub struct SharedOptions<'a> {
    pub gen_all: bool,
    pub gen_mutable: bool,
    pub gen_object_api: bool,
    pub gen_name_strings: bool,
    pub reflect_names: bool,
    pub no_includes: bool,
    pub no_leak_private_annotation: bool,
    pub rust_serialize: bool,
    pub rust_module_root_file: bool,
    pub filename_suffix: &'a str,
    pub filename_ext: Option<&'a str>,
    pub bfbs_filenames: Option<&'a Path>,
}

impl FlatcArgs {
    /// The selected languages in the order of upstream's help text.
    pub fn languages(&self) -> Vec<Language> {
        [
            (self.cpp, Language::Cpp),
            (self.csharp, Language::CSharp),
            (self.dart, Language::Dart),
            (self.go, Language::Go),
            (self.jsonschema, Language::JsonSchema),
            (self.kotlin_kmp, Language::KotlinKmp),
            (self.lobster, Language::Lobster),
            (self.lua, Language::Lua),
            (self.nim, Language::Nim),
            (self.php, Language::Php),
            (self.python, Language::Python),
        ]
        .into_iter()
        .filter_map(|(selected, language)| selected.then_some(language))
        .collect()
    }

    /// How types of the object API are named.
    pub fn object_names(&self) -> ObjectNames {
        ObjectNames {
            prefix: self.object_prefix.clone(),
            suffix: self.object_suffix.clone(),
        }
    }

    /// The gRPC generator of a language, if there is one.
    pub fn grpc_language(language: Language) -> Option<GrpcLanguage> {
        match language {
            Language::Cpp => Some(GrpcLanguage::Cpp),
            Language::Go => Some(GrpcLanguage::Go),
            Language::Java => Some(GrpcLanguage::Java),
            Language::Python => Some(GrpcLanguage::Python),
            Language::TypeScript => Some(GrpcLanguage::TypeScript),
            Language::CSharp
            | Language::Dart
            | Language::JsonSchema
            | Language::Kotlin
            | Language::KotlinKmp
            | Language::Lobster
            | Language::Lua
            | Language::Nim
            | Language::Php
            | Language::Rust => None,
        }
    }

    /// The generator options, without those that depend on the input file.
    pub fn options(&self, shared: &SharedOptions<'_>) -> IdlOptions {
        IdlOptions {
            gen_only_files: None,
            mutable_buffer: shared.gen_mutable,
            generate_object_based_api: shared.gen_object_api,
            generate_name_strings: shared.gen_name_strings,
            gen_compare: self.gen_compare,
            gen_absl_hash: self.gen_absl_hash,
            gen_nullable: self.gen_nullable,
            gen_generated: self.gen_generated,
            gen_json_coders: self.gen_json_emit,
            gen_jvmstatic: self.gen_jvmstatic,
            one_file: self.gen_onefile,
            include_dependence_headers: !(shared.no_includes || shared.gen_all || self.gen_onefile),
            mini_reflect: if shared.reflect_names {
                MiniReflect::TypesAndNames
            } else if self.reflect_types {
                MiniReflect::Types
            } else {
                MiniReflect::None
            },
            object_prefix: self.object_prefix.clone(),
            object_suffix: self.object_suffix.clone(),
            filename_suffix: shared.filename_suffix.to_string(),
            filename_extension: shared.filename_ext.unwrap_or_default().to_string(),
            include_prefix: self
                .include_prefix
                .as_deref()
                .map(directory_prefix)
                .unwrap_or_default(),
            keep_prefix: self.keep_prefix,
            no_leak_private_annotations: shared.no_leak_private_annotation,
            set_empty_strings_to_null: !self.force_empty,
            set_empty_vectors_to_null: !(self.force_empty || self.force_empty_vectors),
            project_root: shared
                .bfbs_filenames
                .map(|path| path.to_string_lossy().into_owned())
                .unwrap_or_default(),
            cpp_minify_enums: self.cpp_minify_enums,
            prefixed_enums: !(self.no_prefix || self.scoped_enums),
            scoped_enums: self.scoped_enums,
            emit_min_max_enum_values: !self.no_emit_min_max_enum_values,
            union_value_namespacing: !self.no_union_value_namespacing,
            cpp_object_api_pointer_type: self.cpp_ptr_type.clone(),
            cpp_object_api_string_type: self.cpp_str_type.clone(),
            cpp_object_api_string_flexible_constructor: self.cpp_str_flex_ctor,
            cpp_object_api_field_case_style: match self.cpp_field_case_style {
                FieldCaseStyle::Unchanged => CaseStyle::Unchanged,
                FieldCaseStyle::Upper => CaseStyle::Upper,
                FieldCaseStyle::Lower => CaseStyle::Lower,
            },
            cpp_direct_copy: !self.no_cpp_direct_copy,
            cpp_includes: self.cpp_include.clone(),
            cpp_std: self.cpp_std.clone(),
            cpp_static_reflection: self.cpp_static_reflection,
            binary_schema_gen_embed: self.bfbs_gen_embed,
            binary_schema: Vec::new(),
            with_binary_schema_file: false,
            cs_gen_json_serializer: self.cs_gen_json_serializer,
            cs_global_alias: self.cs_global_alias,
            java_package_prefix: self.java_package_prefix.clone(),
            java_checkerframework: self.java_checkerframework,
            java_primitive_has_method: self.java_primitive_has_method,
            go_import: self.go_import.clone(),
            go_namespace: self.go_namespace.clone(),
            go_module_name: self.go_module_name.clone(),
            python_no_type_prefix_suffix: self.python_no_type_prefix_suffix,
            python_typing: self.python_typing,
            python_decode_obj_api_strings: self.python_decode_obj_api_strings,
            python_version: self.python_version.clone(),
            python_gen_numpy: self.python_gen_numpy && !self.no_python_gen_numpy,
            rust_serialize: shared.rust_serialize,
            rust_module_root_file: shared.rust_module_root_file,
            rust_imports: !shared.no_includes,
            swift_implementation_only: self.swift_implementation_only,
            ts_no_import_ext: self.ts_no_import_ext,
            ts_omit_entrypoint: self.ts_omit_entrypoint,
            ts_undefined_for_optionals: self.ts_undefined_for_optionals,
            grpc_filename_suffix: self.grpc_filename_suffix.clone(),
            grpc_use_system_headers: self.grpc_use_system_headers
                && !self.no_grpc_use_system_headers,
            grpc_search_path: self.grpc_search_path.clone(),
            grpc_additional_headers: self.grpc_additional_header.clone(),
            grpc_callback_api: self.grpc_callback_api && !self.no_grpc_callback_api,
            grpc_python_typed_handlers: self.grpc_python_typed_handlers
                && !self.no_grpc_python_typed_handlers,
        }
    }
}

/// `path` with `/` separators, ending with one, and without a leading `./`.
fn directory_prefix(path: &str) -> String {
    let mut path = path.replace('\\', "/");
    if !path.is_empty() && !path.ends_with('/') {
        path.push('/');
    }
    match path.strip_prefix("./") {
        Some(rest) => rest.to_string(),
        None => path,
    }
}
