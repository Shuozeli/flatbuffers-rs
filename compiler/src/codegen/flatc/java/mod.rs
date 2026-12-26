//! Java generator, a port of upstream's `idl_gen_java.cpp` (Apache-2.0).
//!
//! The output differs from upstream where that does not compile: keywords are
//! also escaped in package names, file names and parameters of mutators, a
//! comment cannot end early, and `ulong` constants above the largest `long` are
//! written as the signed number with the same bits.
//!
//! It also differs where upstream loses or misreads data: optional scalars are
//! always written, keys have the order of all other languages and are found if
//! the writer left them out, unsigned elements of fixed-length arrays are read
//! as such, and an enum without members gets none.

mod object_api;
mod table;

use super::base::{
    file, gen_comment, unsupported, CommentConfig, FloatConstants, GENERATED_WARNING,
};
use super::model::{BaseType, Definition, EnumDef, FieldDef, Idl, StructDef, Type};
use super::namer::{Escape, IdlNamer, NamerConfig};
use super::text::Case;
use crate::codegen::idl_model::{self, Capabilities, EscapeOrder, Namer};
use crate::codegen::{CodeGenError, GeneratedFile, IdlOptions};

const KEYWORDS: &[&str] = &[
    "abstract",
    "assert",
    "boolean",
    "break",
    "byte",
    "case",
    "catch",
    "char",
    "class",
    "const",
    "continue",
    "default",
    "do",
    "double",
    "else",
    "enum",
    "extends",
    "final",
    "finally",
    "float",
    "for",
    "goto",
    "if",
    "implements",
    "import",
    "instanceof",
    "int",
    "interface",
    "long",
    "native",
    "new",
    "notify",
    "package",
    "private",
    "protected",
    "public",
    "return",
    "short",
    "static",
    "strictfp",
    "super",
    "switch",
    "synchronized",
    "this",
    "throw",
    "throws",
    "transient",
    "try",
    "void",
    "volatile",
    "while",
];

/// Names of the checks before generating.
const CHECKED_NAMES: Namer = Namer {
    order: EscapeOrder::AfterCase,
    keywords: KEYWORDS,
};

const RESERVED_TYPES: &[&str] = &[
    "BaseVector",
    "BooleanVector",
    "ByteVector",
    "Constants",
    "DoubleVector",
    "FlatBufferBuilder",
    "FloatVector",
    "IntVector",
    "LongVector",
    "ShortVector",
    "StringVector",
    "Struct",
    "UnionVector",
    "ByteBuffer",
    "ByteOrder",
    "Vector",
    "String",
    "Integer",
    "Long",
    "Float",
    "Double",
    "Math",
    "Override",
    "SuppressWarnings",
];

const FLOATS: FloatConstants = FloatConstants::Typed {
    double_prefix: "Double.",
    single_prefix: "Float.",
    nan: "NaN",
    pos_inf: "POSITIVE_INFINITY",
    neg_inf: "NEGATIVE_INFINITY",
};

const COMMENT: CommentConfig = CommentConfig {
    first_line: Some("/**"),
    content_line_prefix: " *",
    last_line: Some(" */"),
};

const IMPORTS: &str = "import com.google.flatbuffers.BaseVector;
import com.google.flatbuffers.BooleanVector;
import com.google.flatbuffers.ByteVector;
import com.google.flatbuffers.Constants;
import com.google.flatbuffers.DoubleVector;
import com.google.flatbuffers.FlatBufferBuilder;
import com.google.flatbuffers.FloatVector;
import com.google.flatbuffers.IntVector;
import com.google.flatbuffers.LongVector;
import com.google.flatbuffers.ShortVector;
import com.google.flatbuffers.StringVector;
import com.google.flatbuffers.Struct;
import com.google.flatbuffers.UnionVector;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
";

/// Average distance between enum values from which on there is no table of
/// their names.
const MAX_SPARSENESS: u64 = 5;

