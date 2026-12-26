//! Kotlin generator, a port of upstream's `idl_gen_kotlin.cpp` (Apache-2.0).
//!
//! The output differs from upstream where that does not compile:
//! references to types with a keyword as name are escaped, packages hidden by
//! a field are imported under another name, a comment cannot end early,
//! and numbers too large for the type of the builder are written as signed
//! ones. Fixed-length arrays, which upstream rejects, are an addition.
//!
//! It also differs where upstream loses or misplaces data: optional scalars are
//! always written, keys have the order of all other languages and are found if
//! the writer left them out, unsigned defaults are recognized as such, and an
//! enum without members gets none.

mod builder;
mod getters;

use std::collections::BTreeSet;

use super::base::{file, unsupported, GENERATED_WARNING};
use super::kotlin_writer::{self as kotlin, companion_object, function, literal_suffix, Body};
use super::model::{BaseType, Definition, EnumDef, FieldDef, Idl, StructDef, Type};
use super::namer::{Escape, IdlNamer, NamerConfig};
use super::options::MiniReflect;
use super::text::Case;
use super::writer::TemplateWriter;
use crate::codegen::idl_model::{self, Capabilities, EscapeOrder, Namer};
use crate::codegen::{CodeGenError, GeneratedFile};

/// Names of the checks before generating.
const CHECKED_NAMES: Namer = Namer {
    order: EscapeOrder::BeforeCase,
    keywords: kotlin::KEYWORDS,
};

const CAPABILITIES: Capabilities = Capabilities {
    language: "Kotlin",
    string_and_vector_defaults: false,
    reserved_types: &[
        "BaseVector",
        "BooleanVector",
        "ByteVector",
        "Constants",
        "DoubleVector",
        "FlatBufferBuilder",
        "FloatVector",
        "LongVector",
        "StringVector",
        "Struct",
        "Table",
        "UnionVector",
        "ByteBuffer",
        "ByteOrder",
        "Array",
        "AssertionError",
        "Boolean",
        "BooleanArray",
        "Byte",
        "ByteArray",
        "Double",
        "DoubleArray",
        "Float",
        "FloatArray",
        "IndexOutOfBoundsException",
        "Int",
        "IntArray",
        "Long",
        "LongArray",
        "Short",
        "ShortArray",
        "String",
        "Suppress",
        "UByte",
        "UByteArray",
        "UInt",
        "UIntArray",
        "ULong",
        "ULongArray",
        "UShort",
        "UShortArray",
    ],
    global_types_from_namespaces: false,
};

const IMPORTS: &str = "import com.google.flatbuffers.BaseVector
import com.google.flatbuffers.BooleanVector
import com.google.flatbuffers.ByteVector
import com.google.flatbuffers.Constants
import com.google.flatbuffers.DoubleVector
import com.google.flatbuffers.FlatBufferBuilder
import com.google.flatbuffers.FloatVector
import com.google.flatbuffers.LongVector
import com.google.flatbuffers.StringVector
import com.google.flatbuffers.Struct
import com.google.flatbuffers.Table
import com.google.flatbuffers.UnionVector
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.sign
";

const BUILDER: &str = "builder: FlatBufferBuilder";

/// Parameters and variables of generated functions that name a type.
const LOCAL_NAMES: &[&str] = &["bb", "j", "key", "o", "obj"];

pub(super) fn generate(idl: &Idl<'_>) -> Result<Vec<GeneratedFile>, CodeGenError> {
    let filter = &idl.opts.gen_only_files;
    idl_model::check_supported(idl.schema, filter, &CHECKED_NAMES, &CAPABILITIES)?;
    let generator = KotlinGenerator {
        idl,
        namer: IdlNamer::new(namer_config(idl), kotlin::KEYWORDS),
    };
    let mut files = Vec::new();
    let mut one_file = String::new();
    let mut all_aliases = BTreeSet::new();
    for (def, declared) in idl.enums.iter().zip(&idl.schema.enums) {
        if def.def.generated {
            continue;
        }
        let code = generator.gen_enum(def, !declared.values.is_empty())?;
        if idl.opts.one_file {
            one_file += &code;
        } else {
            files.push(generator.source_file(def.name(), &def.def.namespace, None, &code));
        }
    }
    for def in idl.structs.iter().filter(|def| !def.def.generated) {
        let code = generator.gen_struct(def)?;
        let aliases = generator.import_aliases(def);
        if idl.opts.one_file {
            one_file += &code;
            all_aliases.extend(aliases);
        } else {
            let namespace = &def.def.namespace;
            files.push(generator.source_file(def.name(), namespace, Some(&aliases), &code));
        }
    }
    if !one_file.is_empty() {
        let namespace = &idl.current_namespace;
        files.push(generator.source_file(idl.file_name, namespace, Some(&all_aliases), &one_file));
    }
    Ok(files)
}

