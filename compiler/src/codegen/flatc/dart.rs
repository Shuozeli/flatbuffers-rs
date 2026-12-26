//! Dart generator, a port of upstream's `idl_gen_dart.cpp` (Apache-2.0).

use std::collections::{BTreeMap, BTreeSet};

use super::base::{file, unsupported, GENERATED_WARNING};
use super::model::{BaseType, Definition, EnumDef, FieldDef, Idl, StructDef, Type};
use super::namer::{Escape, IdlNamer, NamerConfig};
use super::text::Case;
use crate::codegen::{CodeGenError, GeneratedFile};

const KEYWORDS: &[&str] = &[
    "abstract",
    "else",
    "import",
    "show",
    "as",
    "enum",
    "in",
    "static",
    "assert",
    "export",
    "interface",
    "super",
    "async",
    "extends",
    "is",
    "switch",
    "await",
    "extension",
    "late",
    "sync",
    "break",
    "external",
    "library",
    "this",
    "case",
    "factory",
    "mixin",
    "throw",
    "catch",
    "false",
    "new",
    "true",
    "class",
    "final",
    "null",
    "try",
    "const",
    "finally",
    "on",
    "typedef",
    "continue",
    "for",
    "operator",
    "var",
    "covariant",
    "Function",
    "part",
    "void",
    "default",
    "get",
    "required",
    "while",
    "deferred",
    "hide",
    "rethrow",
    "with",
    "do",
    "if",
    "return",
    "yield",
    "dynamic",
    "implements",
    "set",
];

macro_rules! emit {
    ($code:expr, $($arg:tt)*) => { $code.push_str(&format!($($arg)*)) };
}

pub(super) fn generate(idl: &Idl<'_>) -> Result<Vec<GeneratedFile>, CodeGenError> {
    let config = NamerConfig {
        types: Case::UpperCamel,
        constants: Case::ScreamingSnake,
        methods: Case::LowerCamel,
        functions: Case::Keep,
        fields: Case::LowerCamel,
        variables: Case::LowerCamel,
        variants: Case::Keep,
        enum_variant_seperator: ".",
        escape_keywords: Escape::AfterConvertingCase,
        namespaces: Case::Snake2,
        namespace_seperator: ".",
        object_prefix: String::new(),
        object_suffix: "T".to_string(),
        keyword_prefix: "$",
        keyword_suffix: "",
        filenames: Case::Keep,
        directories: Case::Keep,
        filename_suffix: "_generated".to_string(),
        filename_extension: ".dart".to_string(),
    };
    let generator = Generator {
        idl,
        namer: IdlNamer::new(config.with_flag_options(idl.opts), KEYWORDS),
    };
    let mut namespace_code: BTreeMap<String, String> = BTreeMap::new();
    for def in idl.enums.iter().filter(|def| !def.def.generated) {
        let namespace = generator.namer.namespace(&def.def.namespace);
        generator.gen_enum(def, namespace_code.entry(namespace).or_default())?;
    }
    for def in idl.structs.iter().filter(|def| !def.def.generated) {
        let namespace = generator.namer.namespace(&def.def.namespace);
        generator.gen_struct(def, namespace_code.entry(namespace).or_default())?;
    }
    Ok(namespace_code
        .iter()
        .map(|(namespace, code)| {
            let others = namespace_code.keys().filter(|other| *other != namespace);
            file(
                generator.filename(namespace),
                generator.gen_header(namespace, others) + code,
            )
        })
        .collect())
}

struct Generator<'a> {
    idl: &'a Idl<'a>,
    namer: IdlNamer,
}

/// A field with its position in the vtable.
type SlotField<'a> = (usize, &'a FieldDef);

/// Where the shared parts of builder and object API code are used.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    /// `finish` of an object builder, whose members are private.
    ObjectBuilder,
    /// `pack` of an object API class.
    Pack,
}

impl Target {
    fn member_prefix(self) -> &'static str {
        match self {
            Self::ObjectBuilder => "_",
            Self::Pack => "",
        }
    }
}

fn import_alias_name(namespace: &str) -> String {
    namespace.replace('.', "_")
}

/// The name of a schema file without directory and extension.
fn file_base(path: &str) -> &str {
    let path = path.rfind('.').map_or(path, |at| &path[..at]);
    path.rfind(['/', '\\']).map_or(path, |at| &path[at + 1..])
}