pub(super) fn generate(idl: &Idl<'_>) -> Result<Vec<GeneratedFile>, CodeGenError> {
    let capabilities = Capabilities {
        language: "Java",
        string_and_vector_defaults: false,
        reserved_types: RESERVED_TYPES,
        // A prefix is a package that every type can be reached through.
        global_types_from_namespaces: !idl.opts.java_package_prefix.is_empty(),
    };
    let filter = &idl.opts.gen_only_files;
    idl_model::check_supported(idl.schema, filter, &CHECKED_NAMES, &capabilities)?;
    JavaGenerator::new(idl).generate()
}

fn namer_config(opts: &IdlOptions) -> NamerConfig {
    NamerConfig {
        types: Case::Keep,
        constants: Case::ScreamingSnake,
        methods: Case::LowerCamel,
        functions: Case::LowerCamel,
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
        filename_extension: ".java".to_string(),
    }
    .with_flag_options(opts)
}

struct JavaGenerator<'a> {
    idl: &'a Idl<'a>,
    namer: IdlNamer,
    package_prefix: Vec<String>,
}

impl<'a> JavaGenerator<'a> {
    fn new(idl: &'a Idl<'a>) -> Self {
        let prefix = &idl.opts.java_package_prefix;
        let prefix = prefix.strip_suffix('.').unwrap_or(prefix);
        Self {
            idl,
            namer: IdlNamer::new(namer_config(idl.opts), KEYWORDS),
            package_prefix: if prefix.is_empty() {
                Vec::new()
            } else {
                prefix.split('.').map(str::to_string).collect()
            },
        }
    }

    fn generate(&self) -> Result<Vec<GeneratedFile>, CodeGenError> {
        let mut files = Vec::new();
        let mut one_file = String::new();
        let mut save = |class: &str, namespace: &[String], code: String, imports: bool| {
            if self.idl.opts.one_file {
                one_file += &code;
            } else {
                files.push(self.source_file(class, namespace, &code, imports));
            }
        };
        let object_api = self.idl.opts.generate_object_based_api;
        for (def, declared) in self.idl.enums.iter().zip(&self.idl.schema.enums) {
            if def.def.generated {
                continue;
            }
            let namespace = &def.def.namespace;
            let class = self.namer.type_(def);
            save(
                &class,
                namespace,
                self.gen_enum(def, !declared.values.is_empty())?,
                false,
            );
            if object_api && def.is_union {
                save(
                    &(class + "Union"),
                    namespace,
                    self.union_object(def)?,
                    false,
                );
            }
        }
        for def in self.idl.structs.iter().filter(|def| !def.def.generated) {
            let namespace = &def.def.namespace;
            let class = self.namer.type_(def);
            save(&class, namespace, self.gen_struct(def)?, true);
            if object_api {
                let class = self.namer.object_type(def);
                save(&class, namespace, self.struct_object(def)?, true);
            }
        }
        if !one_file.is_empty() {
            let namespace = &self.idl.current_namespace;
            files.push(self.source_file(self.idl.file_name, namespace, &one_file, true));
        }
        Ok(files)
    }

    fn source_file(
        &self,
        class: &str,
        namespace: &[String],
        code: &str,
        imports: bool,
    ) -> GeneratedFile {
        let mut package = self.package_prefix.clone();
        package.extend(namespace.iter().map(|part| self.namer.escape_keyword(part)));
        let mut out = format!("// {GENERATED_WARNING}\n\n");
        if !package.is_empty() {
            out += &format!("package {};\n\n", package.join("."));
        }
        if imports {
            out += IMPORTS;
            if self.idl.opts.gen_nullable {
                out += "\nimport javax.annotation.Nullable;\n";
            }
            if self.idl.opts.java_checkerframework {
                out += "\nimport org.checkerframework.dataflow.qual.Pure;\n";
            }
            out += "\n";
        }
        out += code;
        let path = format!(
            "{}{}{}",
            self.namer.directories(&package),
            self.namer.file_stem(class),
            self.namer.config.filename_extension
        );
        file(path, out)
    }

