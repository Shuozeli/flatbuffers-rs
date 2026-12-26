//! Names, types and default values.

use super::super::base::FloatConstants;
use super::super::model::{BaseType, EnumDef, EnumVal, FieldDef, StructDef, Type};
use super::super::options::{CaseStyle, IdlOptions};
use super::super::text::{convert_snake, Case};
use super::{wrap, wrap_name, CppStandard, Generator, Text};
use crate::codegen::CodeGenError;

const KEYWORDS: &[&str] = &[
    "alignas",
    "alignof",
    "and",
    "and_eq",
    "asm",
    "atomic_cancel",
    "atomic_commit",
    "atomic_noexcept",
    "auto",
    "bitand",
    "bitor",
    "bool",
    "break",
    "case",
    "catch",
    "char",
    "char16_t",
    "char32_t",
    "class",
    "compl",
    "concept",
    "const",
    "constexpr",
    "const_cast",
    "continue",
    "co_await",
    "co_return",
    "co_yield",
    "decltype",
    "default",
    "delete",
    "do",
    "double",
    "dynamic_cast",
    "else",
    "enum",
    "explicit",
    "export",
    "extern",
    "false",
    "float",
    "for",
    "friend",
    "goto",
    "if",
    "import",
    "inline",
    "int",
    "long",
    "module",
    "mutable",
    "namespace",
    "new",
    "noexcept",
    "not",
    "not_eq",
    "nullptr",
    "operator",
    "or",
    "or_eq",
    "private",
    "protected",
    "public",
    "register",
    "reinterpret_cast",
    "requires",
    "return",
    "short",
    "signed",
    "sizeof",
    "static",
    "static_assert",
    "static_cast",
    "struct",
    "switch",
    "synchronized",
    "template",
    "this",
    "thread_local",
    "throw",
    "true",
    "try",
    "typedef",
    "typeid",
    "typename",
    "union",
    "unsigned",
    "using",
    "virtual",
    "void",
    "volatile",
    "wchar_t",
    "while",
    "xor",
    "xor_eq",
];

const UNION_TYPE_SUFFIX: &str = "_type";

const FLOATS: FloatConstants = FloatConstants::Typed {
    double_prefix: "std::numeric_limits<double>::",
    single_prefix: "std::numeric_limits<float>::",
    nan: "quiet_NaN()",
    pos_inf: "infinity()",
    neg_inf: "",
};

pub(super) fn escape(name: &str) -> String {
    if KEYWORDS.contains(&name) {
        format!("{name}_")
    } else {
        name.to_string()
    }
}

/// An integer literal with the suffix of its type.
pub(super) fn number(value: &str, base_type: BaseType) -> String {
    match (base_type, value) {
        (BaseType::Int, "-2147483648") => "(-2147483647 - 1)".to_string(),
        (BaseType::Long, "-9223372036854775808") => "(-9223372036854775807LL - 1LL)".to_string(),
        (BaseType::ULong | BaseType::Long, "0") => value.to_string(),
        (BaseType::ULong, _) => format!("{value}ULL"),
        (BaseType::Long, _) => format!("{value}LL"),
        _ => value.to_string(),
    }
}

/// The object API type of a table called `name`. Structs have none and keep
/// their name.
pub(super) fn native_name(name: &str, def: &StructDef, opts: &IdlOptions) -> String {
    if def.fixed {
        return name.to_string();
    }
    match def.def.attributes.lookup("native_type") {
        Some(native_type) => native_type.to_string(),
        None => format!("{}{name}{}", opts.object_prefix, opts.object_suffix),
    }
}

pub(super) fn is_pointer_vector(generator: &Generator<'_>, field: &FieldDef) -> bool {
    generator.idl.is_vector_of_table(&field.ty) && !field.native_inline
}

/// `name` without the `_type` at its end.
pub(super) fn strip_union_type(name: &str) -> &str {
    name.len()
        .checked_sub(UNION_TYPE_SUFFIX.len())
        .and_then(|end| name.get(..end))
        .unwrap_or_default()
}

