//! Java code generator for the official `com.google.flatbuffers` runtime.
//!
//! The generated API matches upstream `flatc --java`. Function bodies differ
//! from upstream only where upstream output is wrong; see
//! `docs/swift-java-kotlin.md`.

use flatc_rs_schema::resolved::{ResolvedEnum, ResolvedField, ResolvedObject, ResolvedSchema};
use flatc_rs_schema::{BaseType, Documentation, Namespace};

use crate::idl_model::{
    self, default_integer, default_real, enum_distance, enum_members, has_attribute,
    has_name_table, integer_text, is_key, is_optional_scalar, is_required, key_field, nested_table,
    real_text, vtable_offset, wire_fields, Capabilities, EscapeOrder, FieldShape, Namer, ValueType,
};
use crate::{
    field_offset, obj_byte_size, obj_min_align, should_generate, CodeGenError, CodeWriter,
    GeneratedFile, JavaCodeGenOptions,
};

const NAMER: Namer = Namer {
    order: EscapeOrder::AfterCase,
    keywords: &[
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
    ],
};

const CAPABILITIES: Capabilities = Capabilities {
    language: "Java",
    string_and_vector_defaults: false,
    reserved_types: &[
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
    ],
    global_types_from_namespaces: false,
};

const TABLE: &str = "com.google.flatbuffers.Table";
const BUILDER: &str = "FlatBufferBuilder builder";

const IMPORTS: &[&str] = &[
    "com.google.flatbuffers.BaseVector",
    "com.google.flatbuffers.BooleanVector",
    "com.google.flatbuffers.ByteVector",
    "com.google.flatbuffers.Constants",
    "com.google.flatbuffers.DoubleVector",
    "com.google.flatbuffers.FlatBufferBuilder",
    "com.google.flatbuffers.FloatVector",
    "com.google.flatbuffers.IntVector",
    "com.google.flatbuffers.LongVector",
    "com.google.flatbuffers.ShortVector",
    "com.google.flatbuffers.StringVector",
    "com.google.flatbuffers.Struct",
    "com.google.flatbuffers.UnionVector",
    "java.nio.ByteBuffer",
    "java.nio.ByteOrder",
];