    // -- Types -------------------------------------------------------------

    /// A type name from another file: always with its package.
    fn prefixed(&self, name: &str) -> String {
        if self.package_prefix.is_empty() {
            name.to_string()
        } else {
            format!("{}.{name}", self.package_prefix.join("."))
        }
    }

    fn struct_type(&self, def: &StructDef) -> String {
        self.prefixed(&self.namer.namespaced_type(&def.def))
    }

    fn enum_type(&self, def: &EnumDef) -> String {
        self.prefixed(&self.namer.namespaced_type(&def.def))
    }

    /// The type of a value as it is stored.
    fn type_get(&self, ty: &Type) -> String {
        match ty.base_type {
            base_type if base_type.is_scalar() => base_type.java_type().to_string(),
            BaseType::String => "String".to_string(),
            BaseType::Vector | BaseType::Array => self.type_get(&ty.vector_type()),
            BaseType::Struct => self
                .idl
                .type_struct(ty)
                .map(|def| self.struct_type(def))
                .unwrap_or_default(),
            _ => "com.google.flatbuffers.Table".to_string(),
        }
    }

    /// The type of a value in the API, which is wide enough for unsigned ones.
    fn type_name_dest(&self, ty: &Type) -> String {
        self.type_get(&destination_type(ty))
    }

    /// Name of a method that contains the unchanged name of the type.
    fn legacy_method(&self, prefix: &str, def: &StructDef, suffix: &str) -> String {
        format!("{prefix}{}{suffix}", def.name())
    }

    // -- Defaults ----------------------------------------------------------

    fn default_value(&self, field: &FieldDef) -> Result<String, CodeGenError> {
        let optional = field.is_scalar_optional();
        let constant = if optional { "0" } else { &field.constant };
        Ok(match field.ty.base_type {
            BaseType::Bool => (constant != "0").to_string(),
            BaseType::ULong => signed_text(constant)? + "L",
            BaseType::UInt | BaseType::Long => format!("{constant}L"),
            BaseType::Double if optional => "0.0".to_string(),
            BaseType::Float if optional => "0f".to_string(),
            base_type if base_type.is_float() => FLOATS.generate(field)?,
            _ => constant.to_string(),
        })
    }

    // -- Enums -------------------------------------------------------------

    /// Upstream gives an enum without members one called `NONE`.
    fn gen_enum(&self, def: &EnumDef, has_members: bool) -> Result<String, CodeGenError> {
        let mut out = String::new();
        let class = self.namer.type_(def);
        let ty = java_dest(&def.underlying_type);
        comment(&def.def.doc_comment, &mut out, "");
        out += "@SuppressWarnings(\"unused\")\n";
        out += access(&def.def);
        out += &format!("final class {class} {{\n");
        out += &format!("  private {class}() {{ }}\n");
        if !has_members {
            out += "}\n\n";
            return Ok(out);
        }
        for val in &def.vals {
            comment(&val.doc_comment, &mut out, "  ");
            let value = def.value_text(val);
            let value = match def.underlying_type.base_type {
                BaseType::ULong => signed_text(&value)? + "L",
                BaseType::UInt | BaseType::Long => value + "L",
                _ => value,
            };
            out += &format!(
                "  public static final {ty} {} = {value};\n",
                self.namer.variant(val)
            );
        }

        let count = u64::try_from(def.vals.len()).unwrap_or(u64::MAX).max(1);
        if def.full_distance() / count < MAX_SPARSENESS && ty != "long" {
            out += "\n  public static final String[] names = { ";
            let mut previous = def.vals.first();
            for val in def.distinct_vals() {
                let distance = previous.map_or(0, |previous| def.distance(previous, val));
                for _ in 1..distance {
                    out += "\"\", ";
                }
                previous = Some(val);
                out += &format!("\"{}\", ", self.namer.variant(val));
            }
            let first = def
                .min_value()
                .filter(|val| val.is_non_zero())
                .map(|val| format!(" - {}", self.namer.variant(val)))
                .unwrap_or_default();
            out += "};\n\n";
            out += &format!("  public static String name(int e) {{ return names[e{first}]; }}\n");
        }
        out += "}\n\n";
        Ok(out)
    }
}