fn namer_config(idl: &Idl<'_>) -> NamerConfig {
    NamerConfig {
        types: Case::Keep,
        constants: Case::Keep,
        methods: Case::LowerCamel,
        functions: Case::Keep,
        fields: Case::LowerCamel,
        variables: Case::LowerCamel,
        variants: Case::Keep,
        enum_variant_seperator: "",
        escape_keywords: Escape::BeforeConvertingCase,
        namespaces: Case::Keep,
        namespace_seperator: "__",
        object_prefix: String::new(),
        object_suffix: "T".to_string(),
        keyword_prefix: "",
        keyword_suffix: "_",
        filenames: Case::Keep,
        directories: Case::Keep,
        filename_suffix: String::new(),
        filename_extension: ".kt".to_string(),
    }
    .with_flag_options(idl.opts)
}

struct KotlinGenerator<'a> {
    idl: &'a Idl<'a>,
    namer: IdlNamer,
}

impl KotlinGenerator<'_> {
    /// `aliases` is `None` for files that need no imports. Paths keep the
    /// names of the schema; only the code escapes keywords.
    fn source_file(
        &self,
        name: &str,
        namespace: &[String],
        aliases: Option<&BTreeSet<String>>,
        code: &str,
    ) -> GeneratedFile {
        let mut out = format!("// {GENERATED_WARNING}\n\n");
        if !namespace.is_empty() {
            out += &format!("package {}\n\n", self.package(namespace).join("."));
        }
        if let Some(aliases) = aliases {
            out += IMPORTS;
            for alias in aliases {
                out += alias;
                out += "\n";
            }
            out += "\n";
        }
        out += code;
        let path = format!(
            "{}{}{}",
            self.namer.directories(namespace),
            self.namer.file_stem(name),
            self.namer.config.filename_extension
        );
        file(path, out)
    }

    fn package(&self, namespace: &[String]) -> Vec<String> {
        namespace
            .iter()
            .map(|part| self.namer.escape_keyword(part))
            .collect()
    }

    // -- References to types -----------------------------------------------

    /// Package and name of a type.
    fn path(&self, def: &Definition) -> Vec<String> {
        let mut path = self.package(&def.namespace);
        path.push(self.namer.escape_keyword(&def.name));
        path
    }

    /// How the class for `from` refers to `target`. In Kotlin a property hides
    /// a package of the same name, so such packages need an import alias.
    fn reference(&self, from: &StructDef, target: &Definition) -> String {
        let path = self.path(target);
        if !self.is_hidden(from, &path) {
            path.join(".")
        } else if from.def.namespace == target.namespace {
            self.namer.escape_keyword(&target.name)
        } else {
            path.join("_")
        }
    }

    fn is_hidden(&self, from: &StructDef, path: &[String]) -> bool {
        match path {
            [package, _, ..] => {
                LOCAL_NAMES.contains(&package.as_str())
                    || from
                        .fields
                        .iter()
                        .any(|field| self.namer.field(field) == *package)
            }
            _ => false,
        }
    }

    /// Import aliases for the types that `reference` cannot name directly.
    fn import_aliases(&self, def: &StructDef) -> BTreeSet<String> {
        def.fields
            .iter()
            .filter(|field| !field.deprecated)
            .flat_map(|field| [field.ty.struct_def, field.nested_flatbuffer])
            .flatten()
            .map(|id| &self.idl.struct_def(id).def)
            .filter(|target| target.namespace != def.def.namespace)
            .map(|target| self.path(target))
            .filter(|path| self.is_hidden(def, path))
            .map(|path| format!("import {} as {}", path.join("."), path.join("_")))
            .collect()
    }

    /// The type of a value read by a class for `def`.
    fn type_get(&self, def: &StructDef, ty: &Type) -> String {
        match ty.base_type {
            base_type if base_type.is_scalar() => base_type.kotlin_type().to_string(),
            BaseType::String => "String".to_string(),
            BaseType::Vector | BaseType::Array => self.type_get(def, &ty.vector_type()),
            BaseType::Struct => self
                .idl
                .type_struct(ty)
                .map(|target| self.reference(def, &target.def))
                .unwrap_or_default(),
            _ => "Table".to_string(),
        }
    }

    /// Name of a method that contains the unchanged name of the type.
    fn legacy_method(&self, prefix: &str, def: &StructDef, suffix: &str) -> String {
        format!("{prefix}{}{suffix}", def.name())
    }

    // -- Enums -------------------------------------------------------------

    /// Upstream gives an enum without members one called `NONE`.
    fn gen_enum(&self, def: &EnumDef, has_members: bool) -> Result<String, CodeGenError> {
        let mut writer = TemplateWriter::new("    ");
        let w = &mut writer;
        let base_type = def.underlying_type.base_type;
        comment(w, &def.def.doc_comment);
        w.add("@Suppress(\"unused\")");
        w.add(format!(
            "class {} private constructor() {{",
            self.namer.type_(def)
        ));
        w.increment_indent();
        companion_object(w, &|w| {
            if !has_members {
                return Ok(());
            }
            for val in &def.vals {
                let value = def.value_text(val) + literal_suffix(base_type);
                w.set("name", self.namer.variant(val));
                w.set("type", base_type.kotlin_type());
                w.set("val", long_literal(value));
                comment(w, &val.doc_comment);
                w.add("const val {{name}}: {{type}} = {{val}}");
            }
            let has_names = self.idl.opts.mini_reflect == MiniReflect::TypesAndNames;
            if has_names && kotlin::has_name_table(def) {
                let table = kotlin::name_table(def);
                kotlin::property_one_line(w, "names", "Array<String>", &table);
                let first = def
                    .min_value()
                    .filter(|val| val.is_non_zero())
                    .map(|val| format!(" - {}.toInt()", self.namer.variant(val)))
                    .unwrap_or_default();
                let value = format!("names[e{first}]");
                self.one_line(w, "name", "e: Int", "String", self.is_static(), &value);
            }
            Ok(())
        })?;
        w.decrement_indent();
        w.add("}");
        writer.finish()
    }

    // -- Classes -----------------------------------------------------------

    fn is_static(&self) -> bool {
        self.idl.opts.gen_jvmstatic
    }

    fn gen_struct(&self, def: &StructDef) -> Result<String, CodeGenError> {
        let mut writer = TemplateWriter::new("    ");
        let w = &mut writer;
        let class = self.namer.type_(def);
        let superclass = if def.fixed { "Struct" } else { "Table" };
        comment(w, &def.def.doc_comment);
        w.add("@Suppress(\"unused\")");
        w.add(format!("class {class} : {superclass}() {{\n"));
        w.increment_indent();
        function(
            w,
            "__init",
            "_i: Int, _bb: ByteBuffer",
            "",
            false,
            &lines(&["__reset(_i, _bb)"]),
        )?;
        function(
            w,
            "__assign",
            "_i: Int, _bb: ByteBuffer",
            &class,
            false,
            &lines(&["__init(_i, _bb)", "return this"]),
        )?;
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            self.field_accessors(w, def, field)?;
        }
        if def.has_key && !def.fixed {
            self.keys_compare(w, key_field(def)?)?;
        }
        companion_object(w, &|w| {
            if def.fixed {
                self.struct_constructor(w, def)
            } else {
                self.table_functions(w, def)
            }
        })?;
        w.decrement_indent();
        w.add("}");
        writer.finish()
    }

    /// `fun name(params) : return_type = value`
    fn one_line(
        &self,
        w: &mut TemplateWriter,
        name: &str,
        params: &str,
        return_type: &str,
        is_static: bool,
        value: &str,
    ) {
        kotlin::jvm_static(w, is_static);
        let return_type = if return_type.is_empty() {
            String::new()
        } else {
            format!(" : {return_type}")
        };
        w.add(format!("fun {name}({params}){return_type} = {value}"));
    }
}

