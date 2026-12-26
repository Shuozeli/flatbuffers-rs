//! Swift generator, a port of upstream's `idl_gen_swift.cpp` (Apache-2.0).
//!
//! The output is that of the official `flatc`, except where that is wrong or
//! does not compile; `docs/swift-java-kotlin.md` lists the differences.

mod checks;
mod enums;
mod json;
mod keys;
mod object_api;
mod structs;
mod table_reader;
mod table_writer;
mod tables;

use crate::schema::resolved::ResolvedSchema;

use super::base::GENERATED_WARNING;
use super::model::{BaseType, EnumVal, FieldDef, Idl, StructDef, Type};
use super::namer::{Escape, IdlNamer, NamerConfig};
use super::options::IdlOptions;
use super::text::{convert_snake, Case};
use super::writer::TemplateWriter;
use crate::codegen::{CodeGenError, SwiftCodeGenOptions};

pub(crate) use checks::{option_warnings, warnings};

const KEYWORDS: &[&str] = &[
    "associatedtype",
    "class",
    "deinit",
    "enum",
    "extension",
    "fileprivate",
    "func",
    "import",
    "init",
    "inout",
    "internal",
    "let",
    "open",
    "operator",
    "private",
    "protocol",
    "public",
    "rethrows",
    "static",
    "struct",
    "subscript",
    "typealias",
    "var",
    "break",
    "case",
    "continue",
    "default",
    "defer",
    "do",
    "else",
    "fallthrough",
    "for",
    "guard",
    "if",
    "in",
    "repeat",
    "return",
    "switch",
    "where",
    "while",
    "Any",
    "catch",
    "false",
    "is",
    "nil",
    "super",
    "self",
    "Self",
    "throw",
    "throws",
    "true",
    "try",
    "associativity",
    "convenience",
    "dynamic",
    "didSet",
    "final",
    "get",
    "infix",
    "indirect",
    "lazy",
    "left",
    "mutating",
    "none",
    "nonmutating",
    "optional",
    "override",
    "postfix",
    "precedence",
    "prefix",
    "Protocol",
    "required",
    "right",
    "set",
    "Type",
    "unowned",
    "weak",
    "willSet",
    "Void",
];

/// Suffix of the types that read and write a struct inside a buffer.
const MUTABLE: &str = "_Mutable";

const VALIDATE_FUNC: &str = "static func validateVersion() { FlatBuffersVersion_26_12_11() }";

/// Reads the position of the current field into `o`.
const GEN_OFFSET: &str = "let o = {{ACCESS}}.offset({{TABLEOFFSET}}.{{OFFSET}}); ";

fn namer_config() -> NamerConfig {
    NamerConfig {
        types: Case::Keep,
        constants: Case::LowerCamel,
        methods: Case::LowerCamel,
        functions: Case::LowerCamel,
        fields: Case::LowerCamel,
        variables: Case::LowerCamel,
        variants: Case::LowerCamel,
        enum_variant_seperator: ".",
        escape_keywords: Escape::AfterConvertingCase,
        namespaces: Case::Keep,
        namespace_seperator: "_",
        object_prefix: String::new(),
        object_suffix: "T".to_string(),
        keyword_prefix: "",
        keyword_suffix: "_",
        filenames: Case::Keep,
        directories: Case::Keep,
        filename_suffix: "_generated".to_string(),
        filename_extension: ".swift".to_string(),
    }
}

fn idl_options(opts: &SwiftCodeGenOptions) -> IdlOptions {
    IdlOptions {
        gen_only_files: opts.gen_only_files.clone(),
        mutable_buffer: opts.gen_mutable,
        generate_object_based_api: opts.gen_object_api,
        gen_json_coders: opts.gen_json_emit,
        include_dependence_headers: !opts.no_includes,
        object_prefix: opts.object_names.prefix.clone(),
        object_suffix: opts.object_names.suffix.clone(),
        swift_implementation_only: opts.implementation_only,
        ..IdlOptions::default()
    }
}

/// Generate the code of `schema`, one file for all types.
pub(crate) fn generate(
    schema: &ResolvedSchema,
    opts: &SwiftCodeGenOptions,
) -> Result<String, CodeGenError> {
    let options = idl_options(opts);
    checks::check_schema(schema, &options)?;
    let idl = Idl::new(schema, &options, "")?;
    let namer = IdlNamer::new(namer_config().with_flag_options(&options), KEYWORDS);
    checks::check_model(&idl, &namer)?;
    // Upstream leaves the checks out if the schema also uses another newer
    // feature, such as optional scalars, and then does not compile.
    let uses_arrays = idl
        .structs
        .iter()
        .flat_map(|def| &def.fields)
        .any(|field| field.ty.is_array());
    let mut generator = Generator {
        idl: &idl,
        opts: &options,
        namer,
        uses_arrays,
        code: TemplateWriter::new("  "),
    };
    generator.generate()?;
    generator.code.finish()
}

