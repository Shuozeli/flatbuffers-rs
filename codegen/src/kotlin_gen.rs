//! Kotlin code generator for the official `com.google.flatbuffers` runtime.
//!
//! The generated API matches upstream `flatc --kotlin`, plus fixed-length
//! arrays, which upstream rejects. Function bodies differ from upstream only
//! where upstream output is wrong; see `docs/swift-java-kotlin.md`.

use std::collections::BTreeSet;

use flatc_rs_schema::resolved::{ResolvedEnum, ResolvedField, ResolvedObject, ResolvedSchema};
use flatc_rs_schema::{BaseType, Documentation, Namespace};

use crate::idl_model::{
    self, default_integer, default_real, enum_members, has_attribute, integer_text, is_key,
    is_optional_scalar, is_required, key_field, nested_table, real_text, upper_camel,
    vtable_offset, wire_fields, Capabilities, EscapeOrder, FieldShape, Namer, ValueType,
};
use crate::{
    field_offset, obj_byte_size, obj_min_align, should_generate, CodeGenError, CodeWriter,
    GeneratedFile, KotlinCodeGenOptions,
};

const NAMER: Namer = Namer {
    order: EscapeOrder::BeforeCase,
    keywords: &[
        "package",
        "as",
        "typealias",
        "class",
        "this",
        "super",
        "val",
        "var",
        "fun",
        "for",
        "null",
        "true",
        "false",
        "is",
        "in",
        "throw",
        "return",
        "break",
        "continue",
        "object",
        "if",
        "try",
        "else",
        "while",
        "do",
        "when",
        "interface",
        "typeof",
        "Any",
        "Character",
    ],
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

const BUILDER: &str = "builder: FlatBufferBuilder";

/// Parameters and variables of generated functions that name a type.
const LOCAL_NAMES: &[&str] = &["bb", "j", "key", "o", "obj"];

const IMPORTS: &[&str] = &[
    "com.google.flatbuffers.BaseVector",
    "com.google.flatbuffers.BooleanVector",
    "com.google.flatbuffers.ByteVector",
    "com.google.flatbuffers.Constants",
    "com.google.flatbuffers.DoubleVector",
    "com.google.flatbuffers.FlatBufferBuilder",
    "com.google.flatbuffers.FloatVector",
    "com.google.flatbuffers.LongVector",
    "com.google.flatbuffers.StringVector",
    "com.google.flatbuffers.Struct",
    "com.google.flatbuffers.Table",
    "com.google.flatbuffers.UnionVector",
    "java.nio.ByteBuffer",
    "java.nio.ByteOrder",
    "kotlin.math.sign",
];

pub(crate) fn generate(
    schema: &ResolvedSchema,
    opts: &KotlinCodeGenOptions,
) -> Result<Vec<GeneratedFile>, CodeGenError> {
    idl_model::check_supported(schema, &opts.gen_only_files, &NAMER, &CAPABILITIES)?;
    let mut files = Vec::new();
    for enum_def in &schema.enums {
        if should_generate(enum_def.declaration_file.as_deref(), &opts.gen_only_files) {
            let mut w = file_header(enum_def.namespace.as_ref(), false);
            enum_class(&mut w, enum_def);
            files.push(file(&enum_def.name, enum_def.namespace.as_ref(), w));
        }
    }
    for (index, obj) in schema.objects.iter().enumerate() {
        if should_generate(obj.declaration_file.as_deref(), &opts.gen_only_files) {
            let mut gen = ObjectGenerator {
                schema,
                obj,
                class: NAMER.escape(&obj.name),
                is_root: schema.root_table_index == Some(index),
                gen_mutable: opts.gen_mutable,
                w: file_header(obj.namespace.as_ref(), true),
            };
            gen.object_class()?;
            files.push(file(&obj.name, obj.namespace.as_ref(), gen.w));
        }
    }
    Ok(files)
}

/// File paths keep the schema names; only the code escapes keywords.
fn file(name: &str, namespace: Option<&Namespace>, w: CodeWriter) -> GeneratedFile {
    let mut path = idl_model::namespace_parts(namespace);
    path.push(name);
    GeneratedFile {
        path: format!("{}.kt", path.join("/")),
        code: w.finish(),
    }
}

fn namespace_path(namespace: Option<&Namespace>) -> Vec<String> {
    idl_model::namespace_parts(namespace)
        .into_iter()
        .map(|part| NAMER.escape(part))
        .collect()
}

fn file_header(namespace: Option<&Namespace>, imports: bool) -> CodeWriter {
    let mut w = CodeWriter::with_indent_unit("    ");
    w.line("// automatically generated by flatc-rs, do not modify");
    w.blank();
    let package = namespace_path(namespace).join(".");
    if !package.is_empty() {
        w.line(&format!("package {package}"));
        w.blank();
    }
    if imports {
        for import in IMPORTS {
            w.line(&format!("import {import}"));
        }
        w.blank();
    }
    w
}

fn doc(w: &mut CodeWriter, documentation: Option<&Documentation>) {
    let Some(documentation) = documentation.filter(|d| !d.lines.is_empty()) else {
        return;
    };
    w.line("/**");
    for line in &documentation.lines {
        // Kotlin comments nest, so both delimiters must be defused.
        let line = line.replace("*/", "*&#47;").replace("/*", "&#47;*");
        w.line(format!(" * {line}").trim_end());
    }
    w.line(" */");
}

fn enum_class(w: &mut CodeWriter, enum_def: &ResolvedEnum) {
    let base = enum_def.underlying_type.base_type;
    doc(w, enum_def.documentation.as_ref());
    w.line("@Suppress(\"unused\")");
    w.line(&format!(
        "class {} private constructor() {{",
        NAMER.escape(&enum_def.name)
    ));
    w.indent();
    w.line("companion object {");
    w.indent();
    for member in enum_members(enum_def) {
        doc(w, member.def.documentation.as_ref());
        w.line(&format!(
            "const val {}: {} = {}",
            NAMER.escape(&member.name),
            scalar_type(base),
            integer_literal(member.value, base)
        ));
    }
    w.dedent();
    w.line("}");
    w.dedent();
    w.line("}");
}

struct ObjectGenerator<'a> {
    schema: &'a ResolvedSchema,
    obj: &'a ResolvedObject,
    class: String,
    is_root: bool,
    gen_mutable: bool,
    w: CodeWriter,
}

