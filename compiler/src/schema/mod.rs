pub mod buf_reader;
pub mod resolved;

use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

// ---------------------------------------------------------------------------
// BaseType enum
// ---------------------------------------------------------------------------

/// FlatBuffers base types matching the official `reflection.fbs` enum.
///
/// Discriminant values match the official spec exactly (None=0 through Vector64=18).
/// `TABLE` and `STRUCT` are internal-only variants (both map to `Obj=15` in the
/// binary schema); use `to_reflection_byte()` for wire-format serialization.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[repr(u8)]
#[allow(non_camel_case_types)]
pub enum BaseType {
    #[default]
    BASE_TYPE_NONE = 0,
    BASE_TYPE_U_TYPE = 1,
    BASE_TYPE_BOOL = 2,
    BASE_TYPE_BYTE = 3,
    BASE_TYPE_U_BYTE = 4,
    BASE_TYPE_SHORT = 5,
    BASE_TYPE_U_SHORT = 6,
    BASE_TYPE_INT = 7,
    BASE_TYPE_U_INT = 8,
    BASE_TYPE_LONG = 9,
    BASE_TYPE_U_LONG = 10,
    BASE_TYPE_FLOAT = 11,
    BASE_TYPE_DOUBLE = 12,
    BASE_TYPE_STRING = 13,
    BASE_TYPE_VECTOR = 14,
    /// Tables in the internal representation. Maps to `Obj` (15) in reflection.fbs.
    BASE_TYPE_TABLE = 15,
    BASE_TYPE_UNION = 16,
    BASE_TYPE_ARRAY = 17,
    BASE_TYPE_VECTOR64 = 18,
    /// Structs in the internal representation. Maps to `Obj` (15) in reflection.fbs.
    /// Uses an internal-only discriminant value (not part of the official spec).
    BASE_TYPE_STRUCT = 100,
}

impl BaseType {
    /// Convert to the official reflection.fbs byte value.
    /// Maps both `TABLE` and `STRUCT` to `Obj` (15).
    pub fn to_reflection_byte(self) -> u8 {
        match self {
            BaseType::BASE_TYPE_STRUCT => 15, // Obj
            _ => self as u8,
        }
    }

    /// Returns true if this is a scalar type (including bool and u_type).
    pub fn is_scalar(self) -> bool {
        matches!(
            self,
            Self::BASE_TYPE_BOOL
                | Self::BASE_TYPE_BYTE
                | Self::BASE_TYPE_U_BYTE
                | Self::BASE_TYPE_SHORT
                | Self::BASE_TYPE_U_SHORT
                | Self::BASE_TYPE_INT
                | Self::BASE_TYPE_U_INT
                | Self::BASE_TYPE_LONG
                | Self::BASE_TYPE_U_LONG
                | Self::BASE_TYPE_FLOAT
                | Self::BASE_TYPE_DOUBLE
                | Self::BASE_TYPE_U_TYPE
        )
    }

    /// The type of the field with the member of a union, if this is the
    /// underlying type of the union.
    pub(crate) fn of_union_type_field(self) -> Self {
        match self {
            Self::BASE_TYPE_U_BYTE => Self::BASE_TYPE_U_TYPE,
            underlying => underlying,
        }
    }