fn lines<'l>(
    lines: &'l [&'l str],
) -> impl Fn(&mut TemplateWriter) -> Result<(), CodeGenError> + 'l {
    move |w| {
        for line in lines {
            w.add(line);
        }
        Ok(())
    }
}

/// Write a comment. Comments nest in Kotlin, so it would end at another place
/// if the text has unbalanced delimiters.
fn comment(w: &mut TemplateWriter, text: &[String]) {
    if ends_early(text) {
        let text: Vec<_> = text
            .iter()
            .map(|line| line.replace("*/", "*&#47;").replace("/*", "&#47;*"))
            .collect();
        kotlin::comment(w, &text);
    } else {
        kotlin::comment(w, text);
    }
}

fn ends_early(text: &[String]) -> bool {
    let mut depth = 0_i64;
    for line in text {
        let mut rest = line.as_str();
        while let Some(position) = rest.find(['/', '*']) {
            rest = &rest[position..];
            let skip = if rest.starts_with("/*") {
                depth += 1;
                2
            } else if rest.starts_with("*/") {
                depth -= 1;
                2
            } else {
                1
            };
            if depth < 0 {
                return true;
            }
            rest = &rest[skip..];
        }
    }
    depth != 0
}

/// A number without its sign is a literal of its own in Kotlin, and that of the
/// smallest `Long` is out of range.
fn long_literal(value: String) -> String {
    if value == "-9223372036854775808L" {
        "Long.MIN_VALUE".to_string()
    } else {
        value
    }
}

