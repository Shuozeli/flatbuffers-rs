//! Swift code generator for the official `FlatBuffers` Swift package.
//!
//! The generated API matches upstream `flatc --swift`. Function bodies differ
//! from upstream only where upstream output is wrong; see
//! `docs/swift-java-kotlin.md`.

use std::collections::{HashMap, HashSet};

use flatc_rs_schema::resolved::{ResolvedEnum, ResolvedField, ResolvedObject, ResolvedSchema};
use flatc_rs_schema::{BaseType, Documentation, Namespace};

use crate::idl_model::{
    self, default_integer, default_real, enum_members, has_attribute, integer_text, is_key,
    is_optional_scalar, is_required, key_field, namespace_parts, real_text, union_member,
    vtable_offset, wire_fields, Capabilities, EnumMember, EscapeOrder, FieldShape, Namer,
    ValueType,
};
use crate::{field_offset, should_generate, CodeGenError, CodeWriter, SwiftCodeGenOptions};

const NAMER: Namer = Namer {
    order: EscapeOrder::AfterCase,
    keywords: &[
        "Any",
        "Protocol",
        "Self",
        "Type",
        "Void",
        "associatedtype",
        "associativity",
        "break",
        "case",
        "catch",
        "class",
        "continue",
        "convenience",
        "default",
        "defer",
        "deinit",
        "didSet",
        "do",
        "dynamic",
        "else",
        "enum",
        "extension",
        "fallthrough",
        "false",
        "fileprivate",
        "final",
        "for",
        "func",
        "get",
        "guard",
        "if",
        "import",
        "in",
        "indirect",
        "infix",
        "init",
        "inout",
        "internal",
        "is",
        "lazy",
        "left",
        "let",
        "mutating",
        "nil",
        "none",
        "nonmutating",
        "open",
        "operator",
        "optional",
        "override",
        "postfix",
        "precedence",
        "prefix",
        "private",
        "protocol",
        "public",
        "repeat",
        "required",
        "rethrows",
        "return",
        "right",
        "self",
        "set",
        "static",
        "struct",
        "subscript",
        "super",
        "switch",
        "throw",
        "throws",
        "true",
        "try",
        "typealias",
        "unowned",
        "var",
        "weak",
        "where",
        "while",
        "willSet",
    ],
};

const CAPABILITIES: Capabilities = Capabilities {
    language: "Swift",
    string_and_vector_defaults: true,
    reserved_types: &[],
    global_types_from_namespaces: true,
};

const VALIDATE_VERSION: &str = "static func validateVersion() { FlatBuffersVersion_25_12_19() }";
const FBB: &str = "_ fbb: inout FlatBufferBuilder";
const ARRAY_AVAILABILITY: &str = "@available(macOS 26.0, iOS 26.0, watchOS 26.0, tvOS 26.0, *)";

pub(crate) fn generate(
    schema: &ResolvedSchema,
    opts: &SwiftCodeGenOptions,
) -> Result<String, CodeGenError> {
    idl_model::check_supported(schema, &opts.gen_only_files, &NAMER, &CAPABILITIES)?;
    let uses_arrays = schema
        .objects
        .iter()
        .flat_map(|o| &o.fields)
        .any(|f| f.type_.base_type == BaseType::BASE_TYPE_ARRAY);
    let mut gen = SwiftGenerator {
        schema,
        opts,
        uses_arrays,
        w: CodeWriter::new(),
    };
    gen.file()?;
    Ok(gen.w.finish())
}

/// Places where a Swift enum cannot hold every value the format allows.
pub(crate) fn enum_warnings(
    schema: &ResolvedSchema,
    gen_only_files: &Option<HashSet<String>>,
) -> Vec<String> {
    let mut warnings = Vec::new();
    for enum_def in &schema.enums {
        if should_generate(enum_def.declaration_file.as_deref(), gen_only_files)
            && has_attribute(enum_def.attributes.as_ref(), "bit_flags")
        {
            warnings.push(format!(
                "bit_flags enum '{}' becomes a plain Swift enum: combined flags in a table \
                 read as the field's default",
                enum_def.name
            ));
        }
    }
    for obj in schema.objects.iter().filter(|o| !o.is_struct) {
        if !should_generate(obj.declaration_file.as_deref(), gen_only_files) {
            continue;
        }
        for field in obj.fields.iter().filter(|f| !f.is_deprecated) {
            let enum_def = FieldShape::of(field)
                .ok()
                .filter(|shape| shape.is_scalar() && !is_optional_scalar(field))
                .and_then(|shape| shape.value().enum_def(schema));
            let Some(enum_def) = enum_def else { continue };
            let default = default_integer(field);
            if !enum_members(enum_def).iter().any(|m| m.value == default) {
                warnings.push(format!(
                    "field '{}.{}': default {default} is not a member of enum '{}'; in Swift an \
                     absent field reads as the first member",
                    obj.fully_qualified_name(),
                    field.name,
                    enum_def.name
                ));
            }
        }
    }
    warnings
}

struct SwiftGenerator<'a> {
    schema: &'a ResolvedSchema,
    opts: &'a SwiftCodeGenOptions,
    /// `InlineArray` needs Swift 6.2 and the 2025 OS releases.
    uses_arrays: bool,
    w: CodeWriter,
}

/// Names and types of one field, computed once and shared by its emitters.
struct FieldNames {
    name: String,
    /// Swift type of the value, or of the element for vectors and arrays.
    ty: String,
    shape: FieldShape,
}

