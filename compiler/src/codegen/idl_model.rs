//! Language-neutral view of the resolved schema, shared by the Swift, Java and
//! Kotlin generators.
//!
//! Those three generators follow the naming and layout rules of the upstream
//! C++ `flatc`, so the helpers here mirror the upstream `Namer` and type
//! predicates instead of the Rust/TypeScript conventions in `type_map`.

use std::collections::{HashMap, HashSet};

use crate::schema::resolved::{
    ResolvedEnum, ResolvedEnumVal, ResolvedField, ResolvedObject, ResolvedSchema,
};
use crate::schema::{Attributes, BaseType, Namespace};

use crate::codegen::{field_id, CodeGenError};

// ---------------------------------------------------------------------------
// Names
// ---------------------------------------------------------------------------

/// Upstream `CamelToSnake`.
fn camel_to_snake(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 4);
    let mut prev: Option<char> = None;
    for c in input.chars() {
        if let Some(prev) = prev {
            let word_start = !c.is_ascii_lowercase()
                && c != '_'
                && (prev.is_ascii_lowercase() || (prev.is_ascii_digit() && !c.is_ascii_digit()));
            if word_start {
                out.push('_');
            }
        }
        out.push(c.to_ascii_lowercase());
        prev = Some(c);
    }
    out
}