impl<'a> Generator<'a> {
    /// The table or struct that `ty` must refer to.
    pub(super) fn struct_of(&self, ty: &Type) -> Result<&'a StructDef, CodeGenError> {
        self.idl.type_struct(ty).ok_or_else(|| {
            CodeGenError::Internal("a struct type without a declaration".to_string())
        })
    }

    /// The enum or union that `ty` must refer to.
    pub(super) fn enum_of(&self, ty: &Type) -> Result<&'a EnumDef, CodeGenError> {
        self.idl
            .type_enum(ty)
            .ok_or_else(|| CodeGenError::Internal("a union type without a declaration".to_string()))
    }

    pub(super) fn field_name(&self, field: &FieldDef) -> String {
        let case = match self.opts.cpp_object_api_field_case_style {
            CaseStyle::Unchanged => return escape(field.name()),
            CaseStyle::Upper => Case::UpperCamel,
            CaseStyle::Lower => Case::LowerCamel,
        };
        // The suffix of a union discriminator keeps its case.
        if field.ty.base_type == BaseType::UType
            || (field.ty.is_vector() && field.ty.element == BaseType::UType)
        {
            let name = convert_snake(strip_union_type(field.name()), case);
            escape(&(name + UNION_TYPE_SUFFIX))
        } else {
            escape(&convert_snake(field.name(), case))
        }
    }

    /// The accessor of the discriminator of a union field.
    pub(super) fn union_type_name(&self, field: &FieldDef) -> String {
        escape(&(self.field_name(field) + UNION_TYPE_SUFFIX))
    }

    pub(super) fn type_has_key(&self, ty: &Type) -> bool {
        ty.base_type == BaseType::Struct
            && self
                .idl
                .type_struct(ty)
                .is_some_and(|def| def.fields.iter().any(|field| field.key))
    }

    /// Whether vectors of this element type have the enum as their type.
    pub(super) fn element_user_facing(&self, ty: &Type) -> bool {
        (self.scoped_enums || (self.std >= CppStandard::Cpp17 && self.only_fixed_enums))
            && ty.is_enum()
    }

    pub(super) fn type_basic(&self, ty: &Type, user_facing: bool) -> String {
        let enum_def = self.idl.type_enum(ty);
        if user_facing {
            if let Some(def) = enum_def {
                return wrap(&def.def);
            }
            if ty.base_type.is_bool() {
                return "bool".to_string();
            }
        }
        match enum_def {
            Some(def) if ty.base_type == BaseType::UType => def.underlying_type.base_type,
            _ => ty.base_type,
        }
        .cpp_type()
        .to_string()
    }

    /// What a pointer to this type points to.
    pub(super) fn type_pointer(&self, ty: &Type) -> Text {
        Ok(match ty.base_type {
            BaseType::String => "::flatbuffers::String".to_string(),
            BaseType::Vector | BaseType::Vector64 => {
                let element = ty.vector_type();
                let name =
                    self.type_wire(&element, "", self.element_user_facing(&element), false)?;
                let width = if ty.base_type == BaseType::Vector64 {
                    "64"
                } else {
                    ""
                };
                format!("::flatbuffers::Vector{width}<{name}>")
            }
            BaseType::Struct => wrap(&self.struct_of(ty)?.def),
            _ => "void".to_string(),
        })
    }

    /// The type of a value given to a builder.
    pub(super) fn type_wire(
        &self,
        ty: &Type,
        postfix: &str,
        user_facing: bool,
        offset64: bool,
    ) -> Text {
        if ty.base_type.is_scalar() {
            return Ok(self.type_basic(ty, user_facing) + postfix);
        }
        let name = self.type_pointer(ty)?;
        Ok(if self.idl.is_struct(ty) {
            format!("const {name} *")
        } else {
            let width = if offset64 { "64" } else { "" };
            format!("::flatbuffers::Offset{width}<{name}>{postfix}")
        })
    }

    /// The wire type of the elements of a vector field.
    pub(super) fn element_wire(&self, field: &FieldDef) -> Text {
        let element = field.ty.vector_type();
        let user_facing = self.element_user_facing(&element);
        self.type_wire(&element, "", user_facing, field.offset64)
    }

    /// The type with the size of the value inside a table.
    pub(super) fn type_size(&self, ty: &Type) -> Text {
        if ty.base_type.is_scalar() {
            Ok(self.type_basic(ty, false))
        } else if self.idl.is_struct(ty) {
            self.type_pointer(ty)
        } else {
            Ok("::flatbuffers::uoffset_t".to_string())
        }
    }

    /// The type of a value read from a buffer.
    pub(super) fn type_get(
        &self,
        ty: &Type,
        after_basic: &str,
        before_pointer: &str,
        after_pointer: &str,
        user_facing: bool,
    ) -> Text {
        if ty.base_type.is_scalar() {
            return Ok(self.type_basic(ty, user_facing) + after_basic);
        }
        let name = if ty.is_array() {
            let element = ty.vector_type();
            if element.is_enum() && !self.only_fixed_enums {
                return Err(CodeGenError::Unsupported(
                    "arrays of enums need --scoped-enums in C++".to_string(),
                ));
            }
            if element.base_type.is_scalar() {
                self.type_basic(&element, user_facing)
            } else {
                self.type_pointer(&element)?
            }
        } else {
            self.type_pointer(ty)?
        };
        Ok(format!("{before_pointer}{name}{after_pointer}"))
    }

    /// The span type of the constructor argument for an array.
    pub(super) fn type_span(&self, ty: &Type) -> Text {
        let element = ty.vector_type();
        let name = if element.base_type.is_scalar() {
            self.type_basic(&element, element.is_enum())
        } else {
            wrap(&self.struct_of(&element)?.def)
        };
        Ok(format!(
            "::flatbuffers::span<const {name}, {}> ",
            ty.fixed_length
        ))
    }

    pub(super) fn optional_type(&self, ty: &Type) -> String {
        format!("::flatbuffers::Optional<{}>", self.type_basic(ty, true))
    }

    pub(super) fn wrapped_native_name(&self, def: &StructDef) -> String {
        if def.def.attributes.has("native_type") && !def.fixed {
            return self.native_name(def);
        }
        wrap_name(&def.def.namespace, &self.native_name(def))
    }

    pub(super) fn ptr_type<'b>(&'b self, field: Option<&'b FieldDef>) -> &'b str {
        field
            .and_then(|field| field.def.attributes.lookup("cpp_ptr_type"))
            .unwrap_or(&self.opts.cpp_object_api_pointer_type)
    }

    pub(super) fn native_string(&self, field: &FieldDef) -> String {
        let name = field
            .def
            .attributes
            .lookup("cpp_str_type")
            .unwrap_or(&self.opts.cpp_object_api_string_type);
        if name.is_empty() {
            "std::string".to_string()
        } else {
            name.to_string()
        }
    }

    /// Whether strings are made from a pointer and a length.
    pub(super) fn flexible_string_constructor(&self, field: &FieldDef) -> bool {
        (field.def.attributes.has("cpp_str_flex_ctor")
            || self.opts.cpp_object_api_string_flexible_constructor)
            && self.native_string(field) != "std::string"
    }

    /// The owning pointer to `name`; empty for a raw pointer when it is used
    /// as a constructor.
    pub(super) fn native_ptr(
        &self,
        name: &str,
        field: Option<&FieldDef>,
        is_constructor: bool,
    ) -> String {
        match self.ptr_type(field) {
            "naked" if is_constructor => String::new(),
            "naked" => format!("{name} *"),
            "default_ptr_type" => format!("{}<{name}>", self.opts.cpp_object_api_pointer_type),
            pointer => format!("{pointer}<{name}>"),
        }
    }

    /// How the raw pointer is taken from an owning one.
    pub(super) fn ptr_get<'b>(&'b self, field: &'b FieldDef) -> &'b str {
        match field.def.attributes.lookup("cpp_ptr_type_get") {
            Some(get) => get,
            None if self.ptr_type(Some(field)) == "naked" => "",
            None => ".get()",
        }
    }

    /// The type of a member of the object API.
    pub(super) fn type_native(
        &self,
        ty: &Type,
        in_vector: bool,
        field: &FieldDef,
        for_copy: bool,
    ) -> Text {
        Ok(match ty.base_type {
            BaseType::String => self.native_string(field),
            BaseType::Vector | BaseType::Vector64 => {
                let element = self.type_native(&ty.vector_type(), true, field, false)?;
                let allocator = self
                    .idl
                    .type_struct(ty)
                    .and_then(|def| def.def.attributes.lookup("native_custom_alloc"));
                match allocator {
                    Some(allocator) => {
                        format!("std::vector<{element},{allocator}<{element}>>")
                    }
                    None => format!("std::vector<{element}>"),
                }
            }
            BaseType::Struct => {
                let def = self.struct_of(ty)?;
                if def.fixed {
                    let name = match def.def.attributes.lookup("native_type") {
                        Some(native_type) => native_type.to_string(),
                        None => wrap(&def.def),
                    };
                    if in_vector || field.native_inline || for_copy {
                        name
                    } else {
                        self.native_ptr(&name, Some(field), false)
                    }
                } else {
                    let name = self.wrapped_native_name(def);
                    if for_copy || field.native_inline {
                        name
                    } else {
                        self.native_ptr(&name, Some(field), false)
                    }
                }
            }
            BaseType::Union => wrap(&self.enum_of(ty)?.def) + "Union",
            _ if field.is_scalar_optional() => self.optional_type(ty),
            _ => self.type_basic(ty, true),
        })
    }

    /// The declared name of an enum member.
    pub(super) fn enum_val_decl(&self, def: &EnumDef, val: &str) -> String {
        if self.prefixed_enums {
            format!("{}_{val}", escape(def.name()))
        } else {
            val.to_string()
        }
    }

    /// An enum member used in an expression.
    pub(super) fn enum_val_use(&self, def: &EnumDef, val: &EnumVal) -> String {
        let name = escape(&val.name);
        if self.scoped_enums {
            format!("{}::{name}", escape(def.name()))
        } else {
            self.enum_val_decl(def, &name)
        }
    }

    /// The type of a union member, or its object API type.
    pub(super) fn union_element(&self, val: &EnumVal, native: bool) -> Text {
        match val.union_type.base_type {
            BaseType::Struct => {
                let element = self.struct_of(&val.union_type)?;
                let name = if native {
                    native_name(element.name(), element, self.opts)
                } else {
                    element.name().to_string()
                };
                Ok(wrap_name(&element.def.namespace, &name))
            }
            BaseType::String if native => Ok("std::string".to_string()),
            BaseType::String => Ok("::flatbuffers::String".to_string()),
            // `NONE`, which upstream only expects as the first member. After a
            // negative discriminator the generated code does not compile.
            _ => Ok(escape(&val.name)),
        }
    }

    /// Convert between the wire type and the type that users see. `from_wire`
    /// tells the direction.
    pub(super) fn underlying_cast(&self, field: &FieldDef, from_wire: bool, value: &str) -> String {
        let base_type = field.ty.base_type;
        if from_wire && base_type.is_bool() {
            format!("{value} != 0")
        } else if (field.ty.enum_def.is_some() && base_type.is_scalar()) || base_type.is_bool() {
            format!(
                "static_cast<{}>({value})",
                self.type_basic(&field.ty, from_wire)
            )
        } else {
            value.to_string()
        }
    }

    /// The name of the vtable offset of a field.
    pub(super) fn offset_name(&self, field: &FieldDef) -> String {
        format!("VT_{}", self.field_name(field).to_ascii_uppercase())
    }

    pub(super) fn default_constant(&self, field: &FieldDef) -> Text {
        if field.ty.base_type.is_float() {
            FLOATS.generate(field)
        } else {
            Ok(number(&field.constant, field.ty.base_type))
        }
    }

    /// The default of a parameter, or of a member if `is_member`.
    pub(super) fn default_value(&self, field: &FieldDef, is_member: bool) -> Text {
        let ty = &field.ty;
        if field.is_scalar_optional() {
            return Ok("::flatbuffers::nullopt".to_string());
        }
        if let Some(def) = self.idl.type_enum(ty).filter(|_| ty.base_type.is_scalar()) {
            return Ok(match def.find_by_value(&field.constant) {
                Some(val) => wrap_name(&def.def.namespace, &self.enum_val_use(def, val)),
                None => self.underlying_cast(field, true, &number(&field.constant, ty.base_type)),
            });
        }
        let text = if ty.base_type.is_bool() {
            if field.constant == "0" {
                "false"
            } else {
                "true"
            }
        } else if field.def.attributes.has("cpp_type") {
            match (is_member, self.ptr_type(Some(field))) {
                (true, "naked") => "nullptr",
                (true, _) => "",
                (false, _) => "0",
            }
        } else if (ty.is_vector() && field.constant == "[]")
            || (ty.is_string() && field.constant != "0")
        {
            "0"
        } else if self.idl.is_struct(ty) && field.constant == "0" {
            "nullptr"
        } else {
            return self.default_constant(field);
        };
        Ok(text.to_string())
    }

    /// The statement that aligns a vector field with `force_align`.
    pub(super) fn vector_force_align(
        &self,
        field: &FieldDef,
        size: &str,
    ) -> Result<Option<String>, CodeGenError> {
        let align = field
            .def
            .attributes
            .lookup("force_align")
            .map_or(1, leading_number);
        if align <= 1 {
            return Ok(None);
        }
        let element = field.ty.vector_type();
        let name = if self.idl.is_struct(&element) {
            wrap(&self.struct_of(&element)?.def)
        } else {
            self.type_wire(&element, "", false, field.offset64)?
        };
        let width = if field.offset64 { "64" } else { "" };
        Ok(Some(format!(
            "_fbb.ForceVectorAlignment{width}({size}, sizeof({name}), {align});"
        )))
    }

    /// The table in a `nested_flatbuffer` field.
    pub(super) fn nested_flatbuffer_name(&self, field: &FieldDef) -> Option<String> {
        let nested = field.def.attributes.lookup("nested_flatbuffer")?;
        let is_qualified = self
            .idl
            .structs
            .iter()
            .any(|def| def.def.fully_qualified_name() == nested);
        let name = nested.replace('.', "::");
        Some(if is_qualified {
            name
        } else {
            wrap_name(&self.idl.current_namespace, &name)
        })
    }
}