impl SwiftGenerator<'_> {
    fn file(&mut self) -> Result<(), CodeGenError> {
        self.w
            .line("// automatically generated by flatc-rs, do not modify");
        self.w.line("// swiftlint:disable all");
        self.w.line("// swiftformat:disable all");
        self.w.blank();
        if !self.opts.no_includes {
            self.w.line("#if canImport(Common)");
            self.w.line("import Common");
            self.w.line("#endif");
            self.w.blank();
            self.w.line("import FlatBuffers");
            self.w.blank();
        }
        if self.uses_arrays {
            self.w.line("#if compiler(>=6.2)");
        }

        let schema = self.schema;
        let filter = &self.opts.gen_only_files;
        for enum_def in &schema.enums {
            if should_generate(enum_def.declaration_file.as_deref(), filter) {
                self.enum_type(enum_def)?;
            }
        }
        for structs in [true, false] {
            for obj in schema.objects.iter().filter(|o| o.is_struct == structs) {
                if !should_generate(obj.declaration_file.as_deref(), filter) {
                    continue;
                }
                if structs {
                    self.struct_value(obj)?;
                    self.struct_accessor(obj)?;
                } else {
                    self.table(obj)?;
                }
            }
        }

        if self.uses_arrays {
            self.w.line("#endif");
        }
        Ok(())
    }

    // -- Types and names ---------------------------------------------------

    fn value_type(&self, value: ValueType) -> Result<String, CodeGenError> {
        if let Some(enum_def) = value.enum_def(self.schema) {
            return Ok(type_name(&enum_def.name, enum_def.namespace.as_ref()));
        }
        if value.is_object() {
            let obj = value.object(self.schema)?;
            return Ok(object_name(obj));
        }
        if value.is_string() {
            return Ok("String".into());
        }
        if value.is_union() {
            return Ok("FlatbuffersInitializable".into());
        }
        Ok(scalar_type(value.base).into())
    }

    fn names(&self, field: &ResolvedField) -> Result<FieldNames, CodeGenError> {
        let shape = FieldShape::of(field)?;
        Ok(FieldNames {
            name: NAMER.field(field),
            ty: self.value_type(shape.value())?,
            shape,
        })
    }

    /// Literal for the raw (non-enum) default of a scalar.
    fn raw_default(&self, field: &ResolvedField, value: ValueType) -> String {
        if value.is_bool() {
            return (default_integer(field) != 0).to_string();
        }
        if value.is_float() {
            let real = default_real(field);
            return if real.is_nan() {
                ".nan".into()
            } else if real.is_infinite() {
                if real > 0.0 {
                    ".infinity"
                } else {
                    "-.infinity"
                }
                .into()
            } else {
                real_text(real)
            };
        }
        integer_text(default_integer(field), value.base)
    }

    /// Enum case for a default. As upstream, a default that has no case
    /// reads as the first case; see `enum_warnings`.
    fn enum_default(
        &self,
        field: &ResolvedField,
        enum_def: &ResolvedEnum,
    ) -> Result<String, CodeGenError> {
        let value = default_integer(field);
        let members = enum_members(enum_def);
        members
            .iter()
            .find(|m| m.value == value)
            .or(members.first())
            .map(|member| format!(".{}", variant_name(member)))
            .ok_or_else(|| CodeGenError::Internal(format!("enum '{}' is empty", enum_def.name)))
    }

    fn doc(&mut self, documentation: Option<&Documentation>) {
        for line in documentation.iter().flat_map(|d| &d.lines) {
            self.w.line(format!("/// {line}").trim_end());
        }
    }

    fn availability(&mut self) {
        if self.uses_arrays {
            self.w.line(ARRAY_AVAILABILITY);
        }
    }

    // -- Enums and unions --------------------------------------------------

    fn enum_type(&mut self, enum_def: &ResolvedEnum) -> Result<(), CodeGenError> {
        let access = access(has_attribute(enum_def.attributes.as_ref(), "private"));
        let name = type_name(&enum_def.name, enum_def.namespace.as_ref());
        let base = enum_def.underlying_type.base_type;
        let base_name = scalar_type(base);
        let kind = if enum_def.is_union {
            "UnionEnum"
        } else {
            "Enum, Verifiable"
        };
        let values = enum_members(enum_def);
        let (Some(min), Some(max)) = (values.first(), values.last()) else {
            return Err(CodeGenError::Unsupported(format!(
                "enum '{}' has no values, which a Swift enum cannot represent",
                enum_def.name
            )));
        };
        let mut cases: HashMap<String, &str> = HashMap::new();
        for value in &values {
            if let Some(other) = cases.insert(variant_name(value), &value.name) {
                return Err(CodeGenError::Unsupported(format!(
                    "enum values '{0}.{other}' and '{0}.{1}' have the same Swift name '{2}'",
                    enum_def.name,
                    value.name,
                    variant_name(value)
                )));
            }
        }

        self.doc(enum_def.documentation.as_ref());
        self.w.line(&format!(
            "{access} enum {name}: {base_name}, FlatbuffersVectorInitializable, {kind} {{"
        ));
        self.w.indent();
        self.w.line(&format!("{access} typealias T = {base_name}"));
        if enum_def.is_union {
            self.w.blank();
            self.w.block(&format!("{access} init?(value: T)"), |w| {
                w.line("self.init(rawValue: value)");
            });
            self.w.blank();
        }
        self.w.line(&format!(
            "{access} static var byteSize: Int {{ return MemoryLayout<{base_name}>.size }}"
        ));
        self.w.line(&format!(
            "{access} var value: {base_name} {{ return self.rawValue }}"
        ));
        for value in &values {
            self.doc(value.def.documentation.as_ref());
            self.w.line(&format!(
                "case {} = {}",
                variant_name(value),
                integer_text(value.value, base)
            ));
        }
        self.w.blank();
        for (label, value) in [("max", max), ("min", min)] {
            self.w.line(&format!(
                "{access} static var {label}: {name} {{ return .{} }}",
                variant_name(value)
            ));
        }
        self.w.dedent();
        self.w.line("}");
        self.w.blank();
        self.w.blank();
        Ok(())
    }

    // -- Structs -----------------------------------------------------------

    /// The value type that has the struct's exact memory layout.
    fn struct_value(&mut self, obj: &ResolvedObject) -> Result<(), CodeGenError> {
        let access = access(has_attribute(obj.attributes.as_ref(), "private"));
        let name = object_name(obj);
        self.doc(obj.documentation.as_ref());
        self.availability();
        self.w.line(&format!(
            "{access} struct {name}: NativeStruct, FlatbuffersVectorInitializable, Verifiable, \
             FlatbuffersInitializable {{"
        ));
        self.w.blank();
        self.w.indent();
        self.w.line(VALIDATE_VERSION);
        self.w.blank();

        let mut padding_id = 0;
        let mut parameters = Vec::new();
        let mut assignments = Vec::new();
        let mut zeroes = Vec::new();
        for field in wire_fields(obj)?.into_iter().filter(|f| !f.is_deprecated) {
            let FieldNames { name, ty, shape } = self.names(field)?;
            let value = shape.value();
            let is_enum = value.enum_def(self.schema).is_some();
            let stored = if is_enum {
                scalar_type(value.base).to_string()
            } else {
                ty.clone()
            };
            let zero = if value.is_struct() {
                format!("{ty}()")
            } else {
                self.raw_default(field, value)
            };
            self.doc(field.documentation.as_ref());
            if let FieldShape::Array(_, length) = shape {
                let array = format!("InlineArray<{length}, {stored}>");
                self.w.line(&format!("private var _{name}: {array}"));
                assignments.push(format!("_{name} = {name}"));
                zeroes.push(format!("_{name} = InlineArray(repeating: {zero})"));
                parameters.push(format!("{name}: {array}"));
            } else {
                let raw = if is_enum { ".value" } else { "" };
                self.w.line(&format!("private var _{name}: {stored}"));
                assignments.push(format!("_{name} = {name}{raw}"));
                zeroes.push(format!("_{name} = {zero}"));
                parameters.push(format!("{name}: {ty}"));
            }
            self.struct_padding(obj, field, &mut padding_id)?;
        }
        self.w.blank();
        self.w
            .block(&format!("{access} init(_ bb: ByteBuffer, o: Int32)"), |w| {
                w.line("self = bb.read(def: Self.self, position: Int(o))");
            });
        self.w.blank();
        for (header, body) in [
            (parameters.join(", "), assignments),
            (String::new(), zeroes),
        ] {
            self.w.block(&format!("{access} init({header})"), |w| {
                for line in &body {
                    w.line(line);
                }
            });
            self.w.blank();
        }

        for field in wire_fields(obj)?.into_iter().filter(|f| !f.is_deprecated) {
            let FieldNames { name, ty, shape } = self.names(field)?;
            let is_enum = shape.value().enum_def(self.schema).is_some();
            self.doc(field.documentation.as_ref());
            let getter = match shape {
                FieldShape::Array(_, length) if is_enum => format!(
                    "InlineArray<{length}, {ty}> {{ InlineArray {{ {ty}(rawValue: _{name}[$0])! }} }}"
                ),
                FieldShape::Array(_, length) => {
                    format!("InlineArray<{length}, {ty}> {{ _{name} }}")
                }
                _ if is_enum => format!("{ty} {{ {ty}(rawValue: _{name})! }}"),
                _ => format!("{ty} {{ _{name} }}"),
            };
            self.w.line(&format!("{access} var {name}: {getter}"));
        }
        self.w.blank();
        self.w.block(&verify_signature(access), |w| {
            w.line(&format!(
                "try verifier.inBuffer(position: position, of: {name}.self)"
            ));
        });
        self.w.dedent();
        self.w.line("}");
        self.w.blank();
        Ok(())
    }

    /// Explicit padding members, so Swift's layout equals the wire layout.
    fn struct_padding(
        &mut self,
        obj: &ResolvedObject,
        field: &ResolvedField,
        padding_id: &mut u32,
    ) -> Result<(), CodeGenError> {
        let padding = field.padding.unwrap_or(0);
        if padding >= 16 {
            return Err(CodeGenError::Unsupported(format!(
                "struct '{}': {padding} bytes of padding after field '{}' \
                 cannot be expressed in Swift",
                obj.fully_qualified_name(),
                field.name
            )));
        }
        for bytes in [1, 2, 4, 8] {
            if padding & bytes != 0 {
                self.w.line(&format!(
                    "private var padding{padding_id}__: UInt{} = 0",
                    bytes * 8
                ));
                *padding_id += 1;
            }
        }
        Ok(())
    }

    /// The `_Mutable` type: reads and writes a struct in place in the buffer.
    fn struct_accessor(&mut self, obj: &ResolvedObject) -> Result<(), CodeGenError> {
        let access = access(has_attribute(obj.attributes.as_ref(), "private"));
        self.object_header(obj);
        for field in wire_fields(obj)?.into_iter().filter(|f| !f.is_deprecated) {
            let FieldNames { name, ty, shape } = self.names(field)?;
            let value = shape.value();
            let base = scalar_type(value.base);
            let offset = field_offset(field)?;
            let enum_def = value.enum_def(self.schema);
            match shape {
                FieldShape::Array(_, length) => {
                    let size = value.inline_size(self.schema)?;
                    let suffix = if value.is_struct() { "_Mutable" } else { "" };
                    self.w.line(&format!(
                        "{access} var {name}: FlatbufferVector<{ty}{suffix}> {{ return \
                         _accessor.vector(at: {offset}, count: {length}, size: {size}) }}"
                    ));
                    if self.opts.gen_mutable && !value.is_struct() {
                        let raw = if enum_def.is_some() { ".rawValue" } else { "" };
                        self.w.line(&format!(
                            "@discardableResult {access} func mutate({name}: {ty}, at index: \
                             Int32) -> Bool {{ return _accessor.mutate({name}{raw}, index: \
                             {offset} + (index * {size})) }}"
                        ));
                    }
                }
                _ if value.is_struct() => self.w.line(&format!(
                    "{access} var {name}: {ty}_Mutable {{ return {ty}_Mutable(_accessor.bb, o: \
                     _accessor.position + {offset}) }}"
                )),
                _ => {
                    if let Some(enum_def) = enum_def {
                        let default = self.enum_default(field, enum_def)?;
                        self.w.line(&format!(
                            "{access} var {name}: {ty} {{ return {ty}(rawValue: \
                             _accessor.readBuffer(of: {base}.self, at: {offset})) ?? {default} }}"
                        ));
                    } else {
                        self.w.line(&format!(
                            "{access} var {name}: {ty} {{ return _accessor.readBuffer(of: \
                             {ty}.self, at: {offset}) }}"
                        ));
                    }
                    if self.opts.gen_mutable {
                        let raw = if enum_def.is_some() { ".rawValue" } else { "" };
                        self.w.line(&format!(
                            "@discardableResult {access} func mutate({name}: {ty}) -> Bool {{ \
                             return _accessor.mutate({name}{raw}, index: {offset}) }}"
                        ));
                    }
                }
            }
        }
        self.w.dedent();
        self.w.line("}");
        self.w.blank();
        Ok(())
    }

    /// Declaration, initializers and buffer access shared by tables and
    /// struct accessors. Leaves the type's block open.
    fn object_header(&mut self, obj: &ResolvedObject) {
        let access = access(has_attribute(obj.attributes.as_ref(), "private"));
        let name = object_name(obj);
        self.doc(obj.documentation.as_ref());
        self.availability();
        let (suffix, kind, verifiable) = if obj.is_struct {
            ("_Mutable", "Struct", "")
        } else {
            ("", "Table", ", Verifiable")
        };
        self.w.line(&format!(
            "{access} struct {name}{suffix}: FlatBuffer{kind}, \
             FlatbuffersVectorInitializable{verifiable} {{"
        ));
        self.w.blank();
        self.w.indent();
        self.w.line(VALIDATE_VERSION);
        self.w.line(&format!(
            "{access} var __buffer: ByteBuffer! {{ return _accessor.bb }}"
        ));
        self.w.line(&format!("private var _accessor: {kind}"));
        self.w.blank();
        if !obj.is_struct {
            if let Some(ident) = &self.schema.file_ident {
                self.w.line(&format!(
                    "{access} static var id: String {{ {} }}",
                    string_literal(ident)
                ));
                self.w.line(&format!(
                    "{access} static func finish({FBB}, end: Offset, prefix: Bool = false) {{ \
                     fbb.finish(offset: end, fileId: {name}.id, addPrefix: prefix) }}"
                ));
            }
            self.w.line("private init(_ t: Table) { _accessor = t }");
        }
        self.w.line(&format!(
            "{access} init(_ bb: ByteBuffer, o: Int32) {{ _accessor = {kind}(bb: bb, position: \
             o) }}"
        ));
        self.w.blank();
    }

    // -- Tables ------------------------------------------------------------

    fn table(&mut self, obj: &ResolvedObject) -> Result<(), CodeGenError> {
        let fields = wire_fields(obj)?;
        self.object_header(obj);
        if fields.iter().any(|f| !f.is_deprecated) {
            self.w.line("private enum VTOFFSET: VOffset {");
            self.w.indent();
            for field in fields.iter().filter(|f| !f.is_deprecated) {
                self.w.line(&format!(
                    "case {} = {}",
                    NAMER.field(field),
                    vtable_offset(field)?
                ));
            }
            self.w.line("var v: Int32 { Int32(self.rawValue) }");
            self.w.line("var p: VOffset { self.rawValue }");
            self.w.dedent();
            self.w.line("}");
            self.w.blank();
        }
        for field in fields.iter().filter(|f| !f.is_deprecated) {
            self.table_getter(obj, field)?;
        }
        self.table_builder(obj, &fields)?;
        self.w.blank();
        self.table_verifier(obj, &fields)?;
        self.w.dedent();
        self.w.line("}");
        self.w.blank();
        Ok(())
    }

    fn table_getter(
        &mut self,
        obj: &ResolvedObject,
        field: &ResolvedField,
    ) -> Result<(), CodeGenError> {
        let access = access(has_attribute(obj.attributes.as_ref(), "private"));
        let FieldNames { name, ty, shape } = self.names(field)?;
        let value = shape.value();
        let offset = format!("let o = _accessor.offset(VTOFFSET.{name}.v); ");
        self.doc(field.documentation.as_ref());

        if matches!(shape, FieldShape::Vector(_)) {
            return self.vector_getter(access, field);
        }

        if value.is_scalar() {
            let optional = is_optional_scalar(field);
            let mark = if optional { "?" } else { "" };
            let enum_def = value.enum_def(self.schema);
            let mut raw = "";
            let mut is_discriminator = false;
            let read = if let Some(enum_def) = enum_def {
                raw = ".rawValue";
                is_discriminator = enum_def.is_union;
                let default = if optional {
                    "nil".to_string()
                } else {
                    self.enum_default(field, enum_def)?
                };
                format!(
                    "{default} : {ty}(rawValue: _accessor.readBuffer(of: {}.self, at: o)) ?? \
                     {default}",
                    scalar_type(value.base)
                )
            } else {
                let default = if optional {
                    "nil".to_string()
                } else {
                    self.raw_default(field, value)
                };
                format!("{default} : _accessor.readBuffer(of: {ty}.self, at: o)")
            };
            self.w.line(&format!(
                "{access} var {name}: {ty}{mark} {{ {offset}return o == 0 ? {read} }}"
            ));
            if self.opts.gen_mutable && !is_discriminator {
                self.w.line(&format!(
                    "@discardableResult {access} func mutate({name}: {ty}) -> Bool {{{offset} \
                     return _accessor.mutate({name}{raw}, index: o) }}"
                ));
            }
            return Ok(());
        }

        let mark = if is_required(field) { "!" } else { "?" };
        let absent = if is_required(field) {
            "return ".to_string()
        } else {
            match &field.default_string {
                Some(text) if value.is_string() => {
                    format!("return o == 0 ? {} : ", string_literal(text))
                }
                _ => "return o == 0 ? nil : ".to_string(),
            }
        };
        if value.is_struct() {
            let mutable = NAMER.prefixed("mutable", &name);
            self.w.line(&format!(
                "{access} var {name}: {ty}{mark} {{ {offset}{absent}_accessor.readBuffer(of: \
                 {ty}.self, at: o) }}"
            ));
            self.w.line(&format!(
                "{access} var {mutable}: {ty}_Mutable{mark} {{ {offset}{absent}\
                 {ty}_Mutable(_accessor.bb, o: o + _accessor.position) }}"
            ));
        } else if value.is_table() {
            self.w.line(&format!(
                "{access} var {name}: {ty}{mark} {{ {offset}{absent}{ty}(_accessor.bb, o: \
                 _accessor.indirect(o + _accessor.position)) }}"
            ));
        } else if value.is_string() {
            self.w.line(&format!(
                "{access} var {name}: String{mark} {{ {offset}{absent}_accessor.string(at: o) }}"
            ));
            self.w.line(&format!(
                "{access} var {name}SegmentArray: [UInt8]{mark} {{ return \
                 _accessor.getVector(at: VTOFFSET.{name}.v) }}"
            ));
        } else {
            self.w.line(&format!(
                "{access} func {name}<T: FlatbuffersInitializable>(type: T.Type) -> T{mark} {{ \
                 {offset}{absent}_accessor.union(o) }}"
            ));
        }
        Ok(())
    }

    fn vector_getter(&mut self, access: &str, field: &ResolvedField) -> Result<(), CodeGenError> {
        let FieldNames { name, ty, shape } = self.names(field)?;
        let value = shape.value();
        let size = value.inline_size(self.schema)?;
        let offset = format!("let o = _accessor.offset(VTOFFSET.{name}.v); ");
        let vector = format!("_accessor.vector(at: VTOFFSET.{name}.v, byteSize: {size})");
        let unsafe_pointer = format!(
            "{access} func {}<T>(_ body: (UnsafeRawBufferPointer, Int) throws -> T) rethrows -> \
             T? {{ return try _accessor.withUnsafePointerToSlice(at: VTOFFSET.{name}.v, body: \
             body) }}",
            NAMER.prefixed("withUnsafePointerTo", &field.name)
        );

        if value.is_union() {
            self.w.line(&format!(
                "{access} var {name}: UnionFlatbufferVector {{ return \
                 _accessor.unionVector(at: VTOFFSET.{name}.v, byteSize: {size}) }}"
            ));
            self.w.line(&format!(
                "{access} func {name}<T: FlatbuffersInitializable>(at index: Int32, type: \
                 T.Type) -> T? {{ {offset}return o == 0 ? nil : \
                 _accessor.directUnion(_accessor.vector(at: o) + index * {size}) }}"
            ));
            return Ok(());
        }

        let element = if value.is_string() { "String?" } else { &ty };
        self.w.line(&format!(
            "{access} var {name}: FlatbufferVector<{element}> {{ return {vector} }}"
        ));
        if value.is_scalar() && value.enum_def(self.schema).is_none() {
            if self.opts.gen_mutable {
                self.w.line(&format!(
                    "{access} func mutate({name}: {ty}, at index: Int32) -> Bool {{ {offset}\
                     return _accessor.directMutate({name}, index: _accessor.vector(at: o) + \
                     index * {size}) }}"
                ));
            }
            self.w.line(&unsafe_pointer);
        } else if value.is_struct() {
            self.w.line(&format!(
                "{access} var {}: FlatbufferVector<{ty}_Mutable> {{ return {vector} }}",
                NAMER.prefixed("mutable", &field.name)
            ));
            self.w.line(&unsafe_pointer);
        } else if value.is_table() {
            if let Some(key) = key_field(value.object(self.schema)?) {
                let key_type = self.names(key)?.ty;
                self.w.line(&format!(
                    "{access} func {name}By(key: {key_type}) -> {ty}? {{ {offset}return o == 0 \
                     ? nil : {ty}.lookupByKey(vector: _accessor.vector(at: o), key: key, fbb: \
                     _accessor.bb) }}"
                ));
            }
        }
        Ok(())
    }

    fn table_builder(
        &mut self,
        obj: &ResolvedObject,
        fields: &[&ResolvedField],
    ) -> Result<(), CodeGenError> {
        let access = access(has_attribute(obj.attributes.as_ref(), "private"));
        let short = &obj.name;
        let short = NAMER.escape(short);
        let name = object_name(obj);
        self.w.line(&format!(
            "{access} static func start{short}({FBB}) -> UOffset {{ fbb.startTable(with: {}) }}",
            fields.len()
        ));

        let mut parameters = Vec::new();
        let mut calls = Vec::new();
        let mut required = Vec::new();
        for field in fields.iter().filter(|f| !f.is_deprecated) {
            if is_required(field) {
                required.push(vtable_offset(field)?.to_string());
            }
            parameters.push(self.field_builder(obj, field)?);
            let label = NAMER.field(field);
            let add = match FieldShape::of(field)? {
                FieldShape::Single(_) => "add(",
                FieldShape::Vector(_) | FieldShape::Array(..) => "addVectorOf(",
            };
            calls.push(format!("{name}.{add}{label}: {label}, &fbb)"));
        }

        let require = if required.is_empty() {
            String::new()
        } else {
            format!(
                "; fbb.require(table: end, fields: [{}])",
                required.join(", ")
            )
        };
        self.w.line(&format!(
            "{access} static func end{short}({FBB}, start: UOffset) -> Offset {{ let end = \
             Offset(offset: fbb.endTable(at: start)){require}; return end }}"
        ));

        if !fields.is_empty() {
            self.w.line(&format!("{access} static func create{short}("));
            self.w.indent();
            if parameters.is_empty() {
                self.w.line(FBB);
            } else {
                self.w.line(&format!("{FBB},"));
                let last = parameters.len() - 1;
                for (i, parameter) in parameters.iter().enumerate() {
                    let comma = if i == last { "" } else { "," };
                    self.w.line(&format!("{parameter}{comma}"));
                }
            }
            self.w.dedent();
            self.w.line(") -> Offset {");
            self.w.indent();
            self.w
                .line(&format!("let __start = {name}.start{short}(&fbb)"));
            for call in &calls {
                self.w.line(call);
            }
            self.w
                .line(&format!("return {name}.end{short}(&fbb, start: __start)"));
            self.w.dedent();
            self.w.line("}");
        }

        if let Some(key) = key_field(obj) {
            self.key_functions(obj, key)?;
        }
        Ok(())
    }

    /// Emit a field's `add` function; returns its `create` parameter.
    fn field_builder(
        &mut self,
        obj: &ResolvedObject,
        field: &ResolvedField,
    ) -> Result<String, CodeGenError> {
        let access = access(has_attribute(obj.attributes.as_ref(), "private"));
        let FieldNames { name, ty, shape } = self.names(field)?;
        let value = shape.value();

        if shape.is_scalar() {
            let optional = is_optional_scalar(field);
            let mark = if optional { "?" } else { "" };
            let enum_def = value.enum_def(self.schema);
            let raw = match (enum_def, optional) {
                (Some(_), true) => "?.rawValue",
                (Some(_), false) => ".rawValue",
                (None, _) => "",
            };
            let raw_default = self.raw_default(field, value);
            // Readers binary-search on the stored key, so a key is written
            // even when it equals the default.
            let default = if optional || is_key(field) {
                String::new()
            } else {
                format!(", def: {raw_default}")
            };
            self.w.line(&format!(
                "{access} static func add({name}: {ty}{mark}, {FBB}) {{ fbb.add(element: \
                 {name}{raw}{default}, at: VTOFFSET.{name}.p) }}"
            ));
            let argument = match enum_def {
                _ if optional => "nil".to_string(),
                Some(enum_def) => self.enum_default(field, enum_def)?,
                None => raw_default,
            };
            return Ok(format!("{name}: {ty}{mark} = {argument}"));
        }

        if shape.is_struct() {
            self.w.line(&format!(
                "{access} static func add({name}: {ty}?, {FBB}) {{ guard let {name} = {name} \
                 else {{ return }}; fbb.create(struct: {name}, position: VTOFFSET.{name}.p) }}"
            ));
            let absent = if is_required(field) { "" } else { "? = nil" };
            return Ok(format!("{name}: {ty}{absent}"));
        }

        let (add, label) = match shape {
            FieldShape::Single(_) => ("add(", "Offset"),
            FieldShape::Vector(_) | FieldShape::Array(..) => ("addVectorOf(", "VectorOffset"),
        };
        self.w.line(&format!(
            "{access} static func {add}{name}: Offset, {FBB}) {{ fbb.add(offset: {name}, at: \
             VTOFFSET.{name}.p) }}"
        ));
        if value.is_struct() {
            self.w.block(
                &format!(
                    "{access} static func {}(_ size: Int, in builder: inout FlatBufferBuilder)",
                    NAMER.prefixed("start_vector_of", &name)
                ),
                |w| {
                    w.line(&format!(
                        "builder.startVector(size * MemoryLayout<{ty}>.size, elementSize: \
                         MemoryLayout<{ty}>.alignment)"
                    ));
                },
            );
        }
        let absent = if is_required(field) {
            ""
        } else {
            " = Offset()"
        };
        Ok(format!("{name}{label} {name}: Offset{absent}"))
    }

    /// Sorting and binary search of vectors of a keyed table.
    ///
    /// Strings are compared as unsigned UTF-8 bytes, like every other
    /// FlatBuffers writer; the runtime's `Table.compare` is signed and traps
    /// on non-ASCII keys.
    fn key_functions(
        &mut self,
        obj: &ResolvedObject,
        key: &ResolvedField,
    ) -> Result<(), CodeGenError> {
        let access = access(has_attribute(obj.attributes.as_ref(), "private"));
        let name = object_name(obj);
        let FieldNames {
            name: field,
            ty,
            shape,
        } = self.names(key)?;
        let offset = vtable_offset(key)?;
        let is_string = shape.is_string();
        let is_enum = shape.value().enum_def(self.schema).is_some();
        let stored = scalar_type(shape.value().base);

        self.w.line(&format!(
            "{access} static func {}(offsets:[Offset], {FBB}) -> Offset {{",
            NAMER.prefixed("sort_vector_of", &obj.name)
        ));
        self.w.indent();
        self.w.line(&format!(
            "let keys = offsets.map {{ offset -> {} in",
            if is_string { "[UInt8]" } else { stored }
        ));
        self.w.indent();
        self.w.line(&format!(
            "let position = Table.offset(Int32(offset.o), vOffset: {offset}, fbb: &fbb)"
        ));
        if is_string {
            self.w
                .line("let start = position + fbb.read(def: Int32.self, position: Int(position))");
            self.w
                .line("let count = fbb.read(def: Int32.self, position: Int(start))");
            self.w.line(
                "return (0..<count).map { fbb.read(def: UInt8.self, position: Int(start + 4 + $0)) }",
            );
        } else {
            self.w.line(&format!(
                "return fbb.read(def: {stored}.self, position: Int(position))"
            ));
        }
        self.w.dedent();
        self.w.line("}");
        let less = if is_string {
            "$0.0.lexicographicallyPrecedes($1.0)"
        } else {
            "$0.0 < $1.0"
        };
        self.w.line(&format!(
            "let off = zip(keys, offsets).sorted {{ {less} }}.map {{ $0.1 }}"
        ));
        self.w.line("return fbb.createVector(ofOffsets: off)");
        self.w.dedent();
        self.w.line("}");

        self.w.line(&format!(
            "fileprivate static func lookupByKey(vector: Int32, key: {ty}, fbb: ByteBuffer) -> \
             {name}? {{"
        ));
        self.w.indent();
        if is_string {
            self.w.line("let key = key.utf8.map { $0 }");
        } else if is_enum {
            self.w.line("let key = key.rawValue");
        }
        self.w
            .line("var span = fbb.read(def: Int32.self, position: Int(vector - 4))");
        self.w.line("var start: Int32 = 0");
        self.w.line("while span != 0 {");
        self.w.indent();
        self.w.line("var middle = span / 2");
        self.w
            .line("let tableOffset = Table.indirect(vector + 4 * (start + middle), fbb)");
        // The accessor also handles keys that a writer omitted as default.
        let (value, after, before) = if is_string {
            (
                format!("({name}(fbb, o: tableOffset).{field}SegmentArray as [UInt8]?) ?? []"),
                "key.lexicographicallyPrecedes(value)",
                "value.lexicographicallyPrecedes(key)",
            )
        } else {
            let raw = if is_enum { ".rawValue" } else { "" };
            (
                format!("{name}(fbb, o: tableOffset).{field}{raw}"),
                "value > key",
                "value < key",
            )
        };
        self.w.line(&format!("let value = {value}"));
        self.w.line(&format!("if {after} {{"));
        self.w.indent();
        self.w.line("span = middle");
        self.w.dedent();
        self.w.line(&format!("}} else if {before} {{"));
        self.w.indent();
        self.w.line("middle += 1");
        self.w.line("start += middle");
        self.w.line("span -= middle");
        self.w.dedent();
        self.w.line("} else {");
        self.w.indent();
        self.w.line(&format!("return {name}(fbb, o: tableOffset)"));
        self.w.dedent();
        self.w.line("}");
        self.w.dedent();
        self.w.line("}");
        self.w.line("return nil");
        self.w.dedent();
        self.w.line("}");
        Ok(())
    }

    fn table_verifier(
        &mut self,
        obj: &ResolvedObject,
        fields: &[&ResolvedField],
    ) -> Result<(), CodeGenError> {
        let access = access(has_attribute(obj.attributes.as_ref(), "private"));
        self.w.line(&format!("{} {{", verify_signature(access)));
        self.w.indent();
        self.w
            .line("var _v = try verifier.visitTable(at: position)");
        for field in fields.iter().filter(|f| !f.is_deprecated) {
            let FieldNames { name, ty, shape } = self.names(field)?;
            let value = shape.value();
            let required = is_required(field);
            if let Some(enum_def) = value.enum_def(self.schema) {
                if enum_def.is_union {
                    // Verified together with the union value.
                    continue;
                }
            }
            if value.is_union() {
                self.union_verifier(&name, shape, required)?;
                continue;
            }
            let element = if value.is_scalar() || value.is_struct() {
                ty.clone()
            } else {
                format!("ForwardOffset<{ty}>")
            };
            let verified = match shape {
                FieldShape::Single(_) => element,
                FieldShape::Vector(_) | FieldShape::Array(..) => {
                    format!("ForwardOffset<Vector<{element}, {ty}>>")
                }
            };
            self.w.line(&format!(
                "try _v.visit(field: VTOFFSET.{name}.p, fieldName: \"{name}\", required: \
                 {required}, type: {verified}.self)"
            ));
        }
        self.w.line("_v.finish()");
        self.w.dedent();
        self.w.line("}");
        Ok(())
    }

    fn union_verifier(
        &mut self,
        name: &str,
        shape: FieldShape,
        required: bool,
    ) -> Result<(), CodeGenError> {
        let union_def = shape.value().union_def(self.schema)?;
        let union_name = type_name(&union_def.name, union_def.namespace.as_ref());
        let visit = match shape {
            FieldShape::Single(_) => "visit",
            FieldShape::Vector(_) | FieldShape::Array(..) => "visitUnionVector",
        };
        self.w.line(&format!(
            "try _v.{visit}(unionKey: VTOFFSET.{name}Type.p, unionField: VTOFFSET.{name}.p, \
             unionKeyName: \"{name}Type\", fieldName: \"{name}\", required: {required}, \
             completion: {{ (verifier, key: {union_name}, pos) in"
        ));
        self.w.indent();
        self.w.line("switch key {");
        for member in enum_members(union_def) {
            self.w.line(&format!("case .{}:", variant_name(&member)));
            self.w.indent();
            match union_member(member.def)? {
                None => self.w.line("break // NOTE - SWIFT doesnt support none"),
                Some(value) => {
                    let ty = self.value_type(value)?;
                    let verified = if value.is_struct() {
                        ty.clone()
                    } else {
                        format!("ForwardOffset<{ty}>")
                    };
                    self.w.line(&format!(
                        "try {verified}.verify(&verifier, at: pos, of: {ty}.self)"
                    ));
                }
            }
            self.w.dedent();
        }
        self.w.line("}");
        self.w.dedent();
        self.w.line("})");
        Ok(())
    }
}