fn single(ty: &Type) -> Type {
    if ty.is_series() {
        ty.vector_type()
    } else {
        *ty
    }
}

/// Conversion of a value read from the buffer to its unsigned type.
fn cast_to_unsigned(ty: &Type) -> &'static str {
    match single(ty).base_type {
        BaseType::UInt => ".toUInt()",
        BaseType::UChar | BaseType::UType => ".toUByte()",
        BaseType::UShort => ".toUShort()",
        BaseType::ULong => ".toULong()",
        _ => "",
    }
}

fn cast_to_signed(ty: &Type) -> &'static str {
    match single(ty).base_type {
        BaseType::UInt => ".toInt()",
        BaseType::UChar | BaseType::UType => ".toByte()",
        BaseType::UShort => ".toShort()",
        BaseType::ULong => ".toLong()",
        _ => "",
    }
}

fn signed_type(base_type: BaseType) -> &'static str {
    match base_type {
        BaseType::UInt => "Int",
        BaseType::ULong => "Long",
        BaseType::UChar | BaseType::UType => "Byte",
        BaseType::UShort => "Short",
        _ => base_type.kotlin_type(),
    }
}

/// Suffix of the methods of `ByteBuffer`.
fn buffer_suffix(base_type: BaseType) -> &'static str {
    match signed_type(base_type) {
        "Byte" | "Boolean" => "",
        ty => ty,
    }
}

fn key_field(def: &StructDef) -> Result<&FieldDef, CodeGenError> {
    def.fields
        .iter()
        .rfind(|field| field.key && !field.deprecated)
        .ok_or_else(|| unsupported(&def.def, "its key field is deprecated"))
}

/// `val name : ty` with a getter that has a block body.
fn getter(
    w: &mut TemplateWriter,
    name: &str,
    ty: &str,
    body: Body<'_>,
) -> Result<(), CodeGenError> {
    w.add(format!("val {name} : {ty}"));
    w.increment_indent();
    w.add("get() {");
    w.increment_indent();
    body(w)?;
    w.decrement_indent();
    w.add("}");
    w.decrement_indent();
    Ok(())
}

/// Look the field up in the vtable and choose between two results.
fn offset_choice(w: &mut TemplateWriter, offset: usize, found: &[&str], absent: &str) {
    w.add(format!("val o = __offset({offset})"));
    w.add("return if (o != 0) {");
    w.increment_indent();
    for line in found {
        w.add(line);
    }
    w.decrement_indent();
    w.add("} else {");
    w.increment_indent();
    w.add(absent);
    w.decrement_indent();
    w.add("}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_comments_do_not_end_early() {
        // Arrange
        let text = ["see /* a", "b */ and /* c */".to_string().as_str()].map(str::to_string);

        // Act
        let result = ends_early(&text);

        // Assert
        assert!(!result);
    }

    #[test]
    fn unbalanced_comment_delimiters_end_early() {
        // Arrange
        let texts = ["a */ b", "a /* b", "*/ /*"];

        // Act
        let results = texts.map(|text| ends_early(&[text.to_string()]));

        // Assert
        assert_eq!(results, [true, true, true]);
    }
}