fn access(def: &Definition) -> &'static str {
    if def.attributes.has("private") {
        ""
    } else {
        "public "
    }
}

/// The signed number with the same bits, since Java has no unsigned `long`.
fn signed_text(constant: &str) -> Result<String, CodeGenError> {
    let bits: u64 = constant.parse().map_err(|_| {
        CodeGenError::Internal(format!("'{constant}' is not an unsigned 64-bit number"))
    })?;
    Ok(bits.cast_signed().to_string())
}

fn comment(lines: &[String], out: &mut String, prefix: &str) {
    if lines.iter().any(|line| line.contains("*/")) {
        let lines: Vec<_> = lines
            .iter()
            .map(|line| line.replace("*/", "*&#47;"))
            .collect();
        gen_comment(&lines, out, &COMMENT, prefix);
    } else {
        gen_comment(lines, out, &COMMENT, prefix);
    }
}

/// The type in the API for the serialized type `ty`, or for the elements of a
/// vector or array: Java has no unsigned types, so use the next larger one.
fn destination_type(ty: &Type) -> Type {
    match ty.base_type {
        BaseType::UChar | BaseType::UShort => Type::scalar(BaseType::Int),
        BaseType::UInt => Type::scalar(BaseType::Long),
        BaseType::Vector | BaseType::Array => destination_type(&ty.vector_type()),
        _ => *ty,
    }
}

/// Java type in the API of a single value. It is an offset for anything that
/// is not a scalar.
fn java_dest(ty: &Type) -> &'static str {
    if ty.is_series() {
        return ty.base_type.java_type();
    }
    destination_type(ty).base_type.java_type()
}

/// What makes a widened value unsigned.
fn destination_mask(ty: &Type) -> &'static str {
    match ty.base_type {
        BaseType::UChar => " & 0xFF",
        BaseType::UShort => " & 0xFFFF",
        BaseType::UInt => " & 0xFFFFFFFFL",
        // Upstream leaves fixed-length arrays out.
        BaseType::Vector | BaseType::Array => destination_mask(&ty.vector_type()),
        _ => "",
    }
}

fn single(ty: &Type) -> Type {
    if ty.is_series() {
        ty.vector_type()
    } else {
        *ty
    }
}

fn destination_cast(ty: &Type) -> &'static str {
    if single(ty).base_type == BaseType::UInt {
        "(long)"
    } else {
        ""
    }
}

/// Cast from the type in the API to the serialized one.
fn source_cast(ty: &Type) -> &'static str {
    match single(ty).base_type {
        BaseType::UInt => "(int) ",
        BaseType::UShort => "(short) ",
        BaseType::UChar => "(byte) ",
        _ => "",
    }
}

fn capitalized(name: &str) -> String {
    let mut chars = name.chars();
    chars
        .next()
        .map(|first| first.to_ascii_uppercase().to_string() + chars.as_str())
        .unwrap_or_default()
}

/// Suffix of the methods of `ByteBuffer`.
fn buffer_suffix(base_type: BaseType) -> String {
    match base_type.java_type() {
        "byte" => String::new(),
        ty => capitalized(ty),
    }
}

fn key_field(def: &StructDef) -> Result<&FieldDef, CodeGenError> {
    def.fields
        .iter()
        .rfind(|field| field.key && !field.deprecated)
        .ok_or_else(|| unsupported(&def.def, "its key field is deprecated"))
}
