//! Python generator, a port of upstream's `idl_gen_python.cpp` and
//! `codegen/python.cpp` (Apache-2.0).

mod object_api;
mod stub;
mod table;

use std::collections::{BTreeMap, BTreeSet};

use super::base::{file, unsupported, CommentConfig, FloatConstants, GENERATED_WARNING};
use super::model::{BaseType, Definition, EnumDef, FieldDef, Idl, StructDef, Type};
use super::namer::{Escape, IdlNamer, NamerConfig};
use super::text::Case;
use crate::codegen::{CodeGenError, GeneratedFile};

const COMMENT: CommentConfig = CommentConfig {
    first_line: None,
    content_line_prefix: "#",
    last_line: None,
};

const INDENT: &str = "    ";

const FLOAT_CONSTANTS: FloatConstants = FloatConstants::Simple {
    nan: "float('nan')",
    pos_inf: "float('inf')",
    neg_inf: "float('-inf')",
};

const PYTHON_2_KEYWORDS: &[&str] = &[
    "and", "as", "assert", "break", "class", "continue", "def", "del", "elif", "else", "except",
    "exec", "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "not", "or",
    "pass", "print", "raise", "return", "try", "while", "with", "yield",
];

const PYTHON_3_KEYWORDS: &[&str] = &[
    "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif",
    "else", "except", "False", "finally", "for", "from", "global", "if", "import", "in", "is",
    "lambda", "None", "nonlocal", "not", "or", "pass", "raise", "return", "True", "try", "while",
    "with", "yield",
];

/// Major version of Python to generate code for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Version {
    /// Works with Python 2 and 3.
    Any,
    Python2,
    Python3,
}

impl Version {
    fn parse(text: &str) -> Result<Self, CodeGenError> {
        let mut rest = text;
        let major = read_number(&mut rest);
        let mut others_are_valid = true;
        for _ in 0..2 {
            rest = rest.trim_start();
            let mut chars = rest.chars();
            // Any separator will do.
            chars.next();
            rest = chars.as_str();
            others_are_valid &= read_number(&mut rest) >= 0;
        }
        match major {
            0 if others_are_valid => Ok(Self::Any),
            2 if others_are_valid => Ok(Self::Python2),
            3 if others_are_valid => Ok(Self::Python3),
            _ => Err(CodeGenError::Unsupported(format!(
                "the Python version '{text}' is not valid"
            ))),
        }
    }

    fn keywords(self) -> &'static [&'static str] {
        match self {
            Self::Python2 => PYTHON_2_KEYWORDS,
            Self::Any | Self::Python3 => PYTHON_3_KEYWORDS,
        }
    }
}

/// Take a number from the start of `text`. Without one, the result is 0 and
/// nothing after it is read, like with a failed C++ stream.
fn read_number(text: &mut &str) -> i64 {
    let trimmed = text.trim_start();
    let sign_len = usize::from(trimmed.starts_with(['-', '+']));
    let digits_len = trimmed[sign_len..]
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(trimmed.len() - sign_len);
    let (number, rest) = trimmed.split_at(sign_len + digits_len);
    if digits_len == 0 {
        *text = "";
        return 0;
    }
    *text = rest;
    let limit = if number.starts_with('-') {
        i64::MIN
    } else {
        i64::MAX
    };
    number.parse().unwrap_or(limit)
}

/// Module and name of each `from module import name`.
type ImportMap = BTreeSet<(String, String)>;

pub(super) fn generate(idl: &Idl<'_>) -> Result<Vec<GeneratedFile>, CodeGenError> {
    let version = Version::parse(&idl.opts.python_version)?;
    let mut files = Generator::new(idl, version).generate()?;
    if idl.opts.python_typing {
        files.extend(stub::StubGenerator::new(idl, version).generate()?);
    }
    Ok(files)
}

fn namer(idl: &Idl<'_>, version: Version, filename_extension: &str) -> IdlNamer {
    let config = NamerConfig {
        types: Case::Keep,
        constants: Case::ScreamingSnake,
        methods: Case::UpperCamel,
        functions: Case::UpperCamel,
        fields: Case::LowerCamel,
        variables: Case::LowerCamel,
        variants: Case::Keep,
        enum_variant_seperator: ".",
        escape_keywords: Escape::AfterConvertingCase,
        namespaces: Case::Keep,
        namespace_seperator: ".",
        object_prefix: String::new(),
        object_suffix: "T".to_string(),
        keyword_prefix: "",
        keyword_suffix: "_",
        filenames: Case::Keep,
        directories: Case::Keep,
        filename_suffix: String::new(),
        filename_extension: filename_extension.to_string(),
    };
    IdlNamer::new(config.with_flag_options(idl.opts), version.keywords())
}