    /// Returns the wire-format byte size for every base type whose size is
    /// statically known.  Returns `None` for `TABLE` and `ARRAY` whose sizes
    /// depend on context.
    ///
    /// This is the **single canonical source** for type-to-size mapping.
    /// Scalar types return their natural size; offset types (`STRING`,
    /// `VECTOR`, `STRUCT`, `UNION`) return their offset width (4 bytes for
    /// `uoffset_t`); `VECTOR64` returns 8.
    pub fn byte_size(self) -> Option<u32> {
        match self {
            Self::BASE_TYPE_NONE
            | Self::BASE_TYPE_BOOL
            | Self::BASE_TYPE_BYTE
            | Self::BASE_TYPE_U_BYTE
            | Self::BASE_TYPE_U_TYPE => Some(1),
            Self::BASE_TYPE_SHORT | Self::BASE_TYPE_U_SHORT => Some(2),
            Self::BASE_TYPE_INT | Self::BASE_TYPE_U_INT | Self::BASE_TYPE_FLOAT => Some(4),
            Self::BASE_TYPE_LONG | Self::BASE_TYPE_U_LONG | Self::BASE_TYPE_DOUBLE => Some(8),
            // Offset types: 4 bytes (uoffset_t)
            Self::BASE_TYPE_STRING
            | Self::BASE_TYPE_VECTOR
            | Self::BASE_TYPE_STRUCT
            | Self::BASE_TYPE_UNION => Some(4),
            Self::BASE_TYPE_VECTOR64 => Some(8),
            // Context-dependent
            Self::BASE_TYPE_TABLE | Self::BASE_TYPE_ARRAY => None,
        }
    }

    /// Returns the byte size of a scalar type, or 0 for non-scalar types.
    ///
    /// Delegates to [`Self::byte_size()`] but returns `usize` and maps
    /// non-scalar types to 0 for backward compatibility.
    pub fn scalar_byte_size(self) -> usize {
        if self.is_scalar() {
            self.byte_size().unwrap_or(0) as usize
        } else {
            0
        }
    }

    /// Convert from the official reflection.fbs byte value.
    /// Maps `Obj` (15) to `BASE_TYPE_TABLE`; the caller must disambiguate
    /// TABLE vs STRUCT using the referenced object's `is_struct` flag.
    pub fn from_reflection_byte(b: u8) -> Option<Self> {
        match b {
            0 => Some(Self::BASE_TYPE_NONE),
            1 => Some(Self::BASE_TYPE_U_TYPE),
            2 => Some(Self::BASE_TYPE_BOOL),
            3 => Some(Self::BASE_TYPE_BYTE),
            4 => Some(Self::BASE_TYPE_U_BYTE),
            5 => Some(Self::BASE_TYPE_SHORT),
            6 => Some(Self::BASE_TYPE_U_SHORT),
            7 => Some(Self::BASE_TYPE_INT),
            8 => Some(Self::BASE_TYPE_U_INT),
            9 => Some(Self::BASE_TYPE_LONG),
            10 => Some(Self::BASE_TYPE_U_LONG),
            11 => Some(Self::BASE_TYPE_FLOAT),
            12 => Some(Self::BASE_TYPE_DOUBLE),
            13 => Some(Self::BASE_TYPE_STRING),
            14 => Some(Self::BASE_TYPE_VECTOR),
            15 => Some(Self::BASE_TYPE_TABLE), // Obj; caller resolves TABLE vs STRUCT
            16 => Some(Self::BASE_TYPE_UNION),
            17 => Some(Self::BASE_TYPE_ARRAY),
            18 => Some(Self::BASE_TYPE_VECTOR64),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// Span (source location)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Span {
    /// Shared, since every declaration in a file has it.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_file",
        deserialize_with = "deserialize_file"
    )]
    pub file: Option<Arc<str>>,
    pub line: u32,
    pub col: u32,
}

impl Span {
    pub fn new(file: Option<impl Into<Arc<str>>>, line: u32, col: u32) -> Self {
        Self {
            file: file.map(Into::into),
            line,
            col,
        }
    }
}

fn serialize_file<S: Serializer>(
    file: &Option<Arc<str>>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    file.as_deref().serialize(serializer)
}

fn deserialize_file<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Arc<str>>, D::Error> {
    let file = Option::<String>::deserialize(deserializer)?;
    Ok(file.map(Into::into))
}

// ---------------------------------------------------------------------------
// Namespace
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Namespace {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
}

// ---------------------------------------------------------------------------
// Type
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Type {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_type: Option<BaseType>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_size: Option<u32>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub element_size: Option<u32>,

    #[serde(rename = "element", skip_serializing_if = "Option::is_none")]
    pub element_type: Option<BaseType>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub index: Option<i32>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub fixed_length: Option<u32>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub unresolved_name: Option<String>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub span: Option<Span>,
}

