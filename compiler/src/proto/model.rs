//! What the parser collects for the writer: the parts of upstream's `StructDef`,
//! `EnumDef` and `Namespace` (Apache-2.0) that a `.proto` file can fill.

use std::collections::{BTreeMap, HashMap};

/// Indices into the lists of [`Declarations`].
pub(super) type NamespaceId = usize;
pub(super) type TableId = usize;
pub(super) type EnumId = usize;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Namespace {
    pub components: Vec<String>,
    /// How many of the last components are names of messages.
    pub from_table: usize,
}

impl Namespace {
    pub fn qualify(&self, name: &str) -> String {
        self.qualify_with(name, self.components.len())
    }

    /// `name` in the first `count` components.
    pub fn qualify_with(&self, name: &str, count: usize) -> String {
        let mut parts: Vec<&str> = self
            .components
            .iter()
            .take(count)
            .map(String::as_str)
            .collect();
        parts.push(name);
        parts.join(".")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BaseType {
    Bool,
    Byte,
    UByte,
    Short,
    UShort,
    Int,
    UInt,
    Long,
    ULong,
    Float,
    Double,
    String,
    /// A table, or a name that was not declared yet.
    Table,
    Union,
    /// The type field of a union, which upstream also gives to a field whose
    /// union is declared after it.
    UnionType,
}

impl BaseType {
    pub fn is_float(self) -> bool {
        matches!(self, Self::Float | Self::Double)
    }

    pub fn is_scalar(self) -> bool {
        !matches!(self, Self::String | Self::Table | Self::Union)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Bool => "bool",
            Self::Byte => "byte",
            Self::UByte => "ubyte",
            Self::Short => "short",
            Self::UShort => "ushort",
            Self::Int => "int",
            Self::UInt => "uint",
            Self::Long => "long",
            Self::ULong => "ulong",
            Self::Float => "float",
            Self::Double => "double",
            Self::String => "string",
            Self::Table => "table",
            Self::Union => "union",
            // Has no name in a schema.
            Self::UnionType => "",
        }
    }
}

impl From<BaseType> for flatc_rs_schema::BaseType {
    fn from(base_type: BaseType) -> Self {
        match base_type {
            BaseType::Bool => Self::BASE_TYPE_BOOL,
            BaseType::Byte => Self::BASE_TYPE_BYTE,
            BaseType::UByte => Self::BASE_TYPE_U_BYTE,
            BaseType::Short => Self::BASE_TYPE_SHORT,
            BaseType::UShort => Self::BASE_TYPE_U_SHORT,
            BaseType::Int => Self::BASE_TYPE_INT,
            BaseType::UInt => Self::BASE_TYPE_U_INT,
            BaseType::Long => Self::BASE_TYPE_LONG,
            BaseType::ULong => Self::BASE_TYPE_U_LONG,
            BaseType::Float => Self::BASE_TYPE_FLOAT,
            BaseType::Double => Self::BASE_TYPE_DOUBLE,
            BaseType::String => Self::BASE_TYPE_STRING,
            BaseType::Table => Self::BASE_TYPE_TABLE,
            BaseType::Union => Self::BASE_TYPE_UNION,
            BaseType::UnionType => Self::BASE_TYPE_U_TYPE,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Type {
    /// For a vector, the type of its elements.
    pub base: BaseType,
    pub is_vector: bool,
    pub table: Option<TableId>,
    pub enumeration: Option<EnumId>,
}

impl Type {
    pub fn new(base: BaseType) -> Self {
        Self {
            base,
            is_vector: false,
            table: None,
            enumeration: None,
        }
    }

    pub fn table(table: TableId) -> Self {
        Self {
            table: Some(table),
            ..Self::new(BaseType::Table)
        }
    }

    pub fn into_vector(self) -> Self {
        Self {
            is_vector: true,
            ..self
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct Field {
    pub name: String,
    pub ty: Type,
    pub comment: Vec<String>,
    /// The default value, `0` unless given.
    pub constant: String,
    /// The proto field id: empty for a `oneof`, `None` for the fields of a map
    /// entry.
    pub id: Option<String>,
    pub required: bool,
    pub key: bool,
}

#[derive(Debug, Clone, Default)]
pub(super) struct Table {
    pub name: String,
    pub namespace: NamespaceId,
    pub comment: Vec<String>,
    pub fields: Vec<Field>,
    pub reserved_ids: Vec<ReservedIds>,
    /// Used, but not declared so far.
    pub is_undeclared: bool,
    /// Where an undeclared table was used first.
    pub first_use: String,
    /// How often the name was looked up; only kept to find uses of an enum
    /// that cannot be corrected.
    pub uses: usize,
    pub is_imported: bool,
}

/// An inclusive range of reserved field ids.
pub(super) type ReservedIds = std::ops::RangeInclusive<u16>;

#[derive(Debug, Clone)]
pub(super) struct EnumValue {
    pub name: String,
    pub value: i64,
    /// The type of a union member.
    pub ty: Option<Type>,
    pub comment: Vec<String>,
}

#[derive(Debug, Clone)]
pub(super) struct Enumeration {
    pub name: String,
    pub namespace: NamespaceId,
    pub is_union: bool,
    pub comment: Vec<String>,
    pub values: Vec<EnumValue>,
    pub is_imported: bool,
}

#[derive(Debug, Clone, Default)]
pub(super) struct Declarations {
    /// The first one is the global namespace.
    pub namespaces: Vec<Namespace>,
    pub tables: Vec<Table>,
    /// The tables in the order of their declaration.
    pub table_order: Vec<TableId>,
    pub table_names: HashMap<String, TableId>,
    pub enums: Vec<Enumeration>,
    pub enum_names: HashMap<String, EnumId>,
    /// The parsed files by the hash of their name and content, which is the
    /// order of upstream's include statements. The value is the name in the
    /// import, or empty for the main file.
    pub files: BTreeMap<u64, String>,
}

impl Declarations {
    pub fn enum_mut(&mut self, id: EnumId) -> &mut Enumeration {
        &mut self.enums[id]
    }
}
