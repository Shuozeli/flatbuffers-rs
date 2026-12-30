//! Rust generator, a port of upstream's `idl_gen_rust.cpp` (Apache-2.0).

mod enums;
mod modules;
mod object_api;
mod root;
mod structs;
mod tables;
mod types;

use super::base::{file, generated_file_name, unsupported, GENERATED_WARNING};
use super::model::{Definition, EnumDef, FieldDef, Idl, StructDef};
use super::namer::{Escape, IdlNamer, NamerConfig};
use super::text::Case;
use super::writer::TemplateWriter;
use crate::codegen::type_map::doc_line;
use crate::codegen::{CodeGenError, GeneratedFile};
pub(super) use modules::generate_modules;

const KEYWORDS: &[&str] = &[
    // https://doc.rust-lang.org/book/second-edition/appendix-01-keywords.html
    "as",
    "break",
    "const",
    "continue",
    "crate",
    "else",
    "enum",
    "extern",
    "false",
    "fn",
    "for",
    "if",
    "impl",
    "in",
    "let",
    "loop",
    "match",
    "mod",
    "move",
    "mut",
    "pub",
    "ref",
    "return",
    "Self",
    "self",
    "static",
    "struct",
    "super",
    "trait",
    "true",
    "type",
    "unsafe",
    "use",
    "where",
    "while",
    // Future possible keywords
    "abstract",
    "alignof",
    "become",
    "box",
    "do",
    "final",
    "macro",
    "offsetof",
    "override",
    "priv",
    "proc",
    "pure",
    "sizeof",
    "typeof",
    "unsized",
    "virtual",
    "yield",
    // Other Rust terms we should not use
    "std",
    "usize",
    "isize",
    "u8",
    "i8",
    "u16",
    "i16",
    "u32",
    "i32",
    "u64",
    "i64",
    "u128",
    "i128",
    "f32",
    "f64",
    // Terms that we use ourselves
    "follow",
    "push",
    "to_little_endian",
    "from_little_endian",
    "ENUM_MAX",
    "ENUM_MIN",
    "ENUM_VALUES",
    // Keywords since the editions 2018 and 2024, which upstream does not know
    "async",
    "await",
    "dyn",
    "gen",
    "try",
];

fn namer_config() -> NamerConfig {
    NamerConfig {
        types: Case::Keep,
        constants: Case::ScreamingSnake,
        methods: Case::Snake,
        functions: Case::Snake,
        fields: Case::Keep,
        variables: Case::Keep,
        variants: Case::Keep,
        enum_variant_seperator: "::",
        escape_keywords: Escape::BeforeConvertingCase,
        namespaces: Case::Snake,
        namespace_seperator: "::",
        object_prefix: String::new(),
        object_suffix: "T".to_string(),
        keyword_prefix: "",
        keyword_suffix: "_",
        filenames: Case::Snake,
        directories: Case::Snake,
        filename_suffix: "_generated".to_string(),
        filename_extension: ".rs".to_string(),
    }
}

/// All types of a schema in one file. For `--rust-module-root-file`, there is
/// [`generate_modules`].
pub(super) fn generate(idl: &Idl<'_>) -> Result<Vec<GeneratedFile>, CodeGenError> {
    if idl.opts.rust_module_root_file {
        return generate_modules(&[idl]);
    }
    check_keys(idl)?;
    let code = Generator::new(idl).one_file()?;
    Ok(vec![file(generated_file_name(idl, "rs"), code)])
}

struct Generator<'a> {
    idl: &'a Idl<'a>,
    namer: IdlNamer,
    code: TemplateWriter,
    /// The namespace whose module is open.
    namespace: &'a [String],
}

impl<'a> Generator<'a> {
    fn new(idl: &'a Idl<'a>) -> Self {
        let mut code = TemplateWriter::new("    ");
        // Comments may contain what looks like a key.
        code.keep_unknown_keys();
        Self {
            idl,
            namer: IdlNamer::new(namer_config().with_flag_options(idl.opts), KEYWORDS),
            code,
            namespace: &[],
        }
    }

    fn one_file(mut self) -> Result<String, CodeGenError> {
        let idl = self.idl;
        self.code.add(format!("// {GENERATED_WARNING}"));
        self.code.add("// @generated");
        // Imports for the global scope, in case no namespace is used.
        self.gen_namespace_imports();
        // Rust does not permit re-opening modules.
        for namespace in &idl.namespaces {
            let is_wanted = |def: &Definition| def.namespace == *namespace && !def.generated;
            for def in idl.enums.iter().filter(|def| is_wanted(&def.def)) {
                self.set_namespace(namespace);
                self.gen_enum(def)?;
            }
            let structs = || idl.structs.iter().filter(|def| is_wanted(&def.def));
            for def in structs().filter(|def| def.fixed) {
                self.set_namespace(namespace);
                self.gen_struct(def)?;
            }
            for def in structs().filter(|def| !def.fixed) {
                self.set_namespace(namespace);
                self.gen_table_and_object(def)?;
            }
            if let Some(root) = idl.root().filter(|def| def.def.namespace == *namespace) {
                self.set_namespace(namespace);
                self.gen_root_table_functions(root);
            }
        }
        self.set_namespace(&[]);
        self.code.finish()
    }

    fn gen_table_and_object(&mut self, def: &'a StructDef) -> Result<(), CodeGenError> {
        self.gen_table(def)?;
        if self.idl.opts.generate_object_based_api {
            self.gen_table_object(def)?;
        }
        Ok(())
    }