// ---------------------------------------------------------------------------
// KeyValue (was attributes::Entry in proto)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct KeyValue {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

// ---------------------------------------------------------------------------
// Attributes
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Attributes {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub entries: Vec<KeyValue>,
}

impl Attributes {
    /// Returns `true` if an attribute with the given key exists.
    pub fn has(&self, key: &str) -> bool {
        self.entries.iter().any(|e| e.key.as_deref() == Some(key))
    }

    /// Returns the value of the attribute with the given key, or `None` if
    /// the key is not present or has no value.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|e| e.key.as_deref() == Some(key))
            .and_then(|e| e.value.as_deref())
    }
}

/// The text of an attribute value, which has quotes if it is a string.
pub fn unquoted(value: &str) -> &str {
    let inner = value.strip_prefix('"').and_then(|v| v.strip_suffix('"'));
    inner.unwrap_or(value)
}

// ---------------------------------------------------------------------------
// Documentation
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Documentation {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<String>,
}

// ---------------------------------------------------------------------------
// EnumVal
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct EnumVal {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<i64>,

    /// The value as written, until the analyzer has checked it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unresolved_value: Option<String>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub union_type: Option<Type>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub documentation: Option<Documentation>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub attributes: Option<Attributes>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub span: Option<Span>,
}

// ---------------------------------------------------------------------------
// Enum (covers both enums and unions)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Enum {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,

    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<EnumVal>,

    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_union: bool,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub underlying_type: Option<Type>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub attributes: Option<Attributes>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub documentation: Option<Documentation>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub declaration_file: Option<String>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub namespace: Option<Namespace>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub span: Option<Span>,
}

// ---------------------------------------------------------------------------
// Field
// ---------------------------------------------------------------------------

/// What the default of a field is written as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DefaultKind {
    Identifier,
    String,
    /// A string of ASCII characters without escapes.
    PlainString,
    Integer,
    Float,
    /// `[]`
    EmptyVector,
}

/// The default of a field as written, such as `sin(rad(30))`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DefaultValue {
    pub kind: DefaultKind,
    /// The text of the token, with a sign. A string has no quotes or escapes.
    pub text: String,
    /// The functions around it, starting with the outer one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub functions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Field {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,

    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub type_: Option<Type>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<u32>,

    /// The default as written, until the analyzer has checked it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unresolved_default: Option<DefaultValue>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<u32>,

    #[serde(skip_serializing_if = "Option::is_none")]
    /// Integer default. A `ulong` above `i64::MAX` is stored as the `i64` with
    /// the same bits.
    pub default_integer: Option<i64>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_real: Option<f64>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_string: Option<String>,

    /// The default of a float as written in the schema, such as `1.50`. Some
    /// target languages repeat it instead of formatting the value.
    #[serde(skip)]
    pub default_float_text: Option<String>,

    #[serde(
        rename = "deprecated",
        default,
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub is_deprecated: bool,

    #[serde(
        rename = "required",
        default,
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub is_required: bool,

    #[serde(rename = "key", default, skip_serializing_if = "std::ops::Not::not")]
    pub is_key: bool,

    #[serde(
        rename = "optional",
        default,
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub is_optional: bool,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub attributes: Option<Attributes>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub documentation: Option<Documentation>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub padding: Option<u32>,

    #[serde(
        rename = "offset64",
        default,
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub is_offset_64: bool,

    /// Index into `Schema.objects` for the root type in the attribute
    /// `nested_flatbuffer`. Set by the analyzer.
    #[serde(skip)]
    pub nested_table: Option<usize>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub span: Option<Span>,
}

// ---------------------------------------------------------------------------
// Object (tables and structs)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Object {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,

    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<Field>,

    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_struct: bool,

    #[serde(rename = "minalign", skip_serializing_if = "Option::is_none")]
    pub min_align: Option<i32>,

    #[serde(rename = "bytesize", skip_serializing_if = "Option::is_none")]
    pub byte_size: Option<i32>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub attributes: Option<Attributes>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub documentation: Option<Documentation>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub declaration_file: Option<String>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub namespace: Option<Namespace>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub span: Option<Span>,
}