/// Upstream `ToCamelCase`: a leading or trailing underscore is preserved.
fn snake_to_camel(input: &str, upper_first: bool) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    let mut first = true;
    while let Some(c) = chars.next() {
        if first {
            first = false;
            if c == '_' {
                out.push(c);
                if let Some(next) = chars.next_if(char::is_ascii_alphabetic) {
                    out.push(next.to_ascii_uppercase());
                }
            } else if upper_first {
                out.push(c.to_ascii_uppercase());
            } else {
                out.push(c.to_ascii_lowercase());
            }
        } else if c == '_' {
            match chars.next() {
                Some(next) => out.push(next.to_ascii_uppercase()),
                None => out.push('_'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Whether keywords are escaped before or after the case conversion.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum EscapeOrder {
    BeforeCase,
    AfterCase,
}

/// Keyword escaping and case conversion rules of one target language.
pub(crate) struct Namer {
    pub keywords: &'static [&'static str],
    pub order: EscapeOrder,
}

impl Namer {
    pub fn escape(&self, name: &str) -> String {
        if self.keywords.contains(&name) {
            format!("{name}_")
        } else {
            name.to_string()
        }
    }

    /// Field, variable and method names: lowerCamel.
    pub fn lower_camel(&self, name: &str) -> String {
        match self.order {
            EscapeOrder::BeforeCase => snake_to_camel(&camel_to_snake(&self.escape(name)), false),
            EscapeOrder::AfterCase => self.escape(&snake_to_camel(&camel_to_snake(name), false)),
        }
    }

    pub fn field(&self, field: &ResolvedField) -> String {
        self.lower_camel(&field.name)
    }
}

/// Namespace components, outermost first.
pub(crate) fn namespace_parts(namespace: Option<&Namespace>) -> Vec<&str> {
    namespace
        .and_then(|n| n.namespace.as_deref())
        .filter(|n| !n.is_empty())
        .map(|n| n.split('.').collect())
        .unwrap_or_default()
}

pub(crate) fn has_attribute(attributes: Option<&Attributes>, name: &str) -> bool {
    attributes.is_some_and(|a| a.has(name))
}

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

/// A single (non-sequence) value type.
#[derive(Clone, Copy)]
pub(crate) struct ValueType {
    pub base: BaseType,
    index: Option<usize>,
}

impl ValueType {
    pub fn is_scalar(self) -> bool {
        self.base.is_scalar()
    }

    pub fn is_bool(self) -> bool {
        self.base == BaseType::BASE_TYPE_BOOL
    }

    pub fn is_string(self) -> bool {
        self.base == BaseType::BASE_TYPE_STRING
    }

    pub fn is_struct(self) -> bool {
        self.base == BaseType::BASE_TYPE_STRUCT
    }

    pub fn is_table(self) -> bool {
        self.base == BaseType::BASE_TYPE_TABLE
    }

    pub fn is_object(self) -> bool {
        self.is_struct() || self.is_table()
    }

    pub fn is_union(self) -> bool {
        self.base == BaseType::BASE_TYPE_UNION
    }

    /// The enum this scalar is typed as. Union discriminators count as enums.
    pub fn enum_def(self, schema: &ResolvedSchema) -> Option<&ResolvedEnum> {
        if self.is_scalar() {
            self.index.map(|i| &schema.enums[i])
        } else {
            None
        }
    }

    /// The table or struct this value refers to.
    pub fn object(self, schema: &ResolvedSchema) -> Result<&ResolvedObject, CodeGenError> {
        self.index
            .filter(|_| self.is_object())
            .map(|i| &schema.objects[i])
            .ok_or_else(|| CodeGenError::Internal("value type is not a table or struct".into()))
    }
}

/// The shape of a field: one value, a vector, or a fixed-length array.
#[derive(Clone, Copy)]
pub(crate) enum FieldShape {
    Single(ValueType),
    Vector(ValueType),
    Array(ValueType),
}

impl FieldShape {
    pub fn of(field: &ResolvedField) -> Result<Self, CodeGenError> {
        let ty = &field.type_;
        let index = ty
            .index
            .map(|i| {
                usize::try_from(i).map_err(|_| {
                    CodeGenError::Internal(format!(
                        "field '{}' has negative type index {i}",
                        field.name
                    ))
                })
            })
            .transpose()?;
        let element = || {
            ty.element_type
                .map(|base| ValueType { base, index })
                .ok_or_else(|| {
                    CodeGenError::Internal(format!("field '{}' has no element type", field.name))
                })
        };
        match ty.base_type {
            BaseType::BASE_TYPE_VECTOR => Ok(Self::Vector(element()?)),
            BaseType::BASE_TYPE_ARRAY => Ok(Self::Array(element()?)),
            base => Ok(Self::Single(ValueType { base, index })),
        }
    }

    /// The value itself, or the element of a vector or array.
    pub fn value(self) -> ValueType {
        match self {
            Self::Single(v) | Self::Vector(v) | Self::Array(v) => v,
        }
    }

    pub fn is_scalar(self) -> bool {
        matches!(self, Self::Single(v) if v.is_scalar())
    }
}

// ---------------------------------------------------------------------------
// Fields
// ---------------------------------------------------------------------------

/// Fields in wire order: by ID for tables, by declaration for structs.
pub(crate) fn wire_fields(obj: &ResolvedObject) -> Result<Vec<&ResolvedField>, CodeGenError> {
    let mut fields: Vec<&ResolvedField> = obj.fields.iter().collect();
    if !obj.is_struct {
        for field in &fields {
            field_id(field)?;
        }
        fields.sort_by_key(|f| f.id);
    }
    Ok(fields)
}

pub(crate) fn is_key(field: &ResolvedField) -> bool {
    field.is_key || has_attribute(field.attributes.as_ref(), "key")
}

/// Position of a table field in the vtable.
pub(crate) fn vtable_offset(field: &ResolvedField) -> Result<usize, CodeGenError> {
    Ok(4 + 2 * field_id(field)? as usize)
}

/// A scalar declared `= null`.
pub(crate) fn is_optional_scalar(field: &ResolvedField) -> bool {
    field.type_.base_type.is_scalar() && field.is_optional
}

/// Integer default. `u64` values above `i64::MAX` are stored wrapped.
pub(crate) fn default_integer(field: &ResolvedField) -> i64 {
    field.default_integer.unwrap_or(0)
}

/// Decimal text of a finite float, always with a fraction or exponent.
pub(crate) fn real_text(value: f64) -> String {
    format!("{value:?}")
}

/// The index of the table named by the `nested_flatbuffer` attribute of a
/// field of `namespace.table`.
pub(crate) fn nested_table_index(
    schema: &ResolvedSchema,
    table: &str,
    namespace: &str,
    field: &ResolvedField,
) -> Result<Option<usize>, CodeGenError> {
    if let Some(index) = field
        .nested_table
        .filter(|index| *index < schema.objects.len())
    {
        return Ok(Some(index));
    }
    let Some(name) = field
        .attributes
        .as_ref()
        .and_then(|a| a.get("nested_flatbuffer"))
    else {
        return Ok(None);
    };
    let name = crate::schema::unquoted(name);
    schema
        .find_table_in_scope(name, namespace)
        .map(Some)
        .ok_or_else(|| {
            CodeGenError::Unsupported(format!(
                "field '{table}.{}': nested_flatbuffer type '{name}' is not a known table",
                field.name
            ))
        })
}

// ---------------------------------------------------------------------------
// Enums
// ---------------------------------------------------------------------------

/// One enum value, or one member of a union.
pub(crate) struct EnumMember<'a> {
    /// Union members given as a qualified type have `_` instead of `.`.
    pub name: String,
    /// `u64` values above `i64::MAX` are wrapped.
    pub value: i64,
    pub def: &'a ResolvedEnumVal,
}

/// Enum members sorted by value, then by name, as upstream stores them.
pub(crate) fn enum_members(enum_def: &ResolvedEnum) -> Vec<EnumMember<'_>> {
    let mut members: Vec<_> = enum_def
        .values
        .iter()
        .map(|def| EnumMember {
            name: def.name.replace('.', "_"),
            value: def.value,
            def,
        })
        .collect();
    if enum_def.underlying_type.base_type == BaseType::BASE_TYPE_U_LONG {
        members.sort_by(|a, b| (a.value as u64, &a.def.name).cmp(&(b.value as u64, &b.def.name)));
    } else {
        members.sort_by(|a, b| (a.value, &a.def.name).cmp(&(b.value, &b.def.name)));
    }
    members
}

// ---------------------------------------------------------------------------
// Unsupported schema features
// ---------------------------------------------------------------------------

/// What a target language can represent, beyond the common subset.
pub(crate) struct Capabilities {
    pub language: &'static str,
    /// Defaults other than "absent" for strings and vectors.
    pub string_and_vector_defaults: bool,
    /// Type names that would hide a class the generated code refers to.
    pub reserved_types: &'static [&'static str],
    /// Whether a type outside any namespace can be used from inside one.
    pub global_types_from_namespaces: bool,
}