/// Whether `def` is declared in the schema itself, not in an included file.
fn is_in_main_file(idl: &Idl<'_>, def: &Definition) -> bool {
    match idl.schema.fbs_files.last() {
        Some(file) => file.filename.as_deref().unwrap_or_default() == def.declaration_file,
        None => true,
    }
}

/// The module for an included file that was generated with `--gen-onefile`.
fn included_module(idl: &Idl<'_>, def: &Definition) -> String {
    let path = idl.opened_path(def);
    let stem = path.rfind('.').map_or(path, |dot| &path[..dot]);
    format!(
        "{}{stem}{}",
        idl.opts.include_prefix, idl.opts.filename_suffix
    )
    .replace('/', ".")
}

/// Upstream `Parser::LookupStruct`.
fn lookup_struct<'a>(idl: &'a Idl<'_>, qualified_name: &str) -> Option<&'a StructDef> {
    idl.structs
        .iter()
        .find(|def| def.def.fully_qualified_name() == qualified_name)
}

/// The root table that a `nested_flatbuffer` attribute names. Upstream looks from
/// the last namespace of the file, not from that of the table. It crashes if it
/// finds nothing there, where this uses the table that the schema means.
fn nested_struct<'a>(
    idl: &'a Idl<'_>,
    namer: &IdlNamer,
    field: &FieldDef,
) -> Option<&'a StructDef> {
    let name = field.def.attributes.lookup("nested_flatbuffer")?;
    lookup_struct(idl, name)
        .or_else(|| {
            let namespace = &idl.current_namespace;
            lookup_struct(idl, &namer.namespaced_type_name(namespace, name))
        })
        .or_else(|| field.nested_flatbuffer.map(|id| idl.struct_def(id)))
}

/// A line break and the indentation of the next line.
fn indents(levels: usize) -> String {
    format!("\n{}", INDENT.repeat(levels))
}

struct Generator<'a> {
    idl: &'a Idl<'a>,
    namer: IdlNamer,
}

impl<'a> Generator<'a> {
    fn new(idl: &'a Idl<'a>, version: Version) -> Self {
        Self {
            idl,
            namer: namer(idl, version, ".py"),
        }
    }

    fn generate(&self) -> Result<Vec<GeneratedFile>, CodeGenError> {
        let opts = self.idl.opts;
        let mut one_file_code = String::new();
        let mut one_file_imports = ImportMap::new();
        let mut files = BTreeMap::new();
        for def in self.idl.enums.iter().filter(|def| !def.def.generated) {
            let mut code = String::new();
            self.gen_enum(def, &mut code);
            if opts.generate_object_based_api && def.is_union {
                self.gen_union_creator(def, &mut code)?;
            }
            if opts.one_file {
                one_file_code.push_str(&code);
                one_file_code.push_str("\n\n");
                if opts.generate_object_based_api && def.is_union {
                    self.import_union_objects(def, &mut one_file_imports)?;
                }
            } else {
                self.save_type(&def.def, &code, None, &mut files);
            }
        }
        for def in self.idl.structs.iter().filter(|def| !def.def.generated) {
            let mut code = String::new();
            let mut imports = ImportMap::new();
            self.gen_struct(def, &mut code, &mut imports)?;
            if opts.generate_object_based_api {
                self.gen_struct_for_object_api(def, &mut code)?;
            }
            if opts.one_file {
                one_file_code.push_str(&code);
                one_file_code.push_str("\n\n");
                one_file_imports.extend(imports);
            } else {
                self.save_type(&def.def, &code, Some(&imports), &mut files);
            }
        }
        if !one_file_code.is_empty() {
            let module = format!("{}{}", self.idl.file_name, opts.filename_suffix);
            let head = self.file_head(
                &self.idl.current_namespace,
                &module,
                Some(&one_file_imports),
            );
            files.insert(format!("{module}.py"), head + &one_file_code);
        }
        Ok(files
            .into_iter()
            .map(|(path, code)| file(path, code))
            .collect())
    }

    /// Add the file of a type, and an `__init__.py` for each directory above.
    fn save_type(
        &self,
        def: &Definition,
        type_code: &str,
        imports: Option<&ImportMap>,
        files: &mut BTreeMap<String, String>,
    ) {
        let module = self.namer.file_stem(def);
        let directories = self.namer.directories(&def.namespace);
        for (end, _) in directories.match_indices('/') {
            files
                .entry(format!("{}/__init__.py", &directories[..end]))
                .or_default();
        }
        let code = self.file_head(&def.namespace, &module, imports) + type_code;
        files.insert(format!("{directories}{module}.py"), code);
    }