struct Generator<'a> {
    idl: &'a Idl<'a>,
    opts: &'a IdlOptions,
    namer: IdlNamer,
    /// `InlineArray` needs Swift 6.2 and the 2025 OS releases.
    uses_arrays: bool,
    code: TemplateWriter,
}

impl Generator<'_> {
    fn generate(&mut self) -> Result<(), CodeGenError> {
        self.code.set("ACCESS", "_accessor");
        self.code.set("TABLEOFFSET", "VT");
        self.code.add(format!("// {GENERATED_WARNING}"));
        self.code.add("// swiftlint:disable all");
        self.code.add("// swiftformat:disable all\n");

        if self.opts.include_dependence_headers {
            let implementation_only = if self.opts.swift_implementation_only {
                "internal "
            } else {
                ""
            };
            self.code.set("IMPLEMENTONLY", implementation_only);
            self.code.add("#if canImport(Common)");
            self.code.add("{{IMPLEMENTONLY}}import Common");
            self.code.add("#endif");
            self.code.add("");
            self.code.add("{{IMPLEMENTONLY}}import FlatBuffers\n");
        }

        if self.uses_arrays {
            self.code.add("#if compiler(>=6.2)");
        }
        self.generate_code()?;
        if self.uses_arrays {
            self.code.add("#endif");
        }
        Ok(())
    }

    fn generate_code(&mut self) -> Result<(), CodeGenError> {
        let idl = self.idl;
        for def in idl.enums.iter().filter(|def| !def.def.generated) {
            self.gen_enum(def)?;
        }
        let wanted = || idl.structs.iter().filter(|def| !def.def.generated);
        for def in wanted().filter(|def| def.fixed) {
            self.gen_struct_reader(def)?;
            self.gen_mutable_struct_reader(def)?;
        }
        for def in wanted().filter(|def| !def.fixed) {
            self.gen_table(def)?;
            if self.opts.generate_object_based_api {
                self.gen_object_api(def)?;
            }
        }
        Ok(())
    }

    // -- Code shared by several declarations -------------------------------

    fn indent(&mut self) {
        self.code.increment_indent();
    }

    fn outdent(&mut self) {
        self.code.decrement_indent();
    }

    fn set_access_type(&mut self, is_private: bool) {
        let access = if self.opts.swift_implementation_only || is_private {
            "internal"
        } else {
            "public"
        };
        self.code.set("ACCESS_TYPE", access);
    }

    /// The text goes through a value, so that `{{` or `\` in it has no meaning.
    fn gen_comment(&mut self, lines: &[String]) {
        for line in lines {
            self.code.set("COMMENT", line.as_str());
            self.code.add("/// {{COMMENT}}");
        }
    }

    fn gen_os_version_checks(&mut self) {
        if self.uses_arrays {
            self.code
                .add("@available(macOS 26.0, iOS 26.0, watchOS 26.0, tvOS 26.0, *)");
        }
    }

    /// Upstream `BuildObjectConstructor`.
    fn build_object_constructor(&mut self, body: &[String], header: &str) {
        self.code.set("HEADER", header);
        self.code.add("{{ACCESS_TYPE}} init({{HEADER}}) {");
        self.indent();
        for line in body {
            self.code.add(line);
        }
        self.outdent();
        self.code.add("}\n");
    }

    // -- Names and types ---------------------------------------------------

    /// Upstream `LegacySwiftVariant`: names that start with an upper-case
    /// letter are lower-cased as a whole.
    fn variant(&self, val: &EnumVal) -> String {
        variant_name(&self.namer, val)
    }

    fn gen_type(&self, ty: &Type) -> Result<String, CodeGenError> {
        self.gen_type_with(ty, false)
    }

    /// The type in the object API.
    fn gen_object_type(&self, ty: &Type) -> Result<String, CodeGenError> {
        self.gen_type_with(ty, true)
    }

    fn gen_type_with(&self, ty: &Type, object_api: bool) -> Result<String, CodeGenError> {
        if ty.base_type.is_scalar() {
            return Ok(match self.idl.type_enum(ty) {
                Some(def) => self.namer.namespaced_type(&def.def),
                None => basic_type(ty.base_type).to_string(),
            });
        }
        match ty.base_type {
            BaseType::Array | BaseType::Vector => self.gen_type_with(&ty.vector_type(), object_api),
            BaseType::String => Ok("String".to_string()),
            BaseType::Struct => {
                let def = self.struct_of(ty)?;
                Ok(if object_api && !def.fixed {
                    self.namer.namespaced_object_type(&def.def)
                } else {
                    self.namer.namespaced_type(&def.def)
                })
            }
            _ => Ok("FlatbuffersInitializable".to_string()),
        }
    }

    /// The table or struct that `ty`, or its elements, must refer to.
    fn struct_of(&self, ty: &Type) -> Result<&StructDef, CodeGenError> {
        self.idl
            .type_struct(ty)
            .ok_or_else(|| CodeGenError::Internal("type without a table or struct".to_string()))
    }

    // -- Defaults ----------------------------------------------------------

    fn enum_default_value(&self, field: &FieldDef) -> Result<String, CodeGenError> {
        let def = self.idl.type_enum(&field.ty).ok_or_else(|| {
            CodeGenError::Internal(format!("field '{}' is not an enum", field.name()))
        })?;
        // A default that is not a member reads as the first one, see
        // `checks::warnings`.
        def.find_by_value(&field.constant)
            .or(def.vals.first())
            .map(|val| format!(".{}", self.variant(val)))
            .ok_or_else(|| CodeGenError::Internal(format!("enum '{}' is empty", def.name())))
    }

    // -- Parts of accessors ------------------------------------------------

    fn gen_mutate(offset: &str, get_offset: &str, is_raw: bool) -> String {
        let raw = if is_raw { ".rawValue" } else { "" };
        format!(
            "@discardableResult {{{{ACCESS_TYPE}}}} func mutate({{{{FIELDVAR}}}}: \
             {{{{VALUETYPE}}}}) -> Bool {{{get_offset} return \
             {{{{ACCESS}}}}.mutate({{{{FIELDVAR}}}}{raw}, index: {offset}) }}"
        )
    }
}

