//! TypeScript generator, a port of upstream's `idl_gen_ts.cpp` (Apache-2.0).

macro_rules! emit {
    ($code:expr, $($arg:tt)*) => { $code.push_str(&format!($($arg)*)) };
}

mod enums;
mod imports;
mod object_api;
mod structs;
mod types;

use std::collections::{BTreeMap, BTreeSet};

use super::base::{file, unsupported, GENERATED_WARNING};
use super::model::{Definition, EnumDef, Idl, StructDef};
use super::namer::{Escape, IdlNamer, NamerConfig};
use super::text::Case;
use crate::codegen::{CodeGenError, GeneratedFile};
use imports::{Imports, TypeId};

/// From <https://github.com/microsoft/TypeScript/issues/2536>.
const KEYWORDS: &[&str] = &[
    "arguments",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "debugger",
    "default",
    "delete",
    "do",
    "else",
    "enum",
    "export",
    "extends",
    "false",
    "finally",
    "for",
    "function",
    "if",
    "import",
    "in",
    "instanceof",
    "new",
    "null",
    "Object",
    "return",
    "super",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "typeof",
    "var",
    "void",
    "while",
    "with",
    "as",
    "implements",
    "interface",
    "let",
    "package",
    "private",
    "protected",
    "public",
    "static",
    "yield",
    // Used with --ts-undefined-for-optionals.
    "undefined",
];

const ESLINT_DISABLE: &str = "/* eslint-disable @typescript-eslint/no-unused-vars, \
     @typescript-eslint/no-explicit-any, @typescript-eslint/no-non-null-assertion */";

pub(super) fn generate(idl: &Idl<'_>) -> Result<Vec<GeneratedFile>, CodeGenError> {
    // Upstream reads them as a `bigint`, but the values of the enum are strings.
    let is_wide = |def: &&EnumDef| def.is_union && def.underlying_type.base_type.size_of() == 8;
    if let Some(union) = idl.enums.iter().find(is_wide) {
        let reason = "an underlying type of 64 bits is not supported for TypeScript";
        return Err(unsupported(&union.def, reason));
    }
    let config = NamerConfig {
        types: Case::Keep,
        constants: Case::Keep,
        methods: Case::LowerCamel,
        functions: Case::LowerCamel,
        fields: Case::LowerCamel,
        variables: Case::LowerCamel,
        variants: Case::Keep,
        enum_variant_seperator: "::",
        escape_keywords: Escape::AfterConvertingCase,
        namespaces: Case::Keep,
        namespace_seperator: "_",
        object_prefix: String::new(),
        object_suffix: "T".to_string(),
        keyword_prefix: "",
        keyword_suffix: "_",
        filenames: Case::Dasher,
        directories: Case::Dasher,
        filename_suffix: "_generated".to_string(),
        filename_extension: ".ts".to_string(),
    };
    let generator = Generator {
        idl,
        namer: IdlNamer::new(config.with_flag_options(idl.opts), KEYWORDS),
        null: if idl.opts.ts_undefined_for_optionals {
            "undefined"
        } else {
            "null"
        },
    };
    generator.generate()
}

struct Generator<'a> {
    idl: &'a Idl<'a>,
    namer: IdlNamer,
    /// The value of something that a buffer does not have.
    null: &'static str,
}

/// The module that exports the types of a namespace, upstream `NsDefinition`.
struct NamespaceModule<'a> {
    file_path: String,
    /// The last component of the namespace.
    symbolic_name: &'a str,
    namespace: &'a [String],
    definitions: BTreeMap<String, &'a Definition>,
}