pub(crate) fn generate(
    schema: &ResolvedSchema,
    opts: &JavaCodeGenOptions,
) -> Result<Vec<GeneratedFile>, CodeGenError> {
    idl_model::check_supported(schema, &opts.gen_only_files, &NAMER, &CAPABILITIES)?;
    let mut files = Vec::new();
    for enum_def in &schema.enums {
        if should_generate(enum_def.declaration_file.as_deref(), &opts.gen_only_files) {
            let mut w = file_header(enum_def.namespace.as_ref(), false);
            enum_class(&mut w, enum_def)?;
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

fn file(name: &str, namespace: Option<&Namespace>, w: CodeWriter) -> GeneratedFile {
    let mut path = namespace_path(namespace);
    path.push(NAMER.escape(name));
    GeneratedFile {
        path: format!("{}.java", path.join("/")),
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
    let mut w = CodeWriter::new();
    w.line("// automatically generated by flatc-rs, do not modify");
    w.blank();
    let package = namespace_path(namespace).join(".");
    if !package.is_empty() {
        w.line(&format!("package {package};"));
        w.blank();
    }
    if imports {
        for import in IMPORTS {
            w.line(&format!("import {import};"));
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
        let line = line.replace("*/", "*&#47;");
        w.line(format!(" * {line}").trim_end());
    }
    w.line(" */");
}

fn enum_class(w: &mut CodeWriter, enum_def: &ResolvedEnum) -> Result<(), CodeGenError> {
    let class = NAMER.escape(&enum_def.name);
    let base = enum_def.underlying_type.base_type;
    let ty = wide_type(base);
    let members = enum_members(enum_def);
    doc(w, enum_def.documentation.as_ref());
    w.line("@SuppressWarnings(\"unused\")");
    let access = access(has_attribute(enum_def.attributes.as_ref(), "private"));
    w.line(&format!("{access}final class {class} {{"));
    w.indent();
    w.line(&format!("private {class}() {{ }}"));
    for member in &members {
        doc(w, member.def.documentation.as_ref());
        // Java has no unsigned long: such values keep their bits.
        let suffix = if ty == "long" { "L" } else { "" };
        w.line(&format!(
            "public static final {ty} {} = {}{suffix};",
            NAMER.escape(&member.name),
            member.value
        ));
    }
    if has_name_table(&members) && ty != "long" {
        let mut names = String::new();
        let mut previous = &members[0];
        for member in &members {
            for _ in 1..enum_distance(previous.value, member.value) {
                names.push_str("\"\", ");
            }
            names.push_str(&format!("\"{}\", ", NAMER.escape(&member.name)));
            previous = member;
        }
        w.blank();
        w.line(&format!(
            "public static final String[] names = {{ {names}}};"
        ));
        w.blank();
        let first = if members[0].value != 0 {
            format!(" - {}", NAMER.escape(&members[0].name))
        } else {
            String::new()
        };
        w.line(&format!(
            "public static String name(int e) {{ return names[e{first}]; }}"
        ));
    }
    w.dedent();
    w.line("}");
    Ok(())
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
    // -- Types -------------------------------------------------------------

    /// Type of the value as stored: unsigned scalars have their signed type.
    fn raw_type(&self, value: ValueType) -> Result<String, CodeGenError> {
        if value.is_scalar() {
            Ok(scalar_type(value.base).into())
        } else if value.is_string() {
            Ok("String".into())
        } else if value.is_object() {
            Ok(object_name(value.object(self.schema)?))
        } else {
            Ok(TABLE.into())
        }
    }

    /// Type the accessors use: wide enough for unsigned scalars.
    fn api_type(&self, value: ValueType) -> Result<String, CodeGenError> {
        if value.is_scalar() {
            Ok(wide_type(value.base).into())
        } else {
            self.raw_type(value)
        }
    }

    fn scalar_default(&self, field: &ResolvedField, value: ValueType) -> String {
        let integer = if is_optional_scalar(field) {
            0
        } else {
            default_integer(field)
        };
        if value.is_bool() {
            return (integer != 0).to_string();
        }
        if value.is_float() {
            let is_float = value.base == BaseType::BASE_TYPE_FLOAT;
            if is_optional_scalar(field) {
                return if is_float { "0f" } else { "0.0" }.into();
            }
            let real = default_real(field);
            let class = if is_float { "Float" } else { "Double" };
            return if real.is_nan() {
                format!("{class}.NaN")
            } else if real.is_infinite() {
                let sign = if real > 0.0 { "POSITIVE" } else { "NEGATIVE" };
                format!("{class}.{sign}_INFINITY")
            } else {
                format!("{}{}", real_text(real), if is_float { "f" } else { "" })
            };
        }
        match value.base {
            BaseType::BASE_TYPE_U_LONG | BaseType::BASE_TYPE_LONG | BaseType::BASE_TYPE_U_INT => {
                format!("{integer}L")
            }
            base => integer_text(integer, base),
        }
    }

    // -- Class -------------------------------------------------------------

    fn object_class(&mut self) -> Result<(), CodeGenError> {
        let obj = self.obj;
        let class = self.class.clone();
        doc(&mut self.w, obj.documentation.as_ref());
        self.w.line("@SuppressWarnings(\"unused\")");
        let access = access(has_attribute(obj.attributes.as_ref(), "private"));
        let superclass = if obj.is_struct { "Struct" } else { TABLE };
        self.w.line(&format!(
            "{access}final class {class} extends {superclass} {{"
        ));
        self.w.indent();
        if !obj.is_struct {
            self.root_accessors();
        }
        self.w
            .line("public void __init(int _i, ByteBuffer _bb) { __reset(_i, _bb); }");
        self.w.line(&format!(
            "public {class} __assign(int _i, ByteBuffer _bb) {{ __init(_i, _bb); return this; }}"
        ));
        self.w.blank();

        let fields = wire_fields(obj)?;
        for field in fields.iter().filter(|f| !f.is_deprecated) {
            self.field_accessors(field)?;
        }
        self.w.blank();
        if obj.is_struct {
            self.struct_constructor()?;
        } else {
            self.table_constructor(&fields)?;
            self.table_builder(&fields)?;
            if let Some(key) = key_field(obj) {
                self.key_functions(key)?;
            }
        }
        self.vector_class()?;
        self.w.dedent();
        self.w.line("}");
        Ok(())
    }

    fn root_accessors(&mut self) {
        let class = &self.class;
        let method = format!("getRootAs{}", self.obj.name);
        self.w
            .line("public static void ValidateVersion() { Constants.FLATBUFFERS_25_12_19(); }");
        self.w.line(&format!(
            "public static {class} {method}(ByteBuffer _bb) {{ return {method}(_bb, new \
             {class}()); }}"
        ));
        self.w.line(&format!(
            "public static {class} {method}(ByteBuffer _bb, {class} obj) {{ \
             _bb.order(ByteOrder.LITTLE_ENDIAN); return \
             (obj.__assign(_bb.getInt(_bb.position()) + _bb.position(), _bb)); }}"
        ));
        if let (true, Some(ident)) = (self.is_root, &self.schema.file_ident) {
            self.w.line(&format!(
                "public static boolean {}BufferHasIdentifier(ByteBuffer _bb) {{ return \
                 __has_identifier(_bb, {}); }}",
                self.obj.name,
                string_literal(ident)
            ));
        }
    }

    // -- Accessors ---------------------------------------------------------

    fn field_accessors(&mut self, field: &ResolvedField) -> Result<(), CodeGenError> {
        let shape = FieldShape::of(field)?;
        let value = shape.value();
        let name = NAMER.field(field);
        let raw = self.raw_type(value)?;
        let ty = self.api_type(value)?;
        let mask = unsigned_mask(value.base);
        let read = read_function(value);
        let is_struct = self.obj.is_struct;
        let offset = if is_struct {
            field_offset(field)?
        } else {
            vtable_offset(field)?
        };
        // Tables look the field up in the vtable; structs have fixed offsets.
        let (prefix, position) = if is_struct {
            ("return ".to_string(), format!("bb_pos + {offset}"))
        } else {
            (
                format!("int o = __offset({offset}); return o != 0 ? "),
                "o + bb_pos".to_string(),
            )
        };
        let or = |absent: &str| {
            if is_struct {
                String::new()
            } else {
                format!(" : {absent}")
            }
        };
        doc(&mut self.w, field.documentation.as_ref());

        match shape {
            FieldShape::Single(_) if value.is_scalar() => {
                if is_optional_scalar(field) {
                    self.w.line(&format!(
                        "public boolean {}() {{ return 0 != __offset({offset}); }}",
                        NAMER.prefixed("has", &field.name)
                    ));
                }
                let absent = or(&self.scalar_default(field, value));
                self.w.line(&format!(
                    "public {ty} {name}() {{ {prefix}{read}({position}){mask}{absent}; }}"
                ));
            }
            FieldShape::Single(_) if value.is_object() => {
                let target = if value.is_struct() {
                    position.clone()
                } else {
                    format!("__indirect({position})")
                };
                self.w.line(&format!(
                    "public {ty} {name}() {{ return {name}(new {raw}()); }}"
                ));
                self.w.line(&format!(
                    "public {ty} {name}({raw} obj) {{ {prefix}obj.__assign({target}, bb){}; }}",
                    or("null")
                ));
            }
            FieldShape::Single(_) if value.is_string() => self.w.line(&format!(
                "public String {name}() {{ {prefix}__string({position}){}; }}",
                or("null")
            )),
            FieldShape::Single(_) => self.w.line(&format!(
                "public {ty} {name}({raw} obj) {{ {prefix}__union(obj, {position}){}; }}",
                or("null")
            )),
            FieldShape::Vector(_) | FieldShape::Array(..) => {
                let start = match shape {
                    FieldShape::Array(..) => position.clone(),
                    FieldShape::Vector(_) | FieldShape::Single(_) => "__vector(o)".to_string(),
                };
                let element = format!("{start} + j * {}", value.inline_size(self.schema)?);
                if value.is_object() {
                    let target = if value.is_struct() {
                        element
                    } else {
                        format!("__indirect({element})")
                    };
                    self.w.line(&format!(
                        "public {ty} {name}(int j) {{ return {name}(new {raw}(), j); }}"
                    ));
                    self.w.line(&format!(
                        "public {ty} {name}({raw} obj, int j) {{ {prefix}obj.__assign({target}, \
                         bb){}; }}",
                        or("null")
                    ));
                } else if value.is_union() {
                    self.w.line(&format!(
                        "public {ty} {name}({raw} obj, int j) {{ {prefix}__union(obj, \
                         {element}){}; }}",
                        or("null")
                    ));
                } else {
                    let absent = if value.is_bool() {
                        "false"
                    } else if value.is_scalar() {
                        "0"
                    } else {
                        "null"
                    };
                    self.w.line(&format!(
                        "public {ty} {name}(int j) {{ {prefix}{read}({element}){mask}{}; }}",
                        or(absent)
                    ));
                }
            }
        }

        if matches!(shape, FieldShape::Vector(_)) {
            self.vector_accessors(&name, value, &raw, &prefix, field)?;
        }
        let bytes_size = match shape {
            FieldShape::Vector(_) if value.is_scalar() => Some(value.inline_size(self.schema)?),
            FieldShape::Single(_) if value.is_string() => Some(1),
            _ => None,
        };
        if let Some(size) = bytes_size {
            self.w.line(&format!(
                "public ByteBuffer {name}AsByteBuffer() {{ return \
                 __vector_as_bytebuffer({offset}, {size}); }}"
            ));
            self.w.line(&format!(
                "public ByteBuffer {name}InByteBuffer(ByteBuffer _bb) {{ return \
                 __vector_in_bytebuffer(_bb, {offset}, {size}); }}"
            ));
        }
        if let Some(nested) = nested_table(self.schema, self.obj, field)? {
            let method = format!("{name}As{}", nested.name);
            let nested = object_name(nested);
            self.w.line(&format!(
                "public {nested} {method}() {{ return {method}(new {nested}()); }}"
            ));
            self.w.line(&format!(
                "public {nested} {method}({nested} obj) {{ \
                 {prefix}obj.__assign(__indirect(__vector(o)), bb) : null; }}"
            ));
        }
        // Changing only the discriminator would corrupt a union.
        let is_discriminator = value.enum_def(self.schema).is_some_and(|e| e.is_union);
        if self.gen_mutable && value.is_scalar() && !is_discriminator {
            self.mutator(field, shape, &position, offset)?;
        }
        Ok(())
    }

    /// Length, by-key and `Vector` object accessors.
    fn vector_accessors(
        &mut self,
        name: &str,
        value: ValueType,
        raw: &str,
        prefix: &str,
        field: &ResolvedField,
    ) -> Result<(), CodeGenError> {
        self.w.line(&format!(
            "public int {name}Length() {{ {prefix}__vector_len(o) : 0; }}"
        ));
        if value.is_table() {
            if let Some(key) = key_field(value.object(self.schema)?) {
                let key = self.api_type(FieldShape::of(key)?.value())?;
                self.w.line(&format!(
                    "public {raw} {name}ByKey({key} key) {{ {prefix}{raw}.__lookup_by_key(null, \
                     __vector(o), key, bb) : null; }}"
                ));
                self.w.line(&format!(
                    "public {raw} {name}ByKey({raw} obj, {key} key) {{ \
                     {prefix}{raw}.__lookup_by_key(obj, __vector(o), key, bb) : null; }}"
                ));
            }
        }
        let vector = if value.is_scalar() {
            format!("{}Vector", accessor_name(value.base))
        } else if value.is_string() {
            "StringVector".into()
        } else if value.is_union() {
            "UnionVector".into()
        } else {
            format!("{raw}.Vector")
        };
        let size = if value.is_scalar() {
            String::new()
        } else {
            format!("{}, ", value.inline_size(self.schema)?)
        };
        let method = NAMER.lower_camel(&format!("{}_vector", field.name));
        self.w.line(&format!(
            "public {vector} {method}() {{ return {method}(new {vector}()); }}"
        ));
        self.w.line(&format!(
            "public {vector} {method}({vector} obj) {{ {prefix}obj.__assign(__vector(o), \
             {size}bb) : null; }}"
        ));
        Ok(())
    }

    fn mutator(
        &mut self,
        field: &ResolvedField,
        shape: FieldShape,
        position: &str,
        offset: usize,
    ) -> Result<(), CodeGenError> {
        let value = shape.value();
        let argument = NAMER.escape(&field.name);
        let ty = wide_type(value.base);
        let put = if value.is_bool() {
            "bb.put".to_string()
        } else {
            format!("bb.put{}", buffer_suffix(value.base))
        };
        let stored = if value.is_bool() {
            format!("(byte)({argument} ? 1 : 0)")
        } else {
            format!("{}{argument}", narrowing_cast(value.base))
        };
        let size = value.inline_size(self.schema)?;
        let (index, target) = match shape {
            FieldShape::Single(_) => ("", position.to_string()),
            FieldShape::Vector(_) => ("int j, ", format!("__vector(o) + j * {size}")),
            FieldShape::Array(..) => ("int j, ", format!("{position} + j * {size}")),
        };
        let method = NAMER.prefixed("mutate", &field.name);
        if self.obj.is_struct {
            self.w.line(&format!(
                "public void {method}({index}{ty} {argument}) {{ {put}({target}, {stored}); }}"
            ));
        } else {
            self.w.line(&format!(
                "public boolean {method}({index}{ty} {argument}) {{ int o = __offset({offset}); \
                 if (o != 0) {{ {put}({target}, {stored}); return true; }} else {{ return false; \
                 }} }}"
            ));
        }
        Ok(())
    }

    // -- Builders ----------------------------------------------------------

    fn struct_constructor(&mut self) -> Result<(), CodeGenError> {
        let mut arguments = String::new();
        self.struct_arguments(self.obj, "", 0, &mut arguments)?;
        self.w.line(&format!(
            "public static int create{}({BUILDER}{arguments}) {{",
            self.class
        ));
        self.w.indent();
        self.struct_body(self.obj, "", 0)?;
        self.w.line("return builder.offset();");
        self.w.dedent();
        self.w.line("}");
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
            if value.is_struct() {
                let prefix = format!("{prefix}{}_", field.name);
                self.struct_arguments(value.object(self.schema)?, &prefix, depth, out)?;
            } else {
                out.push_str(&format!(
                    ", {}{} {prefix}{}",
                    wide_type(value.base),
                    "[]".repeat(depth),
                    NAMER.field(field)
                ));
            }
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
            "builder.prep({}, {});",
            obj_min_align(obj)?,
            obj_byte_size(obj)?
        ));
        for field in wire_fields(obj)?.into_iter().rev() {
            let padding = field.padding.unwrap_or(0);
            if padding > 0 {
                self.w.line(&format!("builder.pad({padding});"));
            }
            let shape = FieldShape::of(field)?;
            let value = shape.value();
            let mut depth = depth;
            if let FieldShape::Array(_, length) = shape {
                self.w.line(&format!(
                    "for (int _idx{depth} = {length}; _idx{depth} > 0; _idx{depth}--) {{"
                ));
                self.w.indent();
                depth += 1;
            }
            if value.is_struct() {
                let prefix = format!("{prefix}{}_", field.name);
                self.struct_body(value.object(self.schema)?, &prefix, depth)?;
            } else {
                let index: String = (0..depth).map(|i| format!("[_idx{i}-1]")).collect();
                self.w.line(&format!(
                    "builder.put{}({}{prefix}{}{index});",
                    accessor_name(value.base),
                    narrowing_cast(value.base),
                    NAMER.field(field)
                ));
            }
            if matches!(shape, FieldShape::Array(..)) {
                self.w.dedent();
                self.w.line("}");
            }
        }
        Ok(())
    }

    /// `createX`, for tables without inline structs.
    fn table_constructor(&mut self, fields: &[&ResolvedField]) -> Result<(), CodeGenError> {
        let mut parameters = Vec::new();
        let mut calls = Vec::new();
        for field in fields.iter().filter(|f| !f.is_deprecated) {
            let shape = FieldShape::of(field)?;
            if shape.is_struct() {
                return Ok(());
            }
            let argument = argument_name(field, shape);
            parameters.push(format!("{} {argument}", argument_type(shape)));
            calls.push((
                shape.sort_size(),
                format!(
                    "{}.{}(builder, {argument});",
                    self.class,
                    NAMER.prefixed("add", &field.name)
                ),
            ));
        }
        // A JVM method takes at most 255 argument slots and long takes two.
        if parameters.is_empty() || parameters.len() >= 127 {
            return Ok(());
        }
        // Largest fields first, to avoid padding.
        calls.reverse();
        if !has_attribute(self.obj.attributes.as_ref(), "original_order") {
            calls.sort_by_key(|(size, _)| std::cmp::Reverse(*size));
        }
        let name = &self.obj.name;
        self.w
            .line(&format!("public static int create{name}({BUILDER},"));
        self.w.indent();
        self.w.indent();
        let last = parameters.len() - 1;
        for (i, parameter) in parameters.iter().enumerate() {
            let end = if i == last { ") {" } else { "," };
            self.w.line(&format!("{parameter}{end}"));
        }
        self.w.dedent();
        self.w
            .line(&format!("builder.startTable({});", fields.len()));
        for (_, call) in &calls {
            self.w.line(call);
        }
        self.w
            .line(&format!("return {}.end{name}(builder);", self.class));
        self.w.dedent();
        self.w.line("}");
        self.w.blank();
        Ok(())
    }

    fn table_builder(&mut self, fields: &[&ResolvedField]) -> Result<(), CodeGenError> {
        self.w.line(&format!(
            "public static void start{}({BUILDER}) {{ builder.startTable({}); }}",
            self.class,
            fields.len()
        ));
        for (slot, field) in fields.iter().enumerate() {
            if field.is_deprecated {
                continue;
            }
            let shape = FieldShape::of(field)?;
            let argument = argument_name(field, shape);
            let (add, cast, default) = match shape {
                FieldShape::Single(v) if v.is_scalar() => (
                    accessor_name(v.base),
                    narrowing_cast(v.base),
                    self.scalar_default(field, v),
                ),
                FieldShape::Single(v) if v.is_struct() => ("Struct", "", "0".into()),
                _ => ("Offset", "", "0".into()),
            };
            // Keys and optional scalars are written even when they equal the
            // builder's default, because absence means something else.
            let body = if is_key(field) || is_optional_scalar(field) {
                format!("builder.add{add}({cast}{argument}); builder.slot({slot});")
            } else {
                format!("builder.add{add}({slot}, {cast}{argument}, {cast}{default});")
            };
            self.w.line(&format!(
                "public static void {}({BUILDER}, {} {argument}) {{ {body} }}",
                NAMER.prefixed("add", &field.name),
                argument_type(shape)
            ));
            if let FieldShape::Vector(value) = shape {
                self.vector_builder(field, value)?;
            }
        }

        let name = &self.obj.name;
        self.w
            .line(&format!("public static int end{name}({BUILDER}) {{"));
        self.w.indent();
        self.w.line("int o = builder.endTable();");
        for field in fields {
            if !field.is_deprecated && is_required(field) {
                self.w.line(&format!(
                    "builder.required(o, {});  // {}",
                    vtable_offset(field)?,
                    field.name
                ));
            }
        }
        self.w.line("return o;");
        self.w.dedent();
        self.w.line("}");
        if self.is_root {
            let ident = match &self.schema.file_ident {
                Some(ident) => format!(", {}", string_literal(ident)),
                None => String::new(),
            };
            for finish in ["finish", "finishSizePrefixed"] {
                self.w.line(&format!(
                    "public static void {finish}{name}Buffer({BUILDER}, int offset) {{ \
                     builder.{finish}(offset{ident}); }}"
                ));
            }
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
        let create = format!(
            "public static int {}Vector({BUILDER}, ",
            NAMER.prefixed("create", &field.name)
        );
        match value.base {
            BaseType::BASE_TYPE_BYTE | BaseType::BASE_TYPE_U_BYTE => {
                for data in ["byte[]", "ByteBuffer"] {
                    self.w.line(&format!(
                        "{create}{data} data) {{ return builder.createByteVector(data); }}"
                    ));
                }
            }
            BaseType::BASE_TYPE_STRUCT => {}
            base => {
                let (element, add, cast) = if value.is_scalar() {
                    (wide_type(base), accessor_name(base), narrowing_cast(base))
                } else {
                    ("int", "Offset", "")
                };
                self.w.line(&format!(
                    "{create}{element}[] data) {{ builder.startVector({size}, data.length, \
                     {align}); for (int i = data.length - 1; i >= 0; i--) \
                     builder.add{add}({cast}data[i]); return builder.endVector(); }}"
                ));
            }
        }
        self.w.line(&format!(
            "public static void {}Vector({BUILDER}, int numElems) {{ \
             builder.startVector({size}, numElems, {align}); }}",
            NAMER.prefixed("start", &field.name)
        ));
        Ok(())
    }

    // -- Keys --------------------------------------------------------------

    /// Ordering for `createSortedVectorOfTables` and binary search by key.
    ///
    /// Strings are compared as unsigned UTF-8 bytes, like every other
    /// FlatBuffers writer; the runtime's `compareStrings` is signed.
    fn key_functions(&mut self, key: &ResolvedField) -> Result<(), CodeGenError> {
        let class = self.class.clone();
        let value = FieldShape::of(key)?.value();
        let ty = self.api_type(value)?;
        let offset = vtable_offset(key)?;
        let compare = |a: &str, b: &str| match value.base {
            BaseType::BASE_TYPE_U_LONG => format!("Long.compareUnsigned({a}, {b})"),
            _ => format!("{a} > {b} ? 1 : {a} < {b} ? -1 : 0"),
        };
        self.w.blank();
        self.w.line("@Override");
        self.w
            .line("protected int keysCompare(Integer o1, Integer o2, ByteBuffer _bb) {");
        self.w.indent();
        if value.is_string() {
            for i in [1, 2] {
                self.w
                    .line(&format!("int key_{i} = __offset({offset}, o{i}, _bb);"));
                self.w.line(&format!("key_{i} += _bb.getInt(key_{i});"));
            }
            self.w.line(
                "return __compare_keys(_bb, key_1 + 4, _bb.getInt(key_1), _bb, key_2 + 4, \
                 _bb.getInt(key_2));",
            );
        } else {
            let read = read_function(value).replace("bb.", "_bb.");
            let mask = unsigned_mask(value.base);
            for i in [1, 2] {
                self.w.line(&format!(
                    "{ty} val_{i} = {read}(__offset({offset}, o{i}, _bb)){mask};"
                ));
            }
            self.w
                .line(&format!("return {};", compare("val_1", "val_2")));
        }
        self.w.dedent();
        self.w.line("}");
        self.w.blank();

        self.w.line(&format!(
            "public static {class} __lookup_by_key({class} obj, int vectorLocation, {ty} key, \
             ByteBuffer bb) {{"
        ));
        self.w.indent();
        if value.is_string() {
            self.w.line(
                "ByteBuffer byteKey = \
                 ByteBuffer.wrap(key.getBytes(java.nio.charset.StandardCharsets.UTF_8));",
            );
        } else {
            self.w.line(&format!("{class} entry = new {class}();"));
        }
        self.w.line("int span = bb.getInt(vectorLocation - 4);");
        self.w.line("int start = 0;");
        self.w.line("while (span != 0) {");
        self.w.indent();
        self.w.line("int middle = span / 2;");
        self.w
            .line("int tableOffset = __indirect(vectorLocation + 4 * (start + middle), bb);");
        if value.is_string() {
            self.w.line(&format!(
                "int keyStart = __offset({offset}, bb.capacity() - tableOffset, bb);"
            ));
            self.w.line("keyStart += bb.getInt(keyStart);");
            self.w.line(
                "int comp = __compare_keys(bb, keyStart + 4, bb.getInt(keyStart), byteKey, 0, \
                 byteKey.capacity());",
            );
        } else {
            // The accessor also handles keys that a writer omitted as default.
            self.w.line(&format!(
                "{ty} val = entry.__assign(tableOffset, bb).{}();",
                NAMER.field(key)
            ));
            self.w
                .line(&format!("int comp = {};", compare("val", "key")));
        }
        self.w.line("if (comp > 0) {");
        self.w.line("  span = middle;");
        self.w.line("} else if (comp < 0) {");
        self.w.line("  middle++;");
        self.w.line("  start += middle;");
        self.w.line("  span -= middle;");
        self.w.line("} else {");
        self.w.line(&format!(
            "  return (obj == null ? new {class}() : obj).__assign(tableOffset, bb);"
        ));
        self.w.line("}");
        self.w.dedent();
        self.w.line("}");
        self.w.line("return null;");
        self.w.dedent();
        self.w.line("}");

        if value.is_string() {
            self.w.blank();
            self.w.line(
                "private static int __compare_keys(ByteBuffer a, int aStart, int aLength, \
                 ByteBuffer b, int bStart, int bLength) {",
            );
            self.w.indent();
            self.w.line("int length = Math.min(aLength, bLength);");
            self.w.line("for (int i = 0; i < length; i++) {");
            self.w
                .line("  int comp = (a.get(aStart + i) & 0xFF) - (b.get(bStart + i) & 0xFF);");
            self.w.line("  if (comp != 0) return comp;");
            self.w.line("}");
            self.w.line("return aLength - bLength;");
            self.w.dedent();
            self.w.line("}");
        }
        Ok(())
    }

    /// The nested `Vector` class: random access to a vector of this type.
    fn vector_class(&mut self) -> Result<(), CodeGenError> {
        let class = self.class.clone();
        let access = access(has_attribute(self.obj.attributes.as_ref(), "private"));
        let element = if self.obj.is_struct {
            "__element(j)"
        } else {
            "__indirect(__element(j), bb)"
        };
        self.w.blank();
        self.w.line(&format!(
            "{access}static final class Vector extends BaseVector {{"
        ));
        self.w.indent();
        self.w.line(
            "public Vector __assign(int _vector, int _element_size, ByteBuffer _bb) { \
             __reset(_vector, _element_size, _bb); return this; }",
        );
        self.w.blank();
        self.w.line(&format!(
            "public {class} get(int j) {{ return get(new {class}(), j); }}"
        ));
        self.w.line(&format!(
            "public {class} get({class} obj, int j) {{  return obj.__assign({element}, bb); }}"
        ));
        if let Some(key) = key_field(self.obj) {
            let key = self.api_type(FieldShape::of(key)?.value())?;
            self.w.line(&format!(
                "public {class} getByKey({key} key) {{  return __lookup_by_key(null, \
                 __vector(), key, bb); }}"
            ));
            self.w.line(&format!(
                "public {class} getByKey({class} obj, {key} key) {{  return \
                 __lookup_by_key(obj, __vector(), key, bb); }}"
            ));
        }
        self.w.dedent();
        self.w.line("}");
        Ok(())
    }
}

/// Java leaves `private` schema types package-private.
fn access(is_private: bool) -> &'static str {
    if is_private {
        ""
    } else {
        "public "
    }
}

fn object_name(obj: &ResolvedObject) -> String {
    let mut path = namespace_path(obj.namespace.as_ref());
    path.push(NAMER.escape(&obj.name));
    path.join(".")
}

fn argument_name(field: &ResolvedField, shape: FieldShape) -> String {
    let suffix = if shape.is_scalar() { "" } else { "Offset" };
    format!("{}{suffix}", NAMER.field(field))
}

fn argument_type(shape: FieldShape) -> &'static str {
    match shape {
        FieldShape::Single(v) if v.is_scalar() => wide_type(v.base),
        _ => "int",
    }
}

fn scalar_type(base: BaseType) -> &'static str {
    match base {
        BaseType::BASE_TYPE_BOOL => "boolean",
        BaseType::BASE_TYPE_NONE
        | BaseType::BASE_TYPE_U_TYPE
        | BaseType::BASE_TYPE_BYTE
        | BaseType::BASE_TYPE_U_BYTE => "byte",
        BaseType::BASE_TYPE_SHORT | BaseType::BASE_TYPE_U_SHORT => "short",
        BaseType::BASE_TYPE_LONG | BaseType::BASE_TYPE_U_LONG => "long",
        BaseType::BASE_TYPE_FLOAT => "float",
        BaseType::BASE_TYPE_DOUBLE => "double",
        BaseType::BASE_TYPE_INT
        | BaseType::BASE_TYPE_U_INT
        | BaseType::BASE_TYPE_STRING
        | BaseType::BASE_TYPE_VECTOR
        | BaseType::BASE_TYPE_TABLE
        | BaseType::BASE_TYPE_UNION
        | BaseType::BASE_TYPE_ARRAY
        | BaseType::BASE_TYPE_VECTOR64
        | BaseType::BASE_TYPE_STRUCT => "int",
    }
}

/// Unsigned scalars use the next larger signed type, except `ulong`.
fn wide_type(base: BaseType) -> &'static str {
    match base {
        BaseType::BASE_TYPE_U_BYTE | BaseType::BASE_TYPE_U_SHORT => "int",
        BaseType::BASE_TYPE_U_INT => "long",
        _ => scalar_type(base),
    }
}