impl ObjectGenerator<'_> {
    // -- Helpers -----------------------------------------------------------

    fn value_type(&self, value: ValueType) -> Result<String, CodeGenError> {
        if value.is_scalar() {
            Ok(scalar_type(value.base).into())
        } else if value.is_string() {
            Ok("String".into())
        } else if value.is_object() {
            Ok(self.reference(value.object(self.schema)?))
        } else {
            Ok("Table".into())
        }
    }

    /// How this class refers to `target`. In Kotlin a property hides a package
    /// of the same name, so such packages are reached through an import alias.
    fn reference(&self, target: &ResolvedObject) -> String {
        let path = object_path(target);
        if self.is_hidden(&path) && self.is_same_package(target) {
            NAMER.escape(&target.name)
        } else if self.is_hidden(&path) {
            path.join("_")
        } else {
            path.join(".")
        }
    }

    fn is_hidden(&self, path: &[String]) -> bool {
        path.len() > 1
            && (LOCAL_NAMES.contains(&path[0].as_str())
                || self.obj.fields.iter().any(|f| NAMER.field(f) == path[0]))
    }

    fn is_same_package(&self, target: &ResolvedObject) -> bool {
        namespace_path(target.namespace.as_ref()) == namespace_path(self.obj.namespace.as_ref())
    }

    /// Import aliases for the types that `reference` cannot name directly.
    fn import_aliases(&mut self) -> Result<(), CodeGenError> {
        let mut aliases = BTreeSet::new();
        for field in self.obj.fields.iter().filter(|f| !f.is_deprecated) {
            let value = FieldShape::of(field)?.value();
            let referenced = if value.is_object() {
                Some(value.object(self.schema)?)
            } else {
                nested_table(self.schema, self.obj, field)?
            };
            let referenced = referenced.filter(|target| !self.is_same_package(target));
            if let Some(path) = referenced.map(object_path).filter(|p| self.is_hidden(p)) {
                aliases.insert(format!("import {} as {}", path.join("."), path.join("_")));
            }
        }
        for alias in &aliases {
            self.w.line(alias);
        }
        if !aliases.is_empty() {
            self.w.blank();
        }
        Ok(())
    }

    fn open(&mut self, header: &str) {
        self.w.line(&format!("{header} {{"));
        self.w.indent();
    }

    fn close(&mut self) {
        self.w.dedent();
        self.w.line("}");
    }

    /// `val name : ty get() { body }`
    fn getter(&mut self, name: &str, ty: &str, body: &[String]) {
        self.w.line(&format!("val {name} : {ty}"));
        self.w.indent();
        self.open("get()");
        for line in body {
            self.w.line(line);
        }
        self.close();
        self.w.dedent();
    }

    /// Look the field up in the vtable and choose between two results.
    fn offset_choice(&mut self, offset: usize, found: &[&str], absent: &str) {
        self.w.line(&format!("val o = __offset({offset})"));
        self.open("return if (o != 0)");
        for line in found {
            self.w.line(line);
        }
        self.w.dedent();
        self.w.line("} else {");
        self.w.indent();
        self.w.line(absent);
        self.close();
    }

    /// Default returned by the getter of an absent scalar.
    fn getter_default(&self, field: &ResolvedField, value: ValueType) -> String {
        if is_optional_scalar(field) {
            return "null".into();
        }
        if value.is_float() {
            let is_float = value.base == BaseType::BASE_TYPE_FLOAT;
            let suffix = if is_float { "f" } else { "" };
            return real_literal(default_real(field), scalar_type(value.base), suffix);
        }
        let integer = default_integer(field);
        if value.is_bool() {
            return (integer != 0).to_string();
        }
        integer_literal(integer, value.base)
    }

    /// Default passed to the builder, which only has signed types.
    fn builder_default(&self, field: &ResolvedField, value: ValueType) -> String {
        if value.is_float() {
            return real_literal(default_real(field), "Double", "");
        }
        let integer = default_integer(field);
        match value.base {
            BaseType::BASE_TYPE_BOOL => (integer != 0).to_string(),
            BaseType::BASE_TYPE_LONG => integer_literal(integer, value.base),
            BaseType::BASE_TYPE_U_BYTE | BaseType::BASE_TYPE_U_TYPE => (integer as i8).to_string(),
            BaseType::BASE_TYPE_U_SHORT => (integer as i16).to_string(),
            BaseType::BASE_TYPE_U_INT => (integer as i32).to_string(),
            _ if integer == i64::MIN => "Long.MIN_VALUE".into(),
            _ => integer.to_string(),
        }
    }

    // -- Class -------------------------------------------------------------

    fn object_class(&mut self) -> Result<(), CodeGenError> {
        let obj = self.obj;
        let class = self.class.clone();
        let superclass = if obj.is_struct { "Struct" } else { "Table" };
        self.import_aliases()?;
        doc(&mut self.w, obj.documentation.as_ref());
        self.w.line("@Suppress(\"unused\")");
        self.open(&format!("class {class} : {superclass}()"));
        self.w.blank();
        self.open("fun __init(_i: Int, _bb: ByteBuffer) ");
        self.w.line("__reset(_i, _bb)");
        self.close();
        self.open(&format!("fun __assign(_i: Int, _bb: ByteBuffer) : {class}"));
        self.w.line("__init(_i, _bb)");
        self.w.line("return this");
        self.close();

        let fields = wire_fields(obj)?;
        for field in fields.iter().filter(|f| !f.is_deprecated) {
            self.field_accessors(field)?;
        }
        if let Some(key) = key_field(obj) {
            self.keys_compare(key)?;
        }
        self.open("companion object");
        if obj.is_struct {
            self.struct_constructor()?;
        } else {
            self.root_accessors();
            self.table_constructor(&fields)?;
            self.table_builder(&fields)?;
            if let Some(key) = key_field(obj) {
                self.lookup_by_key(key)?;
            }
        }
        self.close();
        self.close();
        Ok(())
    }

    fn root_accessors(&mut self) {
        let class = self.class.clone();
        self.w
            .line("fun validateVersion() = Constants.FLATBUFFERS_25_12_19()");
        self.w.line(&format!(
            "fun getRootAs{class}(_bb: ByteBuffer): {class} = getRootAs{class}(_bb, {class}())"
        ));
        self.open(&format!(
            "fun getRootAs{class}(_bb: ByteBuffer, obj: {class}): {class}"
        ));
        self.w.line("_bb.order(ByteOrder.LITTLE_ENDIAN)");
        self.w
            .line("return (obj.__assign(_bb.getInt(_bb.position()) + _bb.position(), _bb))");
        self.close();
        if let (true, Some(ident)) = (self.is_root, &self.schema.file_ident) {
            self.w.line(&format!(
                "fun {class}BufferHasIdentifier(_bb: ByteBuffer) : Boolean = \
                 __has_identifier(_bb, {})",
                string_literal(ident)
            ));
        }
    }

    // -- Accessors ---------------------------------------------------------

    fn field_accessors(&mut self, field: &ResolvedField) -> Result<(), CodeGenError> {
        let shape = FieldShape::of(field)?;
        let value = shape.value();
        let name = NAMER.field(field);
        let ty = self.value_type(value)?;
        let required = is_required(field);
        let absent = if required {
            format!("throw AssertionError(\"No value for (required) field {name}\")")
        } else {
            "null".to_string()
        };
        let nullable = if required { "" } else { "?" };
        let read = read_function(value, "bb");
        let cast = to_unsigned(value.base);
        let is_struct = self.obj.is_struct;
        let offset = if is_struct {
            field_offset(field)?
        } else {
            vtable_offset(field)?
        };
        doc(&mut self.w, field.documentation.as_ref());

        match shape {
            FieldShape::Single(_) if value.is_scalar() => {
                if is_struct {
                    self.w.line(&format!(
                        "val {name} : {ty} get() = {read}(bb_pos + {offset}){cast}"
                    ));
                } else {
                    let mark = if is_optional_scalar(field) { "?" } else { "" };
                    let default = self.getter_default(field, value);
                    self.getter(
                        &name,
                        &format!("{ty}{mark}"),
                        &[
                            format!("val o = __offset({offset})"),
                            format!("return if(o != 0) {read}(o + bb_pos){cast} else {default}"),
                        ],
                    );
                }
            }
            FieldShape::Single(_) if value.is_object() => {
                self.w.line(&format!(
                    "val {name} : {ty}{nullable} get() = {name}({ty}())"
                ));
                if is_struct {
                    self.w.line(&format!(
                        "fun {name}(obj: {ty}) : {ty}{nullable} = obj.__assign(bb_pos + \
                         {offset}, bb)"
                    ));
                } else {
                    let position = indirect("o + bb_pos", value);
                    self.open(&format!("fun {name}(obj: {ty}) : {ty}{nullable}"));
                    self.offset_choice(
                        offset,
                        &[&format!("obj.__assign({position}, bb)")],
                        &absent,
                    );
                    self.close();
                }
            }
            FieldShape::Single(_) if value.is_string() => {
                self.w.line(&format!("val {name} : String{nullable}"));
                self.w.indent();
                self.open("get()");
                self.offset_choice(offset, &["__string(o + bb_pos)"], &absent);
                self.close();
                self.w.dedent();
            }
            FieldShape::Single(_) => {
                self.open(&format!("fun {name}(obj: Table) : Table{nullable}"));
                self.w.line(&format!(
                    "val o = __offset({offset}); return if (o != 0) __union(obj, o + bb_pos) \
                     else {absent}"
                ));
                self.close();
            }
            FieldShape::Vector(_) => self.vector_accessors(field, value, offset)?,
            FieldShape::Array(..) => {
                let size = value.inline_size(self.schema)?;
                let position = format!("bb_pos + {offset} + j * {size}");
                if value.is_struct() {
                    self.w
                        .line(&format!("fun {name}(j: Int) : {ty} = {name}({ty}(), j)"));
                    self.w.line(&format!(
                        "fun {name}(obj: {ty}, j: Int) : {ty} = obj.__assign({position}, bb)"
                    ));
                } else {
                    self.w.line(&format!(
                        "fun {name}(j: Int) : {ty} = {read}({position}){cast}"
                    ));
                }
            }
        }

        let bytes_size = match shape {
            FieldShape::Vector(_) if value.is_scalar() => Some(value.inline_size(self.schema)?),
            FieldShape::Single(_) if value.is_string() => Some(1),
            _ => None,
        };
        if let Some(size) = bytes_size {
            self.w.line(&format!(
                "val {name}AsByteBuffer : ByteBuffer{nullable} get() = \
                 __vector_as_bytebuffer({offset}, {size})"
            ));
            self.w.line(&format!(
                "fun {name}InByteBuffer(_bb: ByteBuffer) : ByteBuffer{nullable} = \
                 __vector_in_bytebuffer(_bb, {offset}, {size})"
            ));
        }
        if let Some(nested) = nested_table(self.schema, self.obj, field)? {
            let method = format!("{name}As{}", nested.name);
            let nested = self.reference(nested);
            self.w.line(&format!(
                "val {method} : {nested}? get() = {method}({nested}())"
            ));
            self.open(&format!("fun {method}(obj: {nested}) : {nested}?"));
            self.offset_choice(
                offset,
                &["obj.__assign(__indirect(__vector(o)), bb)"],
                "null",
            );
            self.close();
        }
        if self.gen_mutable && value.is_scalar() {
            self.mutator(field, shape, offset)?;
        }
        Ok(())
    }

    fn vector_accessors(
        &mut self,
        field: &ResolvedField,
        value: ValueType,
        offset: usize,
    ) -> Result<(), CodeGenError> {
        let name = NAMER.field(field);
        let ty = self.value_type(value)?;
        let required = is_required(field);
        let nullable = if value.is_scalar() || required {
            ""
        } else {
            "?"
        };
        let element = format!("__vector(o) + j * {}", value.inline_size(self.schema)?);
        let absent = if required {
            format!(
                "throw IndexOutOfBoundsException(\"Index out of range: $j, vector {name} is \
                 empty\")"
            )
        } else {
            absent_element(value).to_string()
        };
        let (parameters, found) = if value.is_object() {
            self.w.line(&format!(
                "fun {name}(j: Int) : {ty}{nullable} = {name}({ty}(), j)"
            ));
            (
                format!("obj: {ty}, j: Int"),
                format!("obj.__assign({}, bb)", indirect(&element, value)),
            )
        } else if value.is_union() {
            (
                "obj: Table, j: Int".to_string(),
                format!("__union(obj, {element})"),
            )
        } else {
            (
                "j: Int".to_string(),
                format!(
                    "{}({element}){}",
                    read_function(value, "bb"),
                    to_unsigned(value.base)
                ),
            )
        };
        self.open(&format!("fun {name}({parameters}) : {ty}{nullable}"));
        self.offset_choice(offset, &[&found], &absent);
        self.close();
        self.getter(
            &format!("{name}Length"),
            "Int",
            &[format!(
                "val o = __offset({offset}); return if (o != 0) __vector_len(o) else 0"
            )],
        );
        if value.is_table() {
            if let Some(key) = key_field(value.object(self.schema)?) {
                let key = self.value_type(FieldShape::of(key)?.value())?;
                let method = NAMER.lower_camel(&format!("{}_ByKey", field.name));
                for (parameters, obj) in [
                    (format!("key: {key}"), "null"),
                    (format!("obj: {ty}, key: {key}"), "obj"),
                ] {
                    self.open(&format!("fun {method}({parameters}) : {ty}?"));
                    self.offset_choice(
                        offset,
                        &[&format!(
                            "{ty}.__lookup_by_key({obj}, __vector(o), key, bb)"
                        )],
                        "null",
                    );
                    self.close();
                }
            }
        }
        Ok(())
    }

    fn mutator(
        &mut self,
        field: &ResolvedField,
        shape: FieldShape,
        offset: usize,
    ) -> Result<(), CodeGenError> {
        let value = shape.value();
        let name = NAMER.field(field);
        let ty = scalar_type(value.base);
        let method = method_name("mutate", field);
        let size = value.inline_size(self.schema)?;
        let stored = if value.is_bool() {
            format!("(if({name}) 1 else 0).toByte()")
        } else {
            format!("{name}{}", to_signed(value.base))
        };
        let put = format!("bb.put{}", buffer_suffix(value.base));
        let (index, target) = match shape {
            FieldShape::Single(_) if self.obj.is_struct => ("", format!("bb_pos + {offset}")),
            FieldShape::Single(_) => ("", "o + bb_pos".to_string()),
            FieldShape::Vector(_) => ("j: Int, ", format!("__vector(o) + j * {size}")),
            FieldShape::Array(..) => ("j: Int, ", format!("bb_pos + {offset} + j * {size}")),
        };
        let write = format!("{put}({target}, {stored})");
        if self.obj.is_struct {
            self.w.line(&format!(
                "fun {method}({index}{name}: {ty}) : ByteBuffer = {write}"
            ));
        } else {
            self.open(&format!("fun {method}({index}{name}: {ty}) : Boolean"));
            self.offset_choice(offset, &[&write, "true"], "false");
            self.close();
        }
        Ok(())
    }

    // -- Builders ----------------------------------------------------------

    fn struct_constructor(&mut self) -> Result<(), CodeGenError> {
        let mut arguments = String::new();
        self.struct_arguments(self.obj, "", 0, &mut arguments)?;
        // Arrays of unsigned types are still experimental in Kotlin.
        if arguments.contains("UByteArray")
            || arguments.contains("UShortArray")
            || arguments.contains("UIntArray")
            || arguments.contains("ULongArray")
        {
            self.w.line("@kotlin.ExperimentalUnsignedTypes");
        }
        self.open(&format!(
            "fun create{}({BUILDER}{arguments}) : Int",
            self.obj.name
        ));
        self.struct_body(self.obj, "", 0)?;
        self.w.line("return builder.offset()");
        self.close();
        Ok(())
    }

    /// Parameters for all scalars of a struct, including nested structs.
    /// `depth` counts the enclosing arrays.
    fn struct_arguments(
        &self,
        obj: &ResolvedObject,
        prefix: &str,
        depth: usize,
        out: &mut String,
    ) -> Result<(), CodeGenError> {
        for field in wire_fields(obj)? {
            let shape = FieldShape::of(field)?;
            let depth = depth + usize::from(matches!(shape, FieldShape::Array(..)));
            let value = shape.value();
            let name = format!("{prefix}{}", NAMER.field(field));
            if value.is_struct() {
                let object = value.object(self.schema)?;
                self.struct_arguments(object, &format!("{name}_"), depth, out)?;
                continue;
            }
            let ty = scalar_type(value.base);
            let ty = match depth {
                0 => ty.to_string(),
                _ => (1..depth).fold(format!("{ty}Array"), |inner, _| format!("Array<{inner}>")),
            };
            out.push_str(&format!(", {name}: {ty}"));
        }
        Ok(())
    }

    /// Writes the struct back to front, with explicit padding.
    fn struct_body(
        &mut self,
        obj: &ResolvedObject,
        prefix: &str,
        depth: usize,
    ) -> Result<(), CodeGenError> {
        self.w.line(&format!(
            "builder.prep({}, {})",
            obj_min_align(obj)?,
            obj_byte_size(obj)?
        ));
        for field in wire_fields(obj)?.into_iter().rev() {
            let padding = field.padding.unwrap_or(0);
            if padding > 0 {
                self.w.line(&format!("builder.pad({padding})"));
            }
            let shape = FieldShape::of(field)?;
            let value = shape.value();
            let name = format!("{prefix}{}", NAMER.field(field));
            let mut depth = depth;
            if let FieldShape::Array(_, length) = shape {
                self.open(&format!("for (_idx{depth} in {length} - 1 downTo 0)"));
                depth += 1;
            }
            if value.is_struct() {
                self.struct_body(value.object(self.schema)?, &format!("{name}_"), depth)?;
            } else {
                let index: String = (0..depth).map(|i| format!("[_idx{i}]")).collect();
                self.w.line(&format!(
                    "builder.put{}({name}{index}{})",
                    signed_type(value.base),
                    to_signed(value.base)
                ));
            }
            if matches!(shape, FieldShape::Array(..)) {
                self.close();
            }
        }
        Ok(())
    }

    /// `createX`, for tables without inline structs.
    fn table_constructor(&mut self, fields: &[&ResolvedField]) -> Result<(), CodeGenError> {
        let mut parameters = String::new();
        let mut calls = Vec::new();
        for field in fields.iter().filter(|f| !f.is_deprecated) {
            let shape = FieldShape::of(field)?;
            if shape.is_struct() {
                return Ok(());
            }
            let name = NAMER.field(field);
            let add = method_name("add", field);
            let call = if is_optional_scalar(field) {
                format!("{name}?.run {{ {add}(builder, {name}) }}")
            } else if shape.is_scalar() {
                format!("{add}(builder, {name})")
            } else {
                format!("{add}(builder, {name}Offset)")
            };
            calls.push((shape.sort_size(), call));
            let ty = argument_type(shape);
            parameters.push_str(&if is_optional_scalar(field) {
                format!(", {name}: {ty}?")
            } else if shape.is_scalar() {
                format!(", {name}: {ty}")
            } else {
                format!(", {name}Offset: {ty}")
            });
        }
        // A JVM method takes at most 255 argument slots and Long takes two.
        if calls.is_empty() || calls.len() >= 127 {
            return Ok(());
        }
        // Largest fields first, to avoid padding.
        calls.reverse();
        if !has_attribute(self.obj.attributes.as_ref(), "original_order") {
            calls.sort_by_key(|(size, _)| std::cmp::Reverse(*size));
        }
        let name = self.obj.name.clone();
        self.open(&format!("fun create{name}({BUILDER}{parameters}) : Int"));
        self.w
            .line(&format!("builder.startTable({})", fields.len()));
        for (_, call) in &calls {
            self.w.line(call);
        }
        self.w.line(&format!("return end{name}(builder)"));
        self.close();
        Ok(())
    }

    fn table_builder(&mut self, fields: &[&ResolvedField]) -> Result<(), CodeGenError> {
        let name = self.obj.name.clone();
        self.w.line(&format!(
            "fun start{name}({BUILDER}) = builder.startTable({})",
            fields.len()
        ));
        for (slot, field) in fields.iter().enumerate() {
            if field.is_deprecated {
                continue;
            }
            let shape = FieldShape::of(field)?;
            let argument = NAMER.field(field);
            let (add, cast, default) = match shape {
                FieldShape::Single(v) if v.is_scalar() => (
                    signed_type(v.base),
                    to_signed(v.base),
                    self.builder_default(field, v),
                ),
                FieldShape::Single(v) if v.is_struct() => ("Struct", "", "0".into()),
                _ => ("Offset", "", "0".into()),
            };
            let signature = format!(
                "fun {}({BUILDER}, {argument}: {})",
                method_name("add", field),
                argument_type(shape)
            );
            // Keys and optional scalars are written even when they equal the
            // builder's default, because absence means something else.
            if is_key(field) || is_optional_scalar(field) {
                self.open(&format!("{signature} "));
                self.w.line(&format!("builder.add{add}({argument}{cast})"));
                self.w.line(&format!("builder.slot({slot})"));
                self.close();
            } else {
                self.w.line(&format!(
                    "{signature} = builder.add{add}({slot}, {argument}{cast}, {default})"
                ));
            }
            if let FieldShape::Vector(value) = shape {
                self.vector_builder(field, value)?;
            }
        }
        self.open(&format!("fun end{name}({BUILDER}) : Int"));
        self.w.line("val o = builder.endTable()");
        self.w.indent();
        for field in fields {
            if !field.is_deprecated && is_required(field) {
                self.w
                    .line(&format!("builder.required(o, {})", vtable_offset(field)?));
            }
        }
        self.w.dedent();
        self.w.line("return o");
        self.close();
        if self.is_root {
            let ident = match &self.schema.file_ident {
                Some(ident) => format!(", {}", string_literal(ident)),
                None => String::new(),
            };
            let finish = upper_camel(&NAMER.escape(&self.obj.name));
            self.w.line(&format!(
                "fun finish{finish}Buffer({BUILDER}, offset: Int) = builder.finish(offset{ident})"
            ));
            self.w.line(&format!(
                "fun finishSizePrefixed{name}Buffer({BUILDER}, offset: Int) = \
                 builder.finishSizePrefixed(offset{ident})"
            ));
        }
        Ok(())
    }

    fn vector_builder(
        &mut self,
        field: &ResolvedField,
        value: ValueType,
    ) -> Result<(), CodeGenError> {
        let size = value.inline_size(self.schema)?;
        let align = value.inline_align(self.schema)?;
        if !value.is_struct() {
            let (ty, add, cast) = if value.is_scalar() {
                (
                    scalar_type(value.base),
                    signed_type(value.base),
                    to_signed(value.base),
                )
            } else {
                ("Int", "Offset", "")
            };
            if !cast.is_empty() {
                self.w.line("@kotlin.ExperimentalUnsignedTypes");
            }
            self.open(&format!(
                "fun {}({BUILDER}, data: {ty}Array) : Int",
                NAMER.lower_camel(&format!("create_{}_vector", field.name))
            ));
            self.w
                .line(&format!("builder.startVector({size}, data.size, {align})"));
            self.open("for (i in data.size - 1 downTo 0)");
            self.w.line(&format!("builder.add{add}(data[i]{cast})"));
            self.close();
            self.w.line("return builder.endVector()");
            self.close();
        }
        self.w.line(&format!(
            "fun {}({BUILDER}, numElems: Int) = builder.startVector({size}, numElems, {align})",
            NAMER.lower_camel(&format!("start_{}_Vector", field.name))
        ));
        Ok(())
    }

    // -- Keys --------------------------------------------------------------

    /// Ordering for `createSortedVectorOfTables`.
    ///
    /// Strings are compared as unsigned UTF-8 bytes, like every other
    /// FlatBuffers writer; the runtime's `compareStrings` is signed.
    fn keys_compare(&mut self, key: &ResolvedField) -> Result<(), CodeGenError> {
        let value = FieldShape::of(key)?.value();
        let offset = vtable_offset(key)?;
        self.open("override fun keysCompare(o1: Int, o2: Int, _bb: ByteBuffer) : Int");
        if value.is_string() {
            for i in [1, 2] {
                self.w
                    .line(&format!("var key_{i} = __offset({offset}, o{i}, _bb)"));
                self.w.line(&format!("key_{i} += _bb.getInt(key_{i})"));
            }
            self.w.line(
                "return __compare_keys(_bb, key_1 + 4, _bb.getInt(key_1), _bb, key_2 + 4, \
                 _bb.getInt(key_2))",
            );
        } else {
            let read = read_function(value, "_bb");
            let cast = to_unsigned(value.base);
            for i in [1, 2] {
                self.w.line(&format!(
                    "val val_{i} = {read}(__offset({offset}, o{i}, _bb)){cast}"
                ));
            }
            self.w.line("return val_1.compareTo(val_2)");
        }
        self.close();
        Ok(())
    }

    fn lookup_by_key(&mut self, key: &ResolvedField) -> Result<(), CodeGenError> {
        let class = self.class.clone();
        let value = FieldShape::of(key)?.value();
        let ty = self.value_type(value)?;
        self.open(&format!(
            "fun __lookup_by_key(obj: {class}?, vectorLocation: Int, key: {ty}, bb: ByteBuffer) \
             : {class}?"
        ));
        if value.is_string() {
            self.w.line(
                "val byteKey = \
                 ByteBuffer.wrap(key.toByteArray(java.nio.charset.StandardCharsets.UTF_8))",
            );
        } else {
            self.w.line(&format!("val entry = {class}()"));
        }
        self.w.line("var span = bb.getInt(vectorLocation - 4)");
        self.w.line("var start = 0");
        self.open("while (span != 0)");
        self.w.line("var middle = span / 2");
        self.w
            .line("val tableOffset = __indirect(vectorLocation + 4 * (start + middle), bb)");
        if value.is_string() {
            self.w.line(&format!(
                "var keyStart = __offset({}, bb.capacity() - tableOffset, bb)",
                vtable_offset(key)?
            ));
            self.w.line("keyStart += bb.getInt(keyStart)");
            self.w.line(
                "val comp = __compare_keys(bb, keyStart + 4, bb.getInt(keyStart), byteKey, 0, \
                 byteKey.capacity())",
            );
        } else {
            // The accessor also handles keys that a writer omitted as default.
            self.w.line(&format!(
                "val value = entry.__assign(tableOffset, bb).{}",
                NAMER.field(key)
            ));
            self.w.line("val comp = value.compareTo(key)");
        }
        self.open("when");
        self.w.line("comp > 0 -> span = middle");
        self.open("comp < 0 ->");
        self.w.line("middle++");
        self.w.line("start += middle");
        self.w.line("span -= middle");
        self.close();
        self.open("else ->");
        self.w.line(&format!(
            "return (obj ?: {class}()).__assign(tableOffset, bb)"
        ));
        self.close();
        self.close();
        self.close();
        self.w.line("return null");
        self.close();

        if value.is_string() {
            self.open(
                "private fun __compare_keys(a: ByteBuffer, aStart: Int, aLength: Int, b: \
                 ByteBuffer, bStart: Int, bLength: Int) : Int",
            );
            self.open("for (i in 0 until minOf(aLength, bLength))");
            self.w.line(
                "val comp = a.get(aStart + i).toUByte().compareTo(b.get(bStart + i).toUByte())",
            );
            self.w.line("if (comp != 0) return comp");
            self.close();
            self.w.line("return aLength - bLength");
            self.close();
        }
        Ok(())
    }
}