    /// The start of a file. `imports` is `None` if it needs no imports at all.
    fn file_head(&self, namespace: &[String], module: &str, imports: Option<&ImportMap>) -> String {
        let opts = self.idl.opts;
        let namespace = namespace.last().map_or("", String::as_str);
        let mut code = format!("# {GENERATED_WARNING}\n\n# namespace: {namespace}\n\n");
        let Some(imports) = imports else {
            return code;
        };
        code.push_str("import flatbuffers\n");
        if opts.python_gen_numpy {
            code.push_str("from flatbuffers.compat import import_numpy\n");
        }
        if opts.python_typing {
            code.push_str("from typing import Any\n");
            // A module cannot import itself.
            let local_import = format!(".{module}");
            for (from, name) in imports.iter().filter(|(from, _)| *from != local_import) {
                code.push_str(&format!("from {from} import {name}\n"));
            }
        }
        if opts.python_gen_numpy {
            code.push_str("np = import_numpy()\n\n");
        }
        code
    }

    /// The module that declares a type.
    fn module_for(&self, def: &Definition) -> String {
        if !self.idl.opts.one_file {
            self.namer.namespaced_type(def)
        } else if is_in_main_file(self.idl, def) {
            format!(".{}{}", self.idl.file_name, self.idl.opts.filename_suffix)
        } else {
            included_module(self.idl, def)
        }
    }

    /// The table or struct that a field, its elements or a union member are.
    fn target(&self, def: &Definition, ty: &Type) -> Result<&'a StructDef, CodeGenError> {
        self.idl
            .type_struct(ty)
            .ok_or_else(|| unsupported(def, "a table or struct is missing"))
    }

    /// Import the object class of a table or struct.
    fn import_object(&self, target: &StructDef, imports: &mut ImportMap) {
        imports.insert((self.module_for(&target.def), self.namer.object_type(target)));
    }

    /// Import the object classes of all tables and structs in a union.
    fn import_union_objects(
        &self,
        def: &EnumDef,
        imports: &mut ImportMap,
    ) -> Result<(), CodeGenError> {
        for val in &def.vals {
            if val.union_type.base_type == BaseType::Struct {
                self.import_object(self.target(&def.def, &val.union_type)?, imports);
            }
        }
        Ok(())
    }

    /// The type name that the accessors use (`GenTypeGet`).
    fn type_get(&self, ty: &Type) -> String {
        match ty.base_type {
            base_type if base_type.is_scalar() => base_type.python_type().to_string(),
            BaseType::String => "string".to_string(),
            BaseType::Vector | BaseType::Array => self.type_get(&ty.vector_type()),
            BaseType::Struct => self
                .idl
                .type_struct(ty)
                .map_or_else(String::new, |def| def.name().to_string()),
            _ => "*flatbuffers.Table".to_string(),
        }
    }

    /// The start of an expression that reads a value of the given type.
    fn getter(&self, ty: &Type) -> String {
        match ty.base_type {
            BaseType::String => "self._tab.String(".to_string(),
            BaseType::Union => "self._tab.Union(".to_string(),
            BaseType::Vector => self.getter(&ty.vector_type()),
            _ => format!(
                "self._tab.Get(flatbuffers.number_types.{}Flags, ",
                self.namer.method(&self.type_get(ty))
            ),
        }
    }

    /// The default of a field as a Python expression.
    fn default_value(&self, field: &FieldDef) -> Result<String, CodeGenError> {
        let base_type = field.ty.base_type;
        Ok(if field.is_scalar_optional() || !field.is_scalar() {
            "None".to_string()
        } else if base_type.is_bool() {
            if field.constant == "0" {
                "False"
            } else {
                "True"
            }
            .to_string()
        } else if base_type.is_float() {
            FLOAT_CONSTANTS.generate(field)?
        } else {
            field.constant.clone()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_the_same_versions_as_upstream() {
        // Arrange
        let cases = [
            ("", Some(Version::Any)),
            ("0", Some(Version::Any)),
            ("2.7", Some(Version::Python2)),
            ("3", Some(Version::Python3)),
            ("3.8.1", Some(Version::Python3)),
            ("python", Some(Version::Any)),
            ("4", None),
            ("-3", None),
            ("3.-1", None),
            ("3.8.-1", None),
        ];

        for (text, expected) in cases {
            // Act
            let version = Version::parse(text);

            // Assert
            assert_eq!(version.ok(), expected, "{text}");
        }
    }
}