    fn gen_namespace_imports(&mut self) {
        let opts = self.idl.opts;
        // Global attributes would interfere with users who `include!` the file.
        if opts.gen_only_files.is_some() && opts.rust_imports {
            for include in self.idl.all_includes {
                let without_extension = include
                    .rsplit_once('.')
                    .map_or(&**include, |(name, _)| name);
                let name = without_extension.rsplit(['/', '\\']).next();
                let module = format!("{}{}", name.unwrap_or_default(), opts.filename_suffix);
                // Upstream also writes names here that a module cannot have.
                let is_word = |c: char| c == '_' || c.is_alphanumeric();
                let module = module.replace(|c| !is_word(c), "_");
                self.code
                    .add(match opts.include_prefix.trim_end_matches('/') {
                        "" => format!("use crate::{module}::*;"),
                        prefix => format!("use crate::{}::{module}::*;", prefix.replace('/', "::")),
                    });
            }
        }
        if opts.rust_serialize {
            self.gen_serde_imports();
        }
        self.code.add("extern crate alloc;");
    }

    fn gen_serde_imports(&mut self) {
        self.code.add("extern crate serde;");
        self.code
            .add("use self::serde::ser::{Serialize, Serializer, SerializeStruct};");
    }

    /// Close and open modules to get to `namespace`.
    fn set_namespace(&mut self, namespace: &'a [String]) {
        let pairs = self.namespace.iter().zip(namespace);
        let common = pairs.take_while(|(old, new)| old == new).count();
        for component in self.namespace[common..].iter().rev() {
            self.code.decrement_indent();
            self.code.add(format!("}} // pub mod {component}"));
        }
        for component in &namespace[common..] {
            let module = self.namer.namespace_component(component);
            self.code.add("");
            self.code.add("#[allow(unused_imports, dead_code)]");
            self.code.add(format!("pub mod {module} {{"));
            self.code.increment_indent();
            self.gen_namespace_imports();
        }
        self.namespace = namespace;
    }

    /// The path to `name` in `namespace` relative to the open module, so that
    /// users can put the generated modules anywhere.
    fn wrap(&self, namespace: &[String], name: &str) -> String {
        let pairs = self.namespace.iter().zip(namespace);
        let common = pairs.take_while(|(old, new)| old == new).count();
        let mut path = "super::".repeat(self.namespace.len() - common);
        for component in &namespace[common..] {
            path.push_str(&self.namer.namespace_component(component));
            path.push_str("::");
        }
        path + name
    }

    fn wrap_def(&self, def: &Definition) -> String {
        self.wrap(&def.namespace, &self.namer.escape_keyword(&def.name))
    }

    /// The path to the object API type of `def`.
    fn native_name(&self, def: &Definition) -> String {
        self.wrap(&def.namespace, &self.namer.object_type(def))
    }

    fn gen_comment(&mut self, lines: &[String], prefix: &str) {
        for line in lines {
            self.code
                .add_comment(&format!("{prefix}///{}", doc_line(line)));
        }
    }

    fn set_access_type(&mut self, def: &Definition) {
        let is_private = self.idl.opts.no_leak_private_annotations && def.attributes.has("private");
        let access = if is_private { "pub(crate)" } else { "pub" };
        self.code.set("ACCESS_TYPE", access);
    }

    /// The name for `--gen-name-strings`.
    fn gen_fully_qualified_name_getter(&mut self, def: &Definition) {
        self.code.set("QUALIFIED_NAME", def.fully_qualified_name());
        self.code.add_lines(
            r#"
    pub const fn get_fully_qualified_name() -> &'static str {
        "{{QUALIFIED_NAME}}"
    }

"#,
        );
    }

    /// Functions to compare tables and structs by key.
    fn gen_key_field_methods(&mut self, field: &FieldDef) -> Result<(), CodeGenError> {
        let key_type = self.accessor_return_type(field, "")?;
        self.code.set("KEY_TYPE", key_type);
        let is_bit_flags = self.idl.type_enum(&field.ty).is_some_and(is_bit_flags_enum);
        // Neither floats nor bit flags are `Ord`, for which upstream has no
        // solution.
        let (bits, compare) = if is_bit_flags {
            (".bits()", "cmp(&val.bits())")
        } else if field.ty.base_type.is_float() {
            ("", "total_cmp(&val)")
        } else if field.ty.is_string() {
            ("", "cmp(val)")
        } else {
            ("", "cmp(&val)")
        };
        self.code.set("KEY_BITS", bits);
        self.code.set("COMPARE", compare);
        self.code.add_lines(
            r#"

#[inline]
pub fn key_compare_less_than(&self, o: &{{STRUCT_TY}}) -> bool {
    self.{{FIELD}}(){{KEY_BITS}} < o.{{FIELD}}(){{KEY_BITS}}
}

#[inline]
pub fn key_compare_with_value(&self, val: {{KEY_TYPE}}) -> ::core::cmp::Ordering {
    let key = self.{{FIELD}}(){{KEY_BITS}};
    key.{{COMPARE}}
}
"#,
        );
        Ok(())
    }
}

fn is_bit_flags_enum(def: &EnumDef) -> bool {
    def.def.attributes.has("bit_flags")
}

/// Reject keys for which Rust has no order; the code that upstream writes for
/// them does not compile.
fn check_keys(idl: &Idl<'_>) -> Result<(), CodeGenError> {
    for def in idl.structs.iter().filter(|def| !def.def.generated) {
        let mut keys = def.fields.iter().filter(|field| field.key);
        if let Some(key) = keys.find(|key| !key.is_scalar() && !key.ty.is_string()) {
            return Err(unsupported(
                &def.def,
                &format!(
                    "key '{}': only numeric, enum and string keys are supported for Rust",
                    key.name()
                ),
            ));
        }
    }
    Ok(())
}