/// Reject schemas for which the generated code would be wrong or would not
/// compile, instead of silently dropping the feature.
pub(crate) fn check_supported(
    schema: &ResolvedSchema,
    filter: &Option<HashSet<String>>,
    namer: &Namer,
    capabilities: &Capabilities,
) -> Result<(), CodeGenError> {
    let language = capabilities.language;
    let check_type_name = |name: &str| {
        if capabilities.reserved_types.contains(&name) {
            return Err(CodeGenError::Unsupported(format!(
                "type '{name}' has the same name as a class used by the generated {language} code"
            )));
        }
        Ok(())
    };
    for enum_def in &schema.enums {
        if crate::codegen::should_generate(enum_def.declaration_file.as_deref(), filter) {
            check_type_name(&enum_def.name)?;
        }
    }
    for obj in &schema.objects {
        if !crate::codegen::should_generate(obj.declaration_file.as_deref(), filter) {
            continue;
        }
        check_type_name(&obj.name)?;
        let mut names: HashMap<String, &str> = HashMap::new();
        for field in &obj.fields {
            if field.is_deprecated {
                continue;
            }
            let path = format!("field '{}.{}'", obj.fully_qualified_name(), field.name);
            if let Some(other) = names.insert(namer.field(field), &field.name) {
                return Err(CodeGenError::Unsupported(format!(
                    "{path} and field '{other}' have the same {language} name '{}'",
                    namer.field(field)
                )));
            }
            if field.is_offset_64
                || has_attribute(field.attributes.as_ref(), "offset64")
                || has_attribute(field.attributes.as_ref(), "vector64")
            {
                return Err(CodeGenError::Unsupported(format!(
                    "{path}: 64-bit offsets are not supported for {language}"
                )));
            }
            let shape = FieldShape::of(field)?;
            if shape.value().is_object() && !capabilities.global_types_from_namespaces {
                let target = shape.value().object(schema)?;
                if namespace_parts(target.namespace.as_ref()).is_empty()
                    && !namespace_parts(obj.namespace.as_ref()).is_empty()
                {
                    return Err(CodeGenError::Unsupported(format!(
                        "{path}: {language} cannot use type '{}' from inside a namespace, \
                         because it has no namespace itself",
                        target.name
                    )));
                }
            }
            if !shape.is_scalar()
                && field.default_string.is_some()
                && !capabilities.string_and_vector_defaults
            {
                return Err(CodeGenError::Unsupported(format!(
                    "{path}: default values for strings and vectors are not supported for {language}"
                )));
            }
            if !obj.is_struct && is_key(field) {
                let supported = match shape {
                    FieldShape::Single(v) => (v.is_scalar() && !v.is_bool()) || v.is_string(),
                    FieldShape::Vector(_) | FieldShape::Array(_) => false,
                };
                if !supported {
                    return Err(CodeGenError::Unsupported(format!(
                        "{path}: only numeric, enum and string keys are supported for {language}"
                    )));
                }
            }
        }
    }
    Ok(())
}