fn variant_name(namer: &IdlNamer, val: &EnumVal) -> String {
    let name = if val.name.starts_with(|c: char| c.is_ascii_uppercase()) {
        val.name.to_ascii_lowercase()
    } else {
        val.name.clone()
    };
    namer.escape_keyword(&convert_snake(&name, Case::LowerCamel))
}

/// The `STYPE` column of upstream's `FLATBUFFERS_GEN_TYPES`.
fn basic_type(base_type: BaseType) -> &'static str {
    match base_type {
        BaseType::None | BaseType::UType | BaseType::UChar => "UInt8",
        BaseType::Bool => "Bool",
        BaseType::Char => "Int8",
        BaseType::Short => "Int16",
        BaseType::UShort => "UInt16",
        BaseType::Int => "Int32",
        BaseType::UInt => "UInt32",
        BaseType::Long => "Int64",
        BaseType::ULong => "UInt64",
        BaseType::Float => "Float32",
        BaseType::Double => "Double",
        BaseType::String => "String",
        BaseType::Vector
        | BaseType::Vector64
        | BaseType::Struct
        | BaseType::Union
        | BaseType::Array => "UOffset",
    }
}

fn swift_constant(field: &FieldDef) -> String {
    let constant = field.constant.as_str();
    match constant {
        "nan" | "+nan" | "-nan" => ".nan".to_string(),
        "inf" | "+inf" | "infinity" | "+infinity" => ".infinity".to_string(),
        "-inf" | "-infinity" => "-.infinity".to_string(),
        _ if field.ty.base_type.is_bool() => (constant != "0").to_string(),
        _ if field.ty.base_type.is_float() => float_literal(constant),
        _ => constant.to_string(),
    }
}

/// `text` as a Swift literal, which needs digits on both sides of the point,
/// and the exponent in a hexadecimal float. Upstream copies the schema's text.
fn float_literal(text: &str) -> String {
    let (sign, digits) = match text.strip_prefix(['-', '+']) {
        Some(digits) => (&text[..1], digits),
        None => ("", text),
    };
    let Some((whole, rest)) = digits.split_once('.') else {
        return text.to_string();
    };
    let is_hex = whole.starts_with("0x") || whole.starts_with("0X");
    let whole_digits = if is_hex { &whole[2..] } else { whole };
    let zero = if whole_digits.is_empty() { "0" } else { "" };
    let radix = if is_hex { 16 } else { 10 };
    let fraction_zero = if rest.starts_with(|c: char| c.is_digit(radix)) {
        ""
    } else {
        "0"
    };
    let exponent = if is_hex && !rest.contains(['p', 'P']) {
        "p0"
    } else {
        ""
    };
    format!("{sign}{whole}{zero}.{fraction_zero}{rest}{exponent}")
}

/// `text` as a string literal inside a template. Upstream escapes characters
/// outside ASCII as in JSON, `\u00e9`, which Swift rejects.
fn string_literal(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            // `{{` would start a template key.
            '{' if out.ends_with('{') => out.push_str("\\u{7b}"),
            c if c.is_control() => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn gen_reader_main_body(optional: &str) -> String {
    format!("{{{{ACCESS_TYPE}}}} var {{{{FIELDVAR}}}}: {{{{VALUETYPE}}}}{optional} {{ ")
}

fn gen_reader(ty: &str, at: &str) -> String {
    format!("{{{{ACCESS}}}}.readBuffer(of: {{{{{ty}}}}}.self, at: {at})")
}

fn gen_constructor(offset: &str) -> String {
    format!("{{{{VALUETYPE}}}}({{{{ACCESS}}}}.bb, o: {offset}) }}")
}

fn gen_enum_constructor(at: &str) -> String {
    format!(
        "{{{{VALUETYPE}}}}(rawValue: {}) ",
        gen_reader("BASEVALUE", at)
    )
}