fn access(is_private: bool) -> &'static str {
    if is_private {
        "internal"
    } else {
        "public"
    }
}

fn verify_signature(access: &str) -> String {
    format!(
        "{access} static func verify<T>(_ verifier: inout Verifier, at position: Int, of type: \
         T.Type) throws where T: Verifiable"
    )
}

/// `Name` in namespace `A.B` is `A_B_Name`.
fn type_name(name: &str, namespace: Option<&Namespace>) -> String {
    let mut out = String::new();
    for part in namespace_parts(namespace) {
        out.push_str(&NAMER.escape(part));
        out.push('_');
    }
    out.push_str(&NAMER.escape(name));
    out
}

fn object_name(obj: &ResolvedObject) -> String {
    type_name(&obj.name, obj.namespace.as_ref())
}

/// Upstream `LegacySwiftVariant`: names that start with an upper-case letter
/// are lower-cased as a whole.
fn variant_name(value: &EnumMember<'_>) -> String {
    let starts_upper = value.name.starts_with(|c: char| c.is_ascii_uppercase());
    let name = if starts_upper {
        value.name.to_ascii_lowercase()
    } else {
        value.name.clone()
    };
    NAMER.escape(&idl_model::lower_camel_from_snake(&name))
}

fn scalar_type(base: BaseType) -> &'static str {
    match base {
        BaseType::BASE_TYPE_BOOL => "Bool",
        BaseType::BASE_TYPE_BYTE => "Int8",
        BaseType::BASE_TYPE_SHORT => "Int16",
        BaseType::BASE_TYPE_U_SHORT => "UInt16",
        BaseType::BASE_TYPE_INT => "Int32",
        BaseType::BASE_TYPE_U_INT => "UInt32",
        BaseType::BASE_TYPE_LONG => "Int64",
        BaseType::BASE_TYPE_U_LONG => "UInt64",
        BaseType::BASE_TYPE_FLOAT => "Float32",
        BaseType::BASE_TYPE_DOUBLE => "Double",
        BaseType::BASE_TYPE_NONE | BaseType::BASE_TYPE_U_TYPE | BaseType::BASE_TYPE_U_BYTE => {
            "UInt8"
        }
        BaseType::BASE_TYPE_STRING
        | BaseType::BASE_TYPE_VECTOR
        | BaseType::BASE_TYPE_TABLE
        | BaseType::BASE_TYPE_UNION
        | BaseType::BASE_TYPE_ARRAY
        | BaseType::BASE_TYPE_VECTOR64
        | BaseType::BASE_TYPE_STRUCT => "UOffset",
    }
}

fn string_literal(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