/// Upstream `LegacyKotlinMethod`: `add` + `foo_bar` = `addFooBar`.
fn method_name(prefix: &str, field: &ResolvedField) -> String {
    format!("{prefix}{}", upper_camel(&NAMER.escape(&field.name)))
}

fn object_path(obj: &ResolvedObject) -> Vec<String> {
    let mut path = namespace_path(obj.namespace.as_ref());
    path.push(NAMER.escape(&obj.name));
    path
}

fn indirect(position: &str, value: ValueType) -> String {
    if value.is_table() {
        format!("__indirect({position})")
    } else {
        position.to_string()
    }
}

fn argument_type(shape: FieldShape) -> &'static str {
    match shape {
        FieldShape::Single(v) if v.is_scalar() => scalar_type(v.base),
        _ => "Int",
    }
}

fn scalar_type(base: BaseType) -> &'static str {
    match base {
        BaseType::BASE_TYPE_BOOL => "Boolean",
        BaseType::BASE_TYPE_NONE | BaseType::BASE_TYPE_U_TYPE | BaseType::BASE_TYPE_U_BYTE => {
            "UByte"
        }
        BaseType::BASE_TYPE_BYTE => "Byte",
        BaseType::BASE_TYPE_SHORT => "Short",
        BaseType::BASE_TYPE_U_SHORT => "UShort",
        BaseType::BASE_TYPE_U_INT => "UInt",
        BaseType::BASE_TYPE_LONG => "Long",
        BaseType::BASE_TYPE_U_LONG => "ULong",
        BaseType::BASE_TYPE_FLOAT => "Float",
        BaseType::BASE_TYPE_DOUBLE => "Double",
        BaseType::BASE_TYPE_INT
        | BaseType::BASE_TYPE_STRING
        | BaseType::BASE_TYPE_VECTOR
        | BaseType::BASE_TYPE_TABLE
        | BaseType::BASE_TYPE_UNION
        | BaseType::BASE_TYPE_ARRAY
        | BaseType::BASE_TYPE_VECTOR64
        | BaseType::BASE_TYPE_STRUCT => "Int",
    }
}