/// Declared services, which only `--grpc` generates code for.
pub(crate) fn service_warnings(
    schema: &ResolvedSchema,
    filter: &Option<HashSet<String>>,
) -> Vec<String> {
    schema
        .services
        .iter()
        .filter(|s| crate::codegen::should_generate(s.declaration_file.as_deref(), filter))
        .map(|s| {
            format!(
                "rpc_service '{}': only its message types are generated",
                s.name
            )
        })
        .collect()
}

/// Union members the JVM accessors cannot return, as they are not tables.
pub(crate) fn union_warnings(
    schema: &ResolvedSchema,
    filter: &Option<HashSet<String>>,
) -> Vec<String> {
    let mut warnings = Vec::new();
    for union_def in schema.enums.iter().filter(|e| e.is_union) {
        if !crate::codegen::should_generate(union_def.declaration_file.as_deref(), filter) {
            continue;
        }
        for member in &union_def.values {
            let base = member.union_type.as_ref().map(|t| t.base_type);
            if matches!(
                base,
                Some(BaseType::BASE_TYPE_STRUCT | BaseType::BASE_TYPE_STRING)
            ) {
                warnings.push(format!(
                    "union member '{}.{}' is not a table: it can be written, but the generated \
                     accessor cannot read it",
                    union_def.name, member.name
                ));
            }
        }
    }
    warnings
}

/// Keys that the Kotlin Multiplatform code, which is that of upstream, sorts
/// differently than the other languages or does not find, without any error.
pub(crate) fn multiplatform_key_warnings(
    schema: &ResolvedSchema,
    filter: &Option<HashSet<String>>,
) -> Vec<String> {
    let mut warnings = Vec::new();
    for obj in schema.objects.iter().filter(|obj| !obj.is_struct) {
        if !crate::codegen::should_generate(obj.declaration_file.as_deref(), filter) {
            continue;
        }
        for field in obj.fields.iter().filter(|field| is_key(field)) {
            let path = format!("field '{}.{}'", obj.fully_qualified_name(), field.name);
            let base = field.type_.base_type;
            let misplaced = match base {
                // The runtime compares signed bytes.
                BaseType::BASE_TYPE_STRING => Some("with bytes above 0x7F"),
                // The code subtracts and converts the result to `Int`.
                BaseType::BASE_TYPE_INT
                | BaseType::BASE_TYPE_U_INT
                | BaseType::BASE_TYPE_LONG
                | BaseType::BASE_TYPE_U_LONG => Some("that are 2^31 or more apart"),
                BaseType::BASE_TYPE_FLOAT | BaseType::BASE_TYPE_DOUBLE => Some("less than 1 apart"),
                _ => None,
            };
            if let Some(keys) = misplaced {
                warnings.push(format!(
                    "{path}: keys {keys} are sorted differently than in other languages, and a \
                     lookup may not find them"
                ));
            }
            if base != BaseType::BASE_TYPE_STRING {
                warnings.push(format!(
                    "{path}: a lookup does not find an entry whose key is the default and was \
                     left out by its writer"
                ));
            }
        }
    }
    warnings
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMER: Namer = Namer {
        keywords: &["object", "func"],
        order: EscapeOrder::AfterCase,
    };

    #[test]
    fn lower_camel_matches_upstream_case_conversion() {
        // Arrange
        let cases = [
            ("testhashs32_fnv1", "testhashs32Fnv1"),
            ("just_i8", "justI8"),
            ("HP", "hp"),
            ("fooBAR", "fooBar"),
            ("_leading", "_Leading"),
            ("trailing_", "trailing_"),
            ("func", "func_"),
        ];

        for (input, expected) in cases {
            // Act
            let actual = NAMER.lower_camel(input);

            // Assert
            assert_eq!(actual, expected, "input {input}");
        }
    }
}