/// `atoi`
fn leading_number(text: &str) -> i32 {
    let text = text.trim_start();
    let end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    text[..end].parse().unwrap_or(0)
}

/// A C++ string literal with the given text. Characters outside of ASCII are
/// written like upstream does, except where that is no valid C++: control
/// characters, characters above U+FFFF, and trigraphs.
pub(super) fn string_literal(text: &str) -> String {
    let mut out = String::from("\"");
    let mut previous = '\0';
    for c in text.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '?' if previous == '?' => out.push_str("\\?"),
            ' '..='~' => out.push(c),
            '\0'..='\u{9f}' => {
                let mut bytes = [0; 4];
                for byte in c.encode_utf8(&mut bytes).bytes() {
                    out.push_str(&format!("\\{byte:03o}"));
                }
            }
            '\u{a0}'..='\u{ffff}' => out.push_str(&format!("\\u{:04X}", u32::from(c))),
            _ => out.push_str(&format!("\\U{:08X}", u32::from(c))),
        }
        previous = c;
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::string_literal;

    #[test]
    fn string_literals_are_escaped() {
        // Arrange
        let text = "a\"b\\c\n\u{1}2\u{85}\u{e9}\u{1f600}??/";

        // Act
        let literal = string_literal(text);

        // Assert
        assert_eq!(literal, r#""a\"b\\c\n\0012\302\205\u00E9\U0001F600?\?/""#);
    }
}