/// Type of the runtime's builder methods, which are all signed.
fn signed_type(base: BaseType) -> &'static str {
    match scalar_type(base) {
        "UByte" => "Byte",
        "UShort" => "Short",
        "UInt" => "Int",
        "ULong" => "Long",
        ty => ty,
    }
}

fn to_unsigned(base: BaseType) -> &'static str {
    match scalar_type(base) {
        "UByte" => ".toUByte()",
        "UShort" => ".toUShort()",
        "UInt" => ".toUInt()",
        "ULong" => ".toULong()",
        _ => "",
    }
}

fn to_signed(base: BaseType) -> &'static str {
    match scalar_type(base) {
        "UByte" => ".toByte()",
        "UShort" => ".toShort()",
        "UInt" => ".toInt()",
        "ULong" => ".toLong()",
        _ => "",
    }
}

/// Suffix of `ByteBuffer.get*` and `put*`; bytes and booleans have none.
fn buffer_suffix(base: BaseType) -> &'static str {
    match signed_type(base) {
        "Boolean" | "Byte" => "",
        ty => ty,
    }
}

fn read_function(value: ValueType, buffer: &str) -> String {
    if value.is_string() {
        return "__string".into();
    }
    let prefix = if value.is_bool() {
        "0.toByte() != "
    } else {
        ""
    };
    format!("{prefix}{buffer}.get{}", buffer_suffix(value.base))
}