fn unsigned_mask(base: BaseType) -> &'static str {
    match base {
        BaseType::BASE_TYPE_U_BYTE => " & 0xFF",
        BaseType::BASE_TYPE_U_SHORT => " & 0xFFFF",
        BaseType::BASE_TYPE_U_INT => " & 0xFFFFFFFFL",
        _ => "",
    }
}

/// Cast from the API type back to the stored type.
fn narrowing_cast(base: BaseType) -> &'static str {
    match base {
        BaseType::BASE_TYPE_U_BYTE => "(byte) ",
        BaseType::BASE_TYPE_U_SHORT => "(short) ",
        BaseType::BASE_TYPE_U_INT => "(int) ",
        _ => "",
    }
}

/// Suffix of the builder's `add*` and `put*` methods and of vector classes.
fn accessor_name(base: BaseType) -> &'static str {
    match scalar_type(base) {
        "boolean" => "Boolean",
        "byte" => "Byte",
        "short" => "Short",
        "long" => "Long",
        "float" => "Float",
        "double" => "Double",
        _ => "Int",
    }
}

/// Suffix of `ByteBuffer.get*` and `put*`; bytes and booleans have none.
fn buffer_suffix(base: BaseType) -> &'static str {
    match accessor_name(base) {
        "Boolean" | "Byte" => "",
        name => name,
    }
}

fn read_function(value: ValueType) -> String {
    if value.is_string() {
        return "__string".into();
    }
    let prefix = match value.base {
        BaseType::BASE_TYPE_BOOL => "0!=",
        BaseType::BASE_TYPE_U_INT => "(long)",
        _ => "",
    };
    format!("{prefix}bb.get{}", buffer_suffix(value.base))
}

fn string_literal(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}