fn gen_doc_comment(lines: &[String], indent: &str, code: &mut String) {
    for line in lines {
        emit!(code, "{indent}/// {line}\n");
    }
}

fn enum_size(ty: &Type) -> usize {
    if ty.base_type.is_scalar() {
        ty.base_type.size_of()
    } else {
        1
    }
}

/// The default of a field as Dart code, or empty if there is none, in which
/// case the field is nullable.
fn default_value(field: &FieldDef, idl: &Idl<'_>) -> String {
    let base_type = field.ty.base_type;
    let constant = field.constant.as_str();
    if !constant.is_empty() && constant != "0" {
        if base_type.is_bool() {
            return "true".to_string();
        }
        if base_type.is_scalar() {
            match constant {
                "nan" | "+nan" | "-nan" => return "double.nan".to_string(),
                "inf" | "+inf" | "infinity" | "+infinity" => return "double.infinity".to_string(),
                "-inf" | "-infinity" => return "double.negativeInfinity".to_string(),
                _ => {}
            }
        }
        constant.to_string()
    } else if base_type.is_bool() {
        "false".to_string()
    } else if base_type.is_scalar() && !idl.is_union(&field.ty) {
        "0".to_string()
    } else {
        String::new()
    }
}

impl Generator<'_> {
    fn filename(&self, namespace: &str) -> String {
        self.file_for(self.idl.file_name, namespace)
    }

    fn file_for(&self, base: &str, namespace: &str) -> String {
        if namespace.is_empty() {
            self.namer.file(base)
        } else {
            self.namer.file(&format!("{base}_{namespace}"))
        }
    }

    fn gen_header<'b>(&self, namespace: &str, others: impl Iterator<Item = &'b String>) -> String {
        let mut code = format!("// {GENERATED_WARNING}\n");
        code.push_str(
            "// ignore_for_file: unused_import, unused_field, unused_element, \
             unused_local_variable, constant_identifier_names\n\n",
        );
        if !namespace.is_empty() {
            emit!(code, "library {namespace};\n\n");
        }
        code.push_str("import 'dart:typed_data' show Uint8List;\n");
        code.push_str("import 'package:flat_buffers/flat_buffers.dart' as fb;\n\n");
        for other in others {
            emit!(code, "import './{}'", self.filename(other));
            // Upstream writes `as ;`, which does not compile.
            if !other.is_empty() {
                emit!(code, " as {}", import_alias_name(other));
            }
            code.push_str(";\n");
        }
        code.push('\n');
        for import in self.included_imports(namespace) {
            code.push_str(&import);
        }
        code.push('\n');
        code
    }

    /// Import statements for the types of directly included files.
    fn included_imports(&self, current_namespace: &str) -> BTreeSet<String> {
        let own_file = self
            .idl
            .schema
            .fbs_files
            .last()
            .and_then(|file| file.filename.as_deref());
        let mut imports = BTreeSet::new();
        for included in &self.idl.included_files {
            if own_file == Some(included.filename.as_str()) {
                continue;
            }
            let structs = self.idl.structs.iter().map(|def| &def.def);
            let enums = self.idl.enums.iter().map(|def| &def.def);
            for def in structs
                .chain(enums)
                .filter(|def| def.declaration_file == included.filename)
            {
                imports.insert(self.import_statement(def, current_namespace));
            }
        }
        imports
    }

    fn import_statement(&self, def: &Definition, current_namespace: &str) -> String {
        let namespace = self.namer.namespace(&def.namespace);
        let filename = self.file_for(file_base(&def.declaration_file), &namespace);
        if namespace.is_empty() || namespace == current_namespace {
            format!("import './{filename}';\n")
        } else {
            format!(
                "import './{filename}' as {};\n",
                import_alias_name(&namespace)
            )
        }
    }

    /// Generate an enum declaration and its reader.
    fn gen_enum(&self, def: &EnumDef, code: &mut String) -> Result<(), CodeGenError> {
        gen_doc_comment(&def.def.doc_comment, "", code);
        let mut enum_type = self.namer.type_(def);
        if def.is_union {
            enum_type.push_str("TypeId");
        }
        let is_bit_flags = def.def.attributes.has("bit_flags");
        // A field of a bit flag enum may have the default 0 without a member
        // for it.
        let auto_default = is_bit_flags && def.find_by_value("0").is_none();

        emit!(code, "enum {enum_type} {{\n");
        let mut members: Vec<String> = def
            .vals
            .iter()
            .map(|val| format!("  {}({})", self.namer.variant(val), def.value_text(val)))
            .collect();
        if auto_default {
            members.push("  _default(0)".to_string());
        }
        emit!(code, "{};\n\n", members.join(",\n"));

        code.push_str("  final int value;\n");
        emit!(code, "  const {enum_type}(this.value);\n\n");
        emit!(code, "  factory {enum_type}.fromValue(int value) {{\n");
        code.push_str("    switch (value) {\n");
        for val in &def.vals {
            emit!(
                code,
                "      case {}: return {enum_type}.{};\n",
                def.value_text(val),
                self.namer.variant(val)
            );
        }
        if auto_default {
            emit!(code, "      case 0: return {enum_type}._default;\n");
        }
        code.push_str(
            "      default: throw StateError('Invalid value $value for bit flag enum');\n    }\n  }\n\n",
        );
        emit!(
            code,
            "  static {enum_type}? _createOrNull(int? value) =>\n      value == null ? null : {enum_type}.fromValue(value);\n\n"
        );
        if !is_bit_flags {
            let (Some(min), Some(max)) = (def.min_value(), def.max_value()) else {
                return Err(unsupported(&def.def, "an enum needs a member"));
            };
            emit!(
                code,
                "  static const int minValue = {};\n",
                def.value_text(min)
            );
            emit!(
                code,
                "  static const int maxValue = {};\n",
                def.value_text(max)
            );
        }
        emit!(
            code,
            "  static const fb.Reader<{enum_type}> reader = _{enum_type}Reader();\n}}\n\n"
        );

        emit!(
            code,
            "class _{enum_type}Reader extends fb.Reader<{enum_type}> {{\n"
        );
        emit!(code, "  const _{enum_type}Reader();\n\n");
        emit!(
            code,
            "  @override\n  int get size => {};\n\n",
            enum_size(&def.underlying_type)
        );
        emit!(
            code,
            "  @override\n  {enum_type} read(fb.BufferContext bc, int offset) =>\n"
        );
        emit!(
            code,
            "      {enum_type}.fromValue(const fb.{}Reader().read(bc, offset));\n}}\n\n",
            self.gen_type(&def.underlying_type)
        );
        Ok(())
    }

    fn gen_type(&self, ty: &Type) -> String {
        let name = match ty.base_type {
            BaseType::Bool => "Bool",
            BaseType::Char => "Int8",
            BaseType::UType | BaseType::UChar => "Uint8",
            BaseType::Short => "Int16",
            BaseType::UShort => "Uint16",
            BaseType::Int => "Int32",
            BaseType::UInt => "Uint32",
            BaseType::Long => "Int64",
            BaseType::ULong => "Uint64",
            BaseType::Float => "Float32",
            BaseType::Double => "Float64",
            BaseType::String => "String",
            BaseType::Vector => return self.gen_type(&ty.vector_type()),
            BaseType::Struct => match self.idl.type_struct(ty) {
                Some(def) => return self.namer.type_(def),
                None => "Table",
            },
            BaseType::Union => match self.idl.type_enum(ty) {
                Some(def) => return self.namer.type_(def) + "TypeId",
                None => "Table",
            },
            BaseType::None | BaseType::Array | BaseType::Vector64 => "Table",
        };
        name.to_string()
    }

    /// The expression for the reader of a field.
    fn reader(&self, field: &FieldDef, current: &[String]) -> Result<String, CodeGenError> {
        let ty = &field.ty;
        if ty.is_vector() {
            let element = ty.vector_type();
            match element.base_type {
                BaseType::Char if element.enum_def.is_none() => {
                    return Ok("const fb.Int8ListReader()".to_string());
                }
                BaseType::UChar if element.enum_def.is_none() => {
                    return Ok("const fb.Uint8ListReader()".to_string());
                }
                _ => {}
            }
            let type_name = self.dart_type(&element, current, field, "")?;
            // The list reader is const already.
            let reader = match element.base_type {
                BaseType::Bool => "fb.BoolReader()".to_string(),
                BaseType::String => "fb.StringReader()".to_string(),
                base_type if base_type.is_scalar() && element.enum_def.is_none() => {
                    format!("fb.{}Reader()", self.gen_type(&element))
                }
                _ => format!("{type_name}.reader"),
            };
            return Ok(format!("const fb.ListReader<{type_name}>({reader})"));
        }
        match ty.base_type {
            BaseType::Bool => Ok("const fb.BoolReader()".to_string()),
            BaseType::String => Ok("const fb.StringReader()".to_string()),
            base_type if base_type.is_scalar() => {
                Ok(format!("const fb.{}Reader()", self.gen_type(ty)))
            }
            _ => Ok(self.dart_type(ty, current, field, "")? + ".reader"),
        }
    }

    /// The Dart type of a value in code of the namespace `current`. The names
    /// of tables and structs end with `struct_suffix`.
    fn dart_type(
        &self,
        ty: &Type,
        current: &[String],
        field: &FieldDef,
        struct_suffix: &str,
    ) -> Result<String, CodeGenError> {
        if let Some(def) = self.idl.type_enum(ty) {
            if def.is_union && ty.base_type != BaseType::Union {
                return Ok(self.namer.type_(def) + "TypeId");
            }
            if def.is_union {
                return Ok("dynamic".to_string());
            }
            if ty.base_type != BaseType::Vector {
                let namespace = self.namer.namespace(&def.def.namespace);
                let name = self.namer.type_(def);
                // Upstream forgets that the import alias has no dots.
                return Ok(
                    if namespace.is_empty() || namespace == self.namer.namespace(current) {
                        name
                    } else {
                        format!("{namespace}.{name}")
                    },
                );
            }
        }
        Ok(match ty.base_type {
            BaseType::Bool => "bool".to_string(),
            BaseType::Float | BaseType::Double => "double".to_string(),
            base_type if base_type.is_integer() => "int".to_string(),
            BaseType::String => "String".to_string(),
            BaseType::Struct => {
                let def = self
                    .idl
                    .type_struct(ty)
                    .ok_or_else(|| unsupported(&field.def, "a type is missing"))?;
                self.maybe_wrap_namespace(self.namer.type_(def) + struct_suffix, current, field)
            }
            BaseType::Vector => format!(
                "List<{}>",
                self.dart_type(&ty.vector_type(), current, field, struct_suffix)?
            ),
            _ => return Err(unsupported(&field.def, "unsupported field type")),
        })
    }

    fn nullable_dart_type(
        &self,
        field: &FieldDef,
        current: &[String],
        nullable: bool,
        struct_suffix: &str,
    ) -> Result<String, CodeGenError> {
        let mut name = self.dart_type(&field.ty, current, field, struct_suffix)?;
        if nullable && name != "dynamic" {
            name.push('?');
        }
        Ok(name)
    }

    fn maybe_wrap_namespace(
        &self,
        type_name: String,
        current: &[String],
        field: &FieldDef,
    ) -> String {
        let definition = match self.idl.type_struct(&field.ty) {
            Some(def) => Some(&def.def),
            None => self.idl.type_enum(&field.ty).map(|def| &def.def),
        };
        let namespace = definition
            .map(|def| self.namer.namespace(&def.namespace))
            .unwrap_or_default();
        if namespace.is_empty() || namespace == self.namer.namespace(current) {
            type_name
        } else {
            format!("{}.{type_name}", import_alias_name(&namespace))
        }
    }

    /// Generate the accessor class of a table or struct with its builders.
    fn gen_struct(&self, def: &StructDef, code: &mut String) -> Result<(), CodeGenError> {
        let struct_type = self.namer.type_(def);
        gen_doc_comment(&def.def.doc_comment, "", code);
        emit!(code, "class {struct_type} {{\n");
        emit!(code, "  {struct_type}._(this._bc, this._bcOffset);\n");
        if !def.fixed {
            emit!(code, "  factory {struct_type}(List<int> bytes) {{\n");
            code.push_str("    final rootRef = fb.BufferContext.fromBytes(bytes);\n");
            code.push_str("    return reader.read(rootRef, 0);\n  }\n");
        }
        emit!(
            code,
            "\n  static const fb.Reader<{struct_type}> reader = _{struct_type}Reader();\n\n"
        );
        code.push_str("  final fb.BufferContext _bc;\n  final int _bcOffset;\n\n");

        let fields: Vec<SlotField<'_>> = def
            .fields
            .iter()
            .enumerate()
            .filter(|(_, field)| !field.deprecated)
            .collect();
        self.gen_getters(def, &fields, code)?;
        let object_api = self.idl.opts.generate_object_based_api;
        if object_api {
            code.push('\n');
            self.gen_unpack(def, &fields, code);
            emit!(
                code,
                "\n  static int pack(fb.Builder fbBuilder, {}? object) {{\n",
                self.namer.object_type(def)
            );
            code.push_str(
                "    if (object == null) return 0;\n    return object.pack(fbBuilder);\n  }\n",
            );
        }
        code.push_str("}\n\n");
        if object_api {
            self.gen_object_class(def, &fields, code)?;
        }
        self.gen_reader(def, code);
        self.gen_builder(def, &fields, code)?;
        self.gen_object_builder(def, &fields, code)
    }

    /// Generate the class of the object API.
    fn gen_object_class(
        &self,
        def: &StructDef,
        fields: &[SlotField<'_>],
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        gen_doc_comment(&def.def.doc_comment, "", code);
        let object_type = self.namer.object_type(def);
        emit!(code, "class {object_type} implements fb.Packable {{\n");

        let mut constructor_args = Vec::new();
        for (_, field) in fields {
            let field_name = self.namer.field(*field);
            let default = default_value(field, self.idl);
            let type_name = self.nullable_dart_type(
                field,
                &def.def.namespace,
                default.is_empty() && !def.fixed,
                "T",
            )?;
            gen_doc_comment(&field.def.doc_comment, "  ", code);
            emit!(code, "  {type_name} {field_name};\n");

            constructor_args.push(if def.fixed {
                format!("      required this.{field_name}")
            } else if default.is_empty() {
                format!("      this.{field_name}")
            } else {
                let default = match self.idl.type_enum(&field.ty) {
                    Some(enum_def) if field.ty.is_enum() => {
                        match enum_def.find_by_value(&default) {
                            Some(val) => self.namer.enum_variant(enum_def, val),
                            None => self.namer.type_(enum_def) + "._default",
                        }
                    }
                    _ => default,
                };
                format!("      this.{field_name} = {default}")
            });
        }
        if !constructor_args.is_empty() {
            emit!(
                code,
                "\n  {object_type}({{\n{}}});\n\n",
                constructor_args.join(",\n")
            );
        }

        code.push_str("  @override\n  int pack(fb.Builder fbBuilder) {\n");
        self.gen_build_statements(def, fields, Target::Pack, code)?;
        code.push_str("  }\n\n");
        self.gen_to_string(&object_type, fields, code);
        code.push_str("}\n\n");
        Ok(())
    }

    fn gen_unpack(&self, def: &StructDef, fields: &[SlotField<'_>], code: &mut String) {
        let args: Vec<String> = fields
            .iter()
            .map(|(_, field)| {
                let name = self.namer.field(*field);
                let is_nullable = default_value(field, self.idl).is_empty() && !def.fixed;
                let access = if is_nullable { "?" } else { "" };
                match field.ty.base_type {
                    BaseType::Struct | BaseType::Union => {
                        format!("      {name}: {name}{access}.unpack()")
                    }
                    BaseType::Vector if field.ty.element == BaseType::Struct => {
                        format!("      {name}: {name}{access}.map((e) => e.unpack()).toList()")
                    }
                    BaseType::Vector => format!("      {name}: {name}{access}.toList()"),
                    _ => format!("      {name}: {name}"),
                }
            })
            .collect();
        let object_type = self.namer.object_type(def);
        emit!(code, "  {object_type} unpack() => {object_type}(");
        if !args.is_empty() {
            emit!(code, "\n{}", args.join(",\n"));
        }
        code.push_str(");\n");
    }

    /// How code of a union refers to one of its members.
    fn union_member_type(
        &self,
        union_def: &EnumDef,
        member: &Type,
    ) -> Result<String, CodeGenError> {
        let target = self.idl.type_struct(member).ok_or_else(|| {
            unsupported(
                &union_def.def,
                "union members must be tables or structs in Dart",
            )
        })?;
        let name = self.namer.type_(target);
        let namespace = self.namer.namespace(&target.def.namespace);
        if namespace.is_empty() || target.def.namespace == union_def.def.namespace {
            return Ok(name);
        }
        Ok(format!("{}.{name}", import_alias_name(&namespace)))
    }

    fn gen_getters(
        &self,
        def: &StructDef,
        fields: &[SlotField<'_>],
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        let current = &def.def.namespace;
        for (_, field) in fields {
            let ty = &field.ty;
            let offset = field.offset;
            let field_name = self.namer.field(*field);
            let default = default_value(field, self.idl);
            let is_nullable = default.is_empty() && !def.fixed;
            let type_name = self.nullable_dart_type(field, current, is_nullable, "")?;
            gen_doc_comment(&field.def.doc_comment, "  ", code);
            emit!(code, "  {type_name} get {field_name}");
            let enum_def = self.idl.type_enum(ty);
            if let (BaseType::Union, Some(union_def)) = (ty.base_type, enum_def) {
                emit!(code, " {{\n    switch ({field_name}Type?.value) {{\n");
                for val in union_def.vals.iter().skip(1) {
                    emit!(
                        code,
                        "      case {}: return {}.reader.vTableGetNullable(_bc, _bcOffset, {offset});\n",
                        union_def.value_text(val),
                        self.union_member_type(union_def, &val.union_type)?
                    );
                }
                code.push_str("      default: return null;\n    }\n  }\n");
                continue;
            }

            let mut value = self.reader(field, current)?;
            if def.fixed {
                emit!(value, ".read(_bc, _bcOffset + {offset})");
            } else if is_nullable {
                emit!(value, ".vTableGetNullable(_bc, _bcOffset, {offset})");
            } else {
                emit!(value, ".vTableGet(_bc, _bcOffset, {offset}, {default})");
            }
            if enum_def.is_some() && ty.base_type != BaseType::Vector {
                let factory = if is_nullable {
                    "_createOrNull"
                } else {
                    "fromValue"
                };
                let enum_type = self.dart_type(ty, current, field, "")?;
                value = format!("{enum_type}.{factory}({value})");
            }
            emit!(code, " => {value};\n");
        }
        code.push('\n');
        self.gen_to_string(&self.namer.type_(def), fields, code);
        Ok(())
    }

    fn gen_to_string(&self, object_name: &str, fields: &[SlotField<'_>], code: &mut String) {
        let members: Vec<String> = fields
            .iter()
            .map(|(_, field)| {
                let name = self.namer.field(*field);
                // Escaped keywords start with `$`, which begins a substitution.
                format!("{}: ${{{name}}}", name.replace('$', "\\$"))
            })
            .collect();
        emit!(
            code,
            "  @override\n  String toString() {{\n    return '{object_name}{{{}}}';\n  }}\n",
            members.join(", ")
        );
    }

    fn gen_reader(&self, def: &StructDef, code: &mut String) {
        let struct_type = self.namer.type_(def);
        let kind = if def.fixed { "Struct" } else { "Table" };
        emit!(
            code,
            "class _{struct_type}Reader extends fb.{kind}Reader<{struct_type}> {{\n"
        );
        emit!(code, "  const _{struct_type}Reader();\n\n");
        if def.fixed {
            emit!(code, "  @override\n  int get size => {};\n\n", def.bytesize);
        }
        emit!(
            code,
            "  @override\n  {struct_type} createObject(fb.BufferContext bc, int offset) => \n    {struct_type}._(bc, offset);\n}}\n\n"
        );
    }

    fn gen_builder(
        &self,
        def: &StructDef,
        fields: &[SlotField<'_>],
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        if fields.is_empty() {
            return Ok(());
        }
        let builder_name = self.namer.type_(def) + "Builder";
        emit!(code, "class {builder_name} {{\n");
        emit!(code, "  {builder_name}(this.fbBuilder);\n\n");
        code.push_str("  final fb.Builder fbBuilder;\n\n");
        if def.fixed {
            self.gen_struct_builder_body(def, fields, code)?;
        } else {
            self.gen_table_builder_body(def, fields, code)?;
        }
        code.push_str("}\n\n");
        Ok(())
    }

    fn gen_struct_builder_body(
        &self,
        def: &StructDef,
        fields: &[SlotField<'_>],
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        let mut params = Vec::new();
        for (_, field) in fields {
            let type_name = if self.idl.is_struct(&field.ty) {
                "fb.StructBuilder".to_string()
            } else {
                self.dart_type(&field.ty, &def.def.namespace, field, "")?
            };
            params.push(format!("{type_name} {}", self.namer.field(*field)));
        }
        emit!(code, "  int finish({}) {{\n", params.join(", "));
        for (_, field) in fields.iter().rev() {
            let field_name = self.namer.field(*field);
            if field.padding != 0 {
                emit!(code, "    fbBuilder.pad({});\n", field.padding);
            }
            if self.idl.is_struct(&field.ty) {
                emit!(code, "    {field_name}();\n");
            } else {
                self.gen_put(field, &field_name, code);
            }
        }
        code.push_str("    return fbBuilder.offset;\n  }\n\n");
        Ok(())
    }

    fn gen_put(&self, field: &FieldDef, variable: &str, code: &mut String) {
        let access = if field.ty.enum_def.is_some() {
            ".value"
        } else {
            ""
        };
        emit!(
            code,
            "    fbBuilder.put{}({variable}{access});\n",
            self.gen_type(&field.ty)
        );
    }

    fn gen_table_builder_body(
        &self,
        def: &StructDef,
        fields: &[SlotField<'_>],
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        emit!(
            code,
            "  void begin() {{\n    fbBuilder.startTable({});\n  }}\n\n",
            def.fields.len()
        );
        for (slot, field) in fields {
            let add_field = self.namer.method2("add", *field);
            if field.is_scalar() {
                let variable = self.namer.variable(*field);
                let access = if field.ty.enum_def.is_some() {
                    "?.value"
                } else {
                    ""
                };
                emit!(
                    code,
                    "  int {add_field}({}? {variable}) {{\n    fbBuilder.add{}({slot}, {variable}{access});\n",
                    self.dart_type(&field.ty, &def.def.namespace, field, "")?,
                    self.gen_type(&field.ty)
                );
            } else if self.idl.is_struct(&field.ty) {
                emit!(
                    code,
                    "  int {add_field}(int offset) {{\n    fbBuilder.addStruct({slot}, offset);\n"
                );
            } else {
                emit!(
                    code,
                    "  int {add_field}Offset(int? offset) {{\n    fbBuilder.addOffset({slot}, offset);\n"
                );
            }
            code.push_str("    return fbBuilder.offset;\n  }\n");
        }
        code.push_str("\n  int finish() {\n    return fbBuilder.endTable();\n  }\n");
        Ok(())
    }

    fn gen_object_builder(
        &self,
        def: &StructDef,
        fields: &[SlotField<'_>],
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        let builder_name = self.namer.type_(def) + "ObjectBuilder";
        emit!(code, "class {builder_name} extends fb.ObjectBuilder {{\n");
        let mut params = String::new();
        let mut initializers = Vec::new();
        for (_, field) in fields {
            let type_name =
                self.nullable_dart_type(field, &def.def.namespace, !def.fixed, "ObjectBuilder")?;
            let variable = self.namer.variable(*field);
            emit!(code, "  final {type_name} _{variable};\n");
            let required = if def.fixed { "required " } else { "" };
            emit!(params, "    {required}{type_name} {variable},\n");
            initializers.push(format!("_{variable} = {variable}"));
        }
        emit!(code, "\n  {builder_name}(");
        if fields.is_empty() {
            code.push_str(");\n\n");
        } else {
            emit!(
                code,
                "{{\n{params}  }})\n      : {};\n\n",
                initializers.join(",\n        ")
            );
        }

        code.push_str("  /// Finish building, and store into the [fbBuilder].\n");
        code.push_str("  @override\n  int finish(fb.Builder fbBuilder) {\n");
        self.gen_build_statements(def, fields, Target::ObjectBuilder, code)?;
        code.push_str("  }\n\n");
        code.push_str("  /// Convenience method to serialize to byte list.\n");
        code.push_str("  @override\n  Uint8List toBytes([String? fileIdentifier]) {\n");
        code.push_str("    final fbBuilder = fb.Builder(deduplicateTables: false);\n");
        code.push_str("    fbBuilder.finish(finish(fbBuilder), fileIdentifier);\n");
        code.push_str("    return fbBuilder.buffer;\n  }\n}\n");
        Ok(())
    }

    /// Generate the statements that write an object from its members.
    fn gen_build_statements(
        &self,
        def: &StructDef,
        fields: &[SlotField<'_>],
        target: Target,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        for (_, field) in fields {
            if !field.is_scalar() && !self.idl.is_struct(&field.ty) {
                self.gen_offset_statement(field, target, code)?;
            }
        }
        if def.fixed {
            self.gen_struct_statements(fields, target, code);
        } else {
            self.gen_table_statements(def, fields, target, code);
        }
        Ok(())
    }

    /// Generate the statement that writes what a field refers to.
    fn gen_offset_statement(
        &self,
        field: &FieldDef,
        target: Target,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        let ty = &field.ty;
        let variable = self.namer.variable(field);
        let offset_name = format!("{variable}Offset");
        let member = format!("{}{variable}", target.member_prefix());
        let write = match target {
            Target::ObjectBuilder => "getOrCreateOffset",
            Target::Pack => "pack",
        };
        if target == Target::Pack && self.idl.is_vector_of_struct(ty) {
            emit!(
                code,
                "    int? {offset_name};\n    if ({member} != null) {{\n"
            );
            emit!(
                code,
                "      for (var e in {member}!.reversed) {{ e.pack(fbBuilder); }}\n"
            );
            emit!(
                code,
                "      {offset_name} = fbBuilder.endStructVector({member}!.length);\n    }}\n"
            );
            return Ok(());
        }
        let value = match ty.base_type {
            BaseType::Vector => {
                let element = ty.vector_type();
                let list = match element.base_type {
                    BaseType::String => {
                        format!("({member}!.map(fbBuilder.writeString).toList())")
                    }
                    BaseType::Struct if self.idl.is_struct(&element) => {
                        format!("OfStructs({member}!)")
                    }
                    BaseType::Struct => {
                        format!("({member}!.map((b) => b.{write}(fbBuilder)).toList())")
                    }
                    _ => {
                        let map = if ty.enum_def.is_some() {
                            ".map((f) => f.value).toList()"
                        } else {
                            ""
                        };
                        format!("{}({member}!{map})", self.gen_type(&element))
                    }
                };
                format!("{member} == null ? null\n        : fbBuilder.writeList{list}")
            }
            BaseType::String => {
                format!("{member} == null ? null\n        : fbBuilder.writeString({member}!)")
            }
            BaseType::Struct | BaseType::Union => format!("{member}?.{write}(fbBuilder)"),
            _ => return Err(unsupported(&field.def, "unsupported field type")),
        };
        emit!(code, "    final int? {offset_name} = {value};\n");
        Ok(())
    }

    fn gen_struct_statements(&self, fields: &[SlotField<'_>], target: Target, code: &mut String) {
        for (_, field) in fields.iter().rev() {
            let member = format!("{}{}", target.member_prefix(), self.namer.field(*field));
            if field.padding != 0 {
                emit!(code, "    fbBuilder.pad({});\n", field.padding);
            }
            if self.idl.is_struct(&field.ty) {
                let write = match target {
                    Target::ObjectBuilder => "finish",
                    Target::Pack => "pack",
                };
                emit!(code, "    {member}.{write}(fbBuilder);\n");
            } else {
                self.gen_put(field, &member, code);
            }
        }
        code.push_str("    return fbBuilder.offset;\n");
    }

    fn gen_table_statements(
        &self,
        def: &StructDef,
        fields: &[SlotField<'_>],
        target: Target,
        code: &mut String,
    ) {
        emit!(code, "    fbBuilder.startTable({});\n", def.fields.len());
        for (slot, field) in fields {
            let variable = self.namer.variable(*field);
            let member = format!("{}{variable}", target.member_prefix());
            if field.is_scalar() {
                let access = if field.ty.enum_def.is_none() {
                    ""
                } else if target == Target::Pack && !default_value(field, self.idl).is_empty() {
                    ".value"
                } else {
                    "?.value"
                };
                emit!(
                    code,
                    "    fbBuilder.add{}({slot}, {member}{access});\n",
                    self.gen_type(&field.ty)
                );
            } else if self.idl.is_struct(&field.ty) {
                let write = match target {
                    Target::ObjectBuilder => "finish",
                    Target::Pack => "pack",
                };
                emit!(code, "    if ({member} != null) {{\n");
                emit!(
                    code,
                    "      fbBuilder.addStruct({slot}, {member}!.{write}(fbBuilder));\n    }}\n"
                );
            } else {
                emit!(code, "    fbBuilder.addOffset({slot}, {variable}Offset);\n");
            }
        }
        code.push_str("    return fbBuilder.endTable();\n");
    }
}