/// Element returned when an optional vector is absent.
fn absent_element(value: ValueType) -> &'static str {
    if !value.is_scalar() {
        return "null";
    }
    match scalar_type(value.base) {
        "Boolean" => "false",
        "Float" => "0.0f",
        "Double" => "0.0",
        "ULong" => "0uL",
        "UByte" | "UShort" | "UInt" => "0u",
        _ => "0",
    }
}

fn integer_literal(value: i64, base: BaseType) -> String {
    let text = integer_text(value, base);
    match scalar_type(base) {
        // The literal without its sign is out of range.
        "Long" if value == i64::MIN => "Long.MIN_VALUE".into(),
        "Long" => format!("{text}L"),
        "ULong" => format!("{text}UL"),
        "UByte" | "UShort" | "UInt" => format!("{text}u"),
        _ => text,
    }
}

fn real_literal(value: f64, class: &str, suffix: &str) -> String {
    if value.is_nan() {
        format!("{class}.NaN")
    } else if value.is_infinite() {
        let sign = if value > 0.0 { "POSITIVE" } else { "NEGATIVE" };
        format!("{class}.{sign}_INFINITY")
    } else {
        format!("{}{suffix}", real_text(value))
    }
}

fn string_literal(text: &str) -> String {
    let text = text
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('$', "\\$");
    format!("\"{text}\"")
}