impl<'a> Generator<'a> {
    fn generate(&self) -> Result<Vec<GeneratedFile>, CodeGenError> {
        let mut files = Vec::new();
        let mut modules = BTreeMap::new();
        for (index, def) in self.idl.enums.iter().enumerate() {
            let id = TypeId::from_enum_index(index);
            let mut imports = Imports::new(id, self.namer.type_(def));
            let mut code = String::new();
            if !def.def.generated {
                self.gen_enum(def, id, &mut code, &mut imports)?;
            }
            self.track_namespace(&def.def, &mut modules);
            files.extend(self.type_file(&def.def, "", &imports, &code));
        }
        for (index, def) in self.idl.structs.iter().enumerate() {
            let id = TypeId::from_struct_index(index);
            let mut imports = Imports::new(id, self.namer.type_(def));
            let mut code = String::new();
            if !def.def.generated {
                self.gen_struct(def, id, &mut code, &mut imports)?;
            }
            self.track_namespace(&def.def, &mut modules);
            let runtime = "import * as flatbuffers from 'flatbuffers';\n\n";
            files.extend(self.type_file(&def.def, runtime, &imports, &code));
        }
        if !self.idl.opts.ts_omit_entrypoint {
            let entries = self.gen_entry_modules(modules, &files)?;
            files.extend(entries);
        }
        Ok(files)
    }

    fn file_header() -> String {
        format!("// {GENERATED_WARNING}\n\n{ESLINT_DISABLE}\n\n")
    }

    /// Upstream `SaveType`. There is no file for a type without code.
    fn type_file(
        &self,
        def: &Definition,
        runtime_import: &str,
        imports: &Imports,
        code: &str,
    ) -> Option<GeneratedFile> {
        if code.is_empty() {
            return None;
        }
        let path = format!(
            "{}{}.ts",
            self.namer.directories(&def.namespace),
            self.namer.file_stem(def)
        );
        let text = Self::file_header() + runtime_import + &imports.statements() + code;
        Some(file(path, text))
    }

    /// Upstream `TrackNsDef`.
    fn track_namespace(
        &self,
        def: &'a Definition,
        modules: &mut BTreeMap<String, NamespaceModule<'a>>,
    ) {
        let directories = self.namer.directories(&def.namespace);
        let path = directories.trim_end_matches('/').to_string();
        let module = modules
            .entry(path)
            .or_insert_with_key(|path| match def.namespace.last() {
                Some(last) => NamespaceModule {
                    file_path: format!("{path}.ts"),
                    symbolic_name: last,
                    namespace: &def.namespace,
                    definitions: BTreeMap::new(),
                },
                None => self.root_module(),
            });
        module
            .definitions
            .entry(self.namer.type_(def))
            .or_insert(def);
    }