impl Object {
    pub fn set_namespace(&mut self, ns: Namespace) {
        self.namespace = Some(ns);
    }
}

// ---------------------------------------------------------------------------
// RpcCall
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct RpcCall {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,

    /// Index into `Schema.objects` for the request type (table).
    /// Set by the analyzer after resolving the type name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_index: Option<i32>,

    /// Index into `Schema.objects` for the response type (table).
    /// Set by the analyzer after resolving the type name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response_index: Option<i32>,

    /// Stub Object used only during parsing to carry the unresolved type name.
    /// After analysis, use `request_index` to look up the actual Object.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request: Option<Object>,

    /// Stub Object used only during parsing to carry the unresolved type name.
    /// After analysis, use `response_index` to look up the actual Object.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response: Option<Object>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub attributes: Option<Attributes>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub documentation: Option<Documentation>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub span: Option<Span>,
}

// ---------------------------------------------------------------------------
// Service
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Service {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,

    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub calls: Vec<RpcCall>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub attributes: Option<Attributes>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub documentation: Option<Documentation>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub declaration_file: Option<String>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub namespace: Option<Namespace>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub span: Option<Span>,
}

// ---------------------------------------------------------------------------
// AdvancedFeatures
// ---------------------------------------------------------------------------

/// Bit flags indicating which advanced schema features are used.
/// Matches the official `reflection.fbs` definition:
/// `enum AdvancedFeatures : ulong (bit_flags)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AdvancedFeatures(pub u64);

impl AdvancedFeatures {
    pub const ADVANCED_ARRAY_FEATURES: u64 = 1;
    pub const ADVANCED_UNION_FEATURES: u64 = 2;
    pub const OPTIONAL_SCALARS: u64 = 4;
    pub const DEFAULT_VECTORS_AND_STRINGS: u64 = 8;

    pub fn set(&mut self, flag: u64) {
        self.0 |= flag;
    }

    pub fn has(self, flag: u64) -> bool {
        self.0 & flag != 0
    }
}

// ---------------------------------------------------------------------------
// SchemaFile
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct SchemaFile {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filename: Option<String>,

    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub included_filenames: Vec<String>,

    /// The `include` statements as written, parallel to `included_filenames`.
    #[serde(skip)]
    pub include_statements: Vec<String>,

    /// The `native_include` statements, which only C++ uses.
    #[serde(skip)]
    pub native_includes: Vec<String>,

    /// The path under which the file was opened: the command-line argument, or
    /// a search directory joined with the `include` statement.
    #[serde(skip)]
    pub opened_path: String,

    /// The namespace at the end of the file.
    #[serde(skip)]
    pub last_namespace: Option<Namespace>,

    /// The `namespace` statements of the file, except for `namespace;`.
    #[serde(skip)]
    pub namespaces: Vec<String>,

    /// Only for the file that was compiled: the `include` statements that led
    /// to all files that it includes, directly or not. The order is that of
    /// upstream, which sorts them by a hash of the name and the contents.
    #[serde(skip)]
    pub all_includes: Vec<String>,
}

// ---------------------------------------------------------------------------
// Schema (top-level)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Schema {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub objects: Vec<Object>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub enums: Vec<Enum>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_ident: Option<String>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_ext: Option<String>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub root_table: Option<Object>,

    /// Index into `objects` for the root table. Preferred over `root_table`
    /// because `root_table` is a deep clone that can go stale after layout
    /// computation mutates the objects in-place.
    #[serde(skip)]
    pub root_table_index: Option<usize>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub services: Vec<Service>,

    #[serde(default)]
    pub advanced_features: AdvancedFeatures,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fbs_files: Vec<SchemaFile>,

    /// The names in `attribute` statements.
    #[serde(skip)]
    pub declared_attributes: Vec<String>,
}
