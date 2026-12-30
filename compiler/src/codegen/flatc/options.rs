//! Options of the generators, named as in upstream's `IDLOptions`.

use std::collections::HashSet;

/// Case of the fields of C++ object API types.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CaseStyle {
    #[default]
    Unchanged,
    Upper,
    Lower,
}

/// How much type information C++ code carries at run time.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MiniReflect {
    #[default]
    None,
    Types,
    TypesAndNames,
}

/// Options shared by all generators in this module. `Default` has the same
/// values as upstream.
#[derive(Debug, Clone)]
pub struct IdlOptions {
    /// Generate only types declared in these files; `None` for all types
    /// (`--gen-all`).
    pub gen_only_files: Option<HashSet<String>>,
    pub mutable_buffer: bool,
    pub generate_object_based_api: bool,
    pub generate_name_strings: bool,
    pub gen_compare: bool,
    pub gen_absl_hash: bool,
    pub gen_nullable: bool,
    pub gen_generated: bool,
    pub gen_json_coders: bool,
    pub gen_jvmstatic: bool,
    pub one_file: bool,
    pub include_dependence_headers: bool,
    pub mini_reflect: MiniReflect,
    pub object_prefix: String,
    pub object_suffix: String,
    pub filename_suffix: String,
    /// Empty for the default extension of the language.
    pub filename_extension: String,
    pub include_prefix: String,
    pub keep_prefix: bool,
    pub no_leak_private_annotations: bool,
    pub set_empty_strings_to_null: bool,
    pub set_empty_vectors_to_null: bool,
    /// Directory that `declaration_file` paths are relative to; empty for the
    /// directory of the schema (`--bfbs-filenames`).
    pub project_root: String,

    // C++
    pub cpp_minify_enums: bool,
    pub prefixed_enums: bool,
    pub scoped_enums: bool,
    pub emit_min_max_enum_values: bool,
    pub union_value_namespacing: bool,
    pub cpp_object_api_pointer_type: String,
    pub cpp_object_api_string_type: String,
    pub cpp_object_api_string_flexible_constructor: bool,
    pub cpp_object_api_field_case_style: CaseStyle,
    pub cpp_direct_copy: bool,
    pub cpp_includes: Vec<String>,
    pub cpp_std: String,
    pub cpp_static_reflection: bool,
    pub binary_schema_gen_embed: bool,
    /// The serialized schema, for `binary_schema_gen_embed`.
    pub binary_schema: Vec<u8>,
    /// Whether a `.bfbs` file is written too. Upstream then generates code with
    /// its extension instead of that of the schema.
    pub with_binary_schema_file: bool,

    // C#
    pub cs_gen_json_serializer: bool,
    pub cs_global_alias: bool,

    // Java
    pub java_package_prefix: String,
    pub java_checkerframework: bool,
    pub java_primitive_has_method: bool,

    // Go
    pub go_import: String,
    pub go_namespace: String,
    pub go_module_name: String,

    // Python
    pub python_no_type_prefix_suffix: bool,
    pub python_typing: bool,
    pub python_decode_obj_api_strings: bool,
    pub python_version: String,
    pub python_gen_numpy: bool,

    // Rust
    pub rust_serialize: bool,
    pub rust_module_root_file: bool,
    /// Write `use` statements for included schemas, as upstream always does.
    pub rust_imports: bool,

    // Swift
    pub swift_implementation_only: bool,

    // TypeScript
    pub ts_no_import_ext: bool,
    pub ts_omit_entrypoint: bool,
    pub ts_undefined_for_optionals: bool,

    // gRPC
    pub grpc_filename_suffix: String,
    pub grpc_use_system_headers: bool,
    pub grpc_search_path: String,
    pub grpc_additional_headers: Vec<String>,
    pub grpc_callback_api: bool,
    pub grpc_python_typed_handlers: bool,
}

impl Default for IdlOptions {
    fn default() -> Self {
        Self {
            gen_only_files: None,
            mutable_buffer: false,
            generate_object_based_api: false,
            generate_name_strings: false,
            gen_compare: false,
            gen_absl_hash: false,
            gen_nullable: false,
            gen_generated: false,
            gen_json_coders: false,
            gen_jvmstatic: false,
            one_file: false,
            include_dependence_headers: true,
            mini_reflect: MiniReflect::None,
            object_prefix: String::new(),
            object_suffix: "T".to_string(),
            filename_suffix: "_generated".to_string(),
            filename_extension: String::new(),
            include_prefix: String::new(),
            keep_prefix: false,
            no_leak_private_annotations: false,
            set_empty_strings_to_null: true,
            set_empty_vectors_to_null: true,
            project_root: String::new(),
            cpp_minify_enums: false,
            prefixed_enums: true,
            scoped_enums: false,
            emit_min_max_enum_values: true,
            union_value_namespacing: true,
            cpp_object_api_pointer_type: "std::unique_ptr".to_string(),
            cpp_object_api_string_type: String::new(),
            cpp_object_api_string_flexible_constructor: false,
            cpp_object_api_field_case_style: CaseStyle::Unchanged,
            cpp_direct_copy: true,
            cpp_includes: Vec::new(),
            cpp_std: String::new(),
            cpp_static_reflection: false,
            binary_schema_gen_embed: false,
            binary_schema: Vec::new(),
            with_binary_schema_file: false,
            cs_gen_json_serializer: false,
            cs_global_alias: false,
            java_package_prefix: String::new(),
            java_checkerframework: false,
            java_primitive_has_method: false,
            go_import: String::new(),
            go_namespace: String::new(),
            go_module_name: String::new(),
            python_no_type_prefix_suffix: false,
            python_typing: false,
            python_decode_obj_api_strings: false,
            python_version: String::new(),
            python_gen_numpy: true,
            rust_serialize: false,
            rust_module_root_file: false,
            rust_imports: true,
            swift_implementation_only: false,
            ts_no_import_ext: false,
            ts_omit_entrypoint: false,
            ts_undefined_for_optionals: false,
            grpc_filename_suffix: ".fb".to_string(),
            grpc_use_system_headers: true,
            grpc_search_path: String::new(),
            grpc_additional_headers: Vec::new(),
            grpc_callback_api: false,
            grpc_python_typed_handlers: false,
        }
    }
}