    fn root_module(&self) -> NamespaceModule<'a> {
        NamespaceModule {
            file_path: format!("{}.ts", self.idl.file_name),
            symbolic_name: self.idl.file_name,
            namespace: &[],
            definitions: BTreeMap::new(),
        }
    }

    /// Upstream `generateEntry`: a module for each namespace that exports its
    /// types and the modules of the namespaces in it.
    ///
    /// Upstream lets such a module overwrite the one of a type with the same
    /// path. Here the module of the global namespace, which no generated code
    /// imports, gets another name, and elsewhere this is an error.
    fn gen_entry_modules(
        &self,
        mut modules: BTreeMap<String, NamespaceModule<'a>>,
        type_files: &[GeneratedFile],
    ) -> Result<Vec<GeneratedFile>, CodeGenError> {
        modules
            .entry(String::new())
            .or_insert_with(|| self.root_module());
        let taken: BTreeSet<&str> = type_files.iter().map(|file| file.path.as_str()).collect();
        let mut files = Vec::new();
        for module in modules.values() {
            let exports = self.gen_exports(module, &modules);
            if exports.is_empty() {
                continue;
            }
            let mut path = module.file_path.clone();
            if taken.contains(path.as_str()) {
                if !module.namespace.is_empty() {
                    return Err(CodeGenError::Unsupported(format!(
                        "namespace '{}': its module and the one of a type are both '{path}'",
                        module.namespace.join(".")
                    )));
                }
                path = format!("{}_generated.ts", self.idl.file_name);
            }
            files.push(file(path, Self::file_header() + &exports));
        }
        Ok(files)
    }

    fn gen_exports(
        &self,
        module: &NamespaceModule<'_>,
        modules: &BTreeMap<String, NamespaceModule<'_>>,
    ) -> String {
        let opts = self.idl.opts;
        let mut code = String::new();
        let last = module.namespace.last();
        let directory = self
            .namer
            .directories(last.map_or(&[], std::slice::from_ref));
        for (type_name, def) in &module.definitions {
            let is_struct = || {
                self.idl.structs.iter().any(|other| {
                    other.def.namespace == module.namespace && other.def.name == *type_name
                })
            };
            emit!(code, "export {{ {type_name}");
            if opts.generate_object_based_api && is_struct() {
                emit!(code, ", {}", self.exported_object_name(type_name));
            }
            emit!(
                code,
                " }} from './{directory}{}{}';\n",
                self.namer.file_stem(*def),
                self.import_extension()
            );
        }
        for child in child_modules(module, modules) {
            let shown = child.namespace.len().saturating_sub(2);
            let path = self.namer.directories(&child.namespace[shown..]);
            emit!(
                code,
                "export * as {} from './{}.js';\n",
                child.symbolic_name,
                path.trim_end_matches('/')
            );
        }
        code
    }

    fn exported_object_name(&self, type_name: &str) -> String {
        format!(
            "{}{type_name}{}",
            self.idl.opts.object_prefix, self.idl.opts.object_suffix
        )
    }

    fn import_extension(&self) -> &'static str {
        if self.idl.opts.ts_no_import_ext {
            ""
        } else {
            ".js"
        }
    }

    /// The name of the reader class, or of the object API class if there is one.
    fn struct_name(&self, def: &StructDef, object_api: bool) -> String {
        if object_api && self.idl.opts.generate_object_based_api {
            self.namer.object_type(def)
        } else {
            self.namer.type_(def)
        }
    }

    /// Upstream `GenDocComment`.
    fn gen_doc_comment(lines: &[String], code: &mut String, indent: &str) {
        if lines.is_empty() {
            return;
        }
        emit!(code, "{indent}/**\n");
        for line in lines {
            emit!(code, "{indent} *{}\n", line.replace("*/", "*\\/"));
        }
        emit!(code, "{indent} */\n");
    }

    fn type_struct<'t>(&'t self, ty: &super::model::Type) -> Result<&'t StructDef, CodeGenError> {
        self.idl
            .type_struct(ty)
            .ok_or_else(|| CodeGenError::Internal("a type without its struct".to_string()))
    }

    fn type_enum<'t>(
        &'t self,
        ty: &super::model::Type,
    ) -> Result<&'t super::model::EnumDef, CodeGenError> {
        self.idl
            .type_enum(ty)
            .ok_or_else(|| CodeGenError::Internal("a type without its enum".to_string()))
    }
}

/// The modules that the one of a namespace exports.
///
/// Upstream takes all namespaces of the next level, wherever they are. Those of
/// another parent are left out if the module would not compile with them.
fn child_modules<'m, 'a>(
    module: &NamespaceModule<'_>,
    modules: &'m BTreeMap<String, NamespaceModule<'a>>,
) -> Vec<&'m NamespaceModule<'a>> {
    let next_level = modules
        .values()
        .filter(|child| child.namespace.len() == module.namespace.len() + 1);
    let is_own = |child: &NamespaceModule<'_>| child.namespace.starts_with(module.namespace);
    let mut names: BTreeSet<&str> = module.definitions.keys().map(String::as_str).collect();
    names.extend(
        next_level
            .clone()
            .filter(|child| is_own(child))
            .map(|child| child.symbolic_name),
    );
    let grandparent = module
        .namespace
        .split_last()
        .map_or(&[][..], |(_, rest)| rest);
    next_level
        .filter(|child| {
            is_own(child)
                || (child.namespace.starts_with(grandparent) && names.insert(child.symbolic_name))
        })
        .collect()
}

/// The error for a field that a schema cannot have.
fn unexpected_type(def: &Definition) -> CodeGenError {
    unsupported(def, "its type is not supported for TypeScript")
}
