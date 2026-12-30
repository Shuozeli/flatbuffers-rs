//! The resolved schema in the shape of upstream's `idl.h`.
//!
//! Names follow upstream (`StructDef` covers tables and structs, `EnumDef`
//! enums and unions). Where upstream has pointers, there are ids that
//! [`Idl::struct_def`] and [`Idl::enum_def`] resolve.

use crate::schema::resolved::{
    ResolvedEnum, ResolvedField, ResolvedObject, ResolvedSchema, ResolvedService, ResolvedType,
};
use crate::schema::{Attributes, BaseType as SchemaBaseType, Documentation, Namespace};

use super::base::parse_float;
use super::options::IdlOptions;
use super::Language;
use crate::codegen::idl_model;
use crate::codegen::CodeGenError;

/// Upstream `BaseType`. Tables are `Struct`, too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum BaseType {
    None,
    UType,
    Bool,
    Char,
    UChar,
    Short,
    UShort,
    Int,
    UInt,
    Long,
    ULong,
    Float,
    Double,
    String,
    Vector,
    Struct,
    Union,
    Array,
    Vector64,
}

/// One row of upstream's `FLATBUFFERS_GEN_TYPES`.
struct TypeNames {
    cpp: &'static str,
    java: &'static str,
    go: &'static str,
    net: &'static str,
    python: &'static str,
    kotlin: &'static str,
    rust: &'static str,
}

macro_rules! names {
    ($cpp:literal, $java:literal, $go:literal, $net:literal, $python:literal, $kotlin:literal, $rust:literal) => {
        TypeNames {
            cpp: $cpp,
            java: $java,
            go: $go,
            net: $net,
            python: $python,
            kotlin: $kotlin,
            rust: $rust,
        }
    };
}

impl BaseType {
    fn names(self) -> TypeNames {
        match self {
            Self::None => names!("uint8_t", "byte", "byte", "byte", "uint8", "UByte", "u8"),
            Self::UType => names!("uint8_t", "byte", "byte", "byte", "uint8", "UByte", "u8"),
            Self::Bool => names!("uint8_t", "boolean", "bool", "bool", "bool", "Boolean", "bool"),
            Self::Char => names!("int8_t", "byte", "int8", "sbyte", "int8", "Byte", "i8"),
            Self::UChar => names!("uint8_t", "byte", "byte", "byte", "uint8", "UByte", "u8"),
            Self::Short => names!("int16_t", "short", "int16", "short", "int16", "Short", "i16"),
            Self::UShort => {
                names!("uint16_t", "short", "uint16", "ushort", "uint16", "UShort", "u16")
            }
            Self::Int => names!("int32_t", "int", "int32", "int", "int32", "Int", "i32"),
            Self::UInt => names!("uint32_t", "int", "uint32", "uint", "uint32", "UInt", "u32"),
            Self::Long => names!("int64_t", "long", "int64", "long", "int64", "Long", "i64"),
            Self::ULong => {
                names!("uint64_t", "long", "uint64", "ulong", "uint64", "ULong", "u64")
            }
            Self::Float => {
                names!("float", "float", "float32", "float", "float32", "Float", "f32")
            }
            Self::Double => {
                names!("double", "double", "float64", "double", "float64", "Double", "f64")
            }
            Self::String => {
                names!(
                    "Offset<void>",
                    "int",
                    "int",
                    "StringOffset",
                    "int",
                    "Int",
                    "unused"
                )
            }
            Self::Vector => names!(
                "Offset<void>",
                "int",
                "int",
                "VectorOffset",
                "int",
                "Int",
                "unused"
            ),
            Self::Vector64 => {
                names!(
                    "Offset64<void>",
                    "int",
                    "int",
                    "VectorOffset",
                    "int",
                    "Int",
                    "unused"
                )
            }
            Self::Struct | Self::Union => {
                names!("Offset<void>", "int", "int", "int", "int", "Int", "unused")
            }
            Self::Array => names!("int", "int", "int", "int", "int", "Int", "unused"),
        }
    }

    /// The C++ type (`StringOf`).
    pub fn cpp_type(self) -> &'static str {
        self.names().cpp
    }

    pub fn java_type(self) -> &'static str {
        self.names().java
    }

    pub fn go_type(self) -> &'static str {
        self.names().go
    }

    pub fn net_type(self) -> &'static str {
        self.names().net
    }

    pub fn python_type(self) -> &'static str {
        self.names().python
    }

    pub fn kotlin_type(self) -> &'static str {
        self.names().kotlin
    }

    pub fn rust_type(self) -> &'static str {
        self.names().rust
    }

    pub fn is_scalar(self) -> bool {
        (Self::UType..=Self::Double).contains(&self)
    }

    pub fn is_integer(self) -> bool {
        (Self::UType..=Self::ULong).contains(&self)
    }

    pub fn is_float(self) -> bool {
        matches!(self, Self::Float | Self::Double)
    }

    pub fn is_bool(self) -> bool {
        self == Self::Bool
    }

    pub fn is_one_byte(self) -> bool {
        (Self::UType..=Self::UChar).contains(&self)
    }

    pub fn is_unsigned(self) -> bool {
        matches!(
            self,
            Self::UType | Self::UChar | Self::UShort | Self::UInt | Self::ULong
        )
    }

    pub fn is_vector(self) -> bool {
        matches!(self, Self::Vector | Self::Vector64)
    }

    /// Size inside a table, vector or struct (`SizeOf`).
    pub fn size_of(self) -> usize {
        match self {
            Self::None | Self::UType | Self::Bool | Self::Char | Self::UChar => 1,
            Self::Short | Self::UShort => 2,
            Self::Long | Self::ULong | Self::Double | Self::Vector64 => 8,
            Self::Int
            | Self::UInt
            | Self::Float
            | Self::String
            | Self::Vector
            | Self::Struct
            | Self::Union
            | Self::Array => 4,
        }
    }

    fn from_schema(base_type: SchemaBaseType) -> Self {
        match base_type {
            SchemaBaseType::BASE_TYPE_NONE => Self::None,
            SchemaBaseType::BASE_TYPE_U_TYPE => Self::UType,
            SchemaBaseType::BASE_TYPE_BOOL => Self::Bool,
            SchemaBaseType::BASE_TYPE_BYTE => Self::Char,
            SchemaBaseType::BASE_TYPE_U_BYTE => Self::UChar,
            SchemaBaseType::BASE_TYPE_SHORT => Self::Short,
            SchemaBaseType::BASE_TYPE_U_SHORT => Self::UShort,
            SchemaBaseType::BASE_TYPE_INT => Self::Int,
            SchemaBaseType::BASE_TYPE_U_INT => Self::UInt,
            SchemaBaseType::BASE_TYPE_LONG => Self::Long,
            SchemaBaseType::BASE_TYPE_U_LONG => Self::ULong,
            SchemaBaseType::BASE_TYPE_FLOAT => Self::Float,
            SchemaBaseType::BASE_TYPE_DOUBLE => Self::Double,
            SchemaBaseType::BASE_TYPE_STRING => Self::String,
            SchemaBaseType::BASE_TYPE_VECTOR => Self::Vector,
            SchemaBaseType::BASE_TYPE_TABLE | SchemaBaseType::BASE_TYPE_STRUCT => Self::Struct,
            SchemaBaseType::BASE_TYPE_UNION => Self::Union,
            SchemaBaseType::BASE_TYPE_ARRAY => Self::Array,
            SchemaBaseType::BASE_TYPE_VECTOR64 => Self::Vector64,
        }
    }
}

/// Index into [`Idl::structs`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) struct StructId(pub usize);

/// Index into [`Idl::enums`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) struct EnumId(pub usize);

/// Upstream `Type`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Type {
    pub base_type: BaseType,
    /// Set for vectors and arrays, else `None`.
    pub element: BaseType,
    pub struct_def: Option<StructId>,
    /// Set for unions, union discriminators and enums.
    pub enum_def: Option<EnumId>,
    /// Set for arrays, else 0.
    pub fixed_length: u32,
}

impl Type {
    pub const NONE: Self = Self::scalar(BaseType::None);

    pub const fn scalar(base_type: BaseType) -> Self {
        Self {
            base_type,
            element: BaseType::None,
            struct_def: None,
            enum_def: None,
            fixed_length: 0,
        }
    }

    /// The type of the elements of a vector or an array.
    pub fn vector_type(&self) -> Self {
        Self {
            base_type: self.element,
            element: BaseType::None,
            ..*self
        }
    }

    pub fn is_string(&self) -> bool {
        self.base_type == BaseType::String
    }

    pub fn is_vector(&self) -> bool {
        self.base_type.is_vector()
    }

    pub fn is_array(&self) -> bool {
        self.base_type == BaseType::Array
    }

    /// A vector or an array.
    pub fn is_series(&self) -> bool {
        self.is_vector() || self.is_array()
    }

    /// Whether this is an integer typed as an enum or union discriminator.
    pub fn is_enum(&self) -> bool {
        self.enum_def.is_some() && self.base_type.is_integer()
    }

    fn from_schema(schema: &ResolvedSchema, ty: &ResolvedType) -> Result<Self, CodeGenError> {
        let base_type = BaseType::from_schema(ty.base_type);
        let element = match ty.element_type {
            Some(element)
                if matches!(
                    base_type,
                    BaseType::Vector | BaseType::Vector64 | BaseType::Array
                ) =>
            {
                BaseType::from_schema(element)
            }
            _ => BaseType::None,
        };
        let index = ty
            .index
            .map(usize::try_from)
            .transpose()
            .map_err(|_| CodeGenError::Internal("negative type index".to_string()))?;
        let single = if element == BaseType::None {
            base_type
        } else {
            element
        };
        let (struct_def, enum_def) = match index {
            Some(index) if single == BaseType::Struct => (Some(StructId(index)), None),
            Some(index) => (None, Some(EnumId(index))),
            None => (None, None),
        };
        if struct_def.is_some_and(|id| id.0 >= schema.objects.len())
            || enum_def.is_some_and(|id| id.0 >= schema.enums.len())
        {
            return Err(CodeGenError::Internal(
                "type index out of range".to_string(),
            ));
        }
        // Upstream has a special type for discriminators, whatever they are
        // stored as.
        let is_discriminator = |ty: BaseType| {
            ty.is_integer() && enum_def.is_some_and(|id| schema.enums[id.0].is_union)
        };
        let or_discriminator = |ty| {
            if is_discriminator(ty) {
                BaseType::UType
            } else {
                ty
            }
        };
        Ok(Self {
            base_type: or_discriminator(base_type),
            element: or_discriminator(element),
            struct_def,
            enum_def,
            fixed_length: ty.fixed_length.unwrap_or(0),
        })
    }
}

/// Attributes in declaration order. An attribute without a value has the
/// value `"0"`.
#[derive(Debug, Clone, Default)]
pub(super) struct AttributeTable {
    entries: Vec<(String, String)>,
}

impl AttributeTable {
    pub fn lookup(&self, name: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    pub fn has(&self, name: &str) -> bool {
        self.lookup(name).is_some()
    }

    fn new(attributes: Option<&Attributes>) -> Self {
        let entries = attributes
            .map(|attributes| {
                attributes
                    .entries
                    .iter()
                    .map(|entry| {
                        (
                            entry.key.clone().unwrap_or_default(),
                            entry
                                .value
                                .as_deref()
                                .map_or("0", crate::schema::unquoted)
                                .to_string(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self { entries }
    }
}

/// Upstream `Definition`: what all named declarations have in common.
#[derive(Debug, Clone)]
pub(super) struct Definition {
    pub name: String,
    pub doc_comment: Vec<String>,
    pub attributes: AttributeTable,
    /// Components of the namespace, outermost first.
    pub namespace: Vec<String>,
    /// No code is wanted, because the type comes from an included file.
    pub generated: bool,
    pub declaration_file: String,
}

impl Definition {
    fn new(
        name: &str,
        documentation: Option<&Documentation>,
        attributes: Option<&Attributes>,
        namespace: Option<&Namespace>,
        declaration_file: Option<&str>,
        options: &IdlOptions,
    ) -> Self {
        Self {
            name: name.to_string(),
            doc_comment: documentation
                .map(|documentation| documentation.lines.clone())
                .unwrap_or_default(),
            attributes: AttributeTable::new(attributes),
            namespace: idl_model::namespace_parts(namespace)
                .into_iter()
                .map(str::to_string)
                .collect(),
            generated: !crate::codegen::should_generate(declaration_file, &options.gen_only_files),
            declaration_file: declaration_file.unwrap_or_default().to_string(),
        }
    }

    /// `A.B.Name`
    pub fn fully_qualified_name(&self) -> String {
        let mut name = self.namespace.join(".");
        if !name.is_empty() {
            name.push('.');
        }
        name + &self.name
    }
}

/// Upstream `FieldDef::Presence`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Presence {
    Required,
    Optional,
    Default,
}

/// Upstream `FieldDef`, including its `Value`.
#[derive(Debug, Clone)]
pub(super) struct FieldDef {
    pub def: Definition,
    pub ty: Type,
    /// The default as text: a decimal number, `null` for an optional scalar,
    /// `[]` for an empty vector, the contents of a string, and else `0`.
    pub constant: String,
    /// A string with a default. `constant` cannot tell, since `0` is one too.
    pub has_default_string: bool,
    /// Position in the vtable of a table, or in the bytes of a struct.
    pub offset: usize,
    pub deprecated: bool,
    pub key: bool,
    pub shared: bool,
    pub native_inline: bool,
    pub flexbuffer: bool,
    pub offset64: bool,
    pub presence: Presence,
    pub nested_flatbuffer: Option<StructId>,
    /// Bytes to pad after this struct field.
    pub padding: usize,
}

impl FieldDef {
    pub fn name(&self) -> &str {
        &self.def.name
    }

    pub fn is_scalar(&self) -> bool {
        self.ty.base_type.is_scalar()
    }

    pub fn is_scalar_optional(&self) -> bool {
        self.is_scalar() && self.is_optional()
    }

    pub fn is_optional(&self) -> bool {
        self.presence == Presence::Optional
    }

    pub fn is_required(&self) -> bool {
        self.presence == Presence::Required
    }

    pub fn is_default(&self) -> bool {
        self.presence == Presence::Default
    }
}

/// Upstream `StructDef`: a table or a struct.
#[derive(Debug, Clone)]
pub(super) struct StructDef {
    pub def: Definition,
    /// By id in tables, by position in structs.
    pub fields: Vec<FieldDef>,
    /// A struct, not a table.
    pub fixed: bool,
    pub sortbysize: bool,
    pub has_key: bool,
    pub minalign: usize,
    pub bytesize: usize,
}

impl StructDef {
    pub fn name(&self) -> &str {
        &self.def.name
    }
}

/// Upstream `EnumVal`.
#[derive(Debug, Clone)]
pub(super) struct EnumVal {
    /// Union members given as a qualified type have `_` instead of `.`.
    pub name: String,
    pub doc_comment: Vec<String>,
    /// `NONE` for the first member of a union and for enums.
    pub union_type: Type,
    /// A `ulong` above `i64::MAX` is the `i64` with the same bits.
    pub value: i64,
}

impl EnumVal {
    pub fn as_u64(&self) -> u64 {
        self.value as u64
    }

    pub fn is_zero(&self) -> bool {
        self.value == 0
    }

    pub fn is_non_zero(&self) -> bool {
        !self.is_zero()
    }
}

/// Upstream `EnumDef`: an enum or a union.
#[derive(Debug, Clone)]
pub(super) struct EnumDef {
    pub def: Definition,
    pub is_union: bool,
    /// The same type is a member under two names.
    pub uses_multiple_type_instances: bool,
    pub underlying_type: Type,
    /// Sorted by value.
    pub vals: Vec<EnumVal>,
}

impl EnumDef {
    pub fn name(&self) -> &str {
        &self.def.name
    }

    /// The values without those that have the number of an earlier one, for
    /// tables that have one name for each number.
    pub fn distinct_vals(&self) -> impl Iterator<Item = &EnumVal> {
        let previous = std::iter::once(None).chain(self.vals.iter().map(Some));
        let pairs = previous.zip(&self.vals);
        pairs
            .filter(|(previous, val)| previous.is_none_or(|previous| previous.value != val.value))
            .map(|(_, val)| val)
    }

    /// The first value that has the number of another one.
    pub fn repeated_val(&self) -> Option<&EnumVal> {
        let mut pairs = self.vals.windows(2);
        pairs
            .find(|pair| pair[0].value == pair[1].value)
            .map(|pair| &pair[1])
    }

    fn is_u64(&self) -> bool {
        self.underlying_type.base_type == BaseType::ULong
    }

    pub fn min_value(&self) -> Option<&EnumVal> {
        self.vals.first()
    }

    pub fn max_value(&self) -> Option<&EnumVal> {
        self.vals.last()
    }

    /// Number of integer steps between two members.
    pub fn distance(&self, a: &EnumVal, b: &EnumVal) -> u64 {
        if self.is_u64() {
            a.as_u64().abs_diff(b.as_u64())
        } else {
            a.value.abs_diff(b.value)
        }
    }

    /// Number of integer steps from the smallest to the largest member.
    pub fn full_distance(&self) -> u64 {
        match (self.min_value(), self.max_value()) {
            (Some(min), Some(max)) => self.distance(min, max),
            _ => 0,
        }
    }

    pub fn reverse_lookup(&self, value: i64, skip_union_default: bool) -> Option<&EnumVal> {
        let skipped = usize::from(self.is_union && skip_union_default);
        self.vals
            .iter()
            .skip(skipped)
            .find(|val| val.value == value)
    }

    /// The member whose value is written as `constant`.
    pub fn find_by_value(&self, constant: &str) -> Option<&EnumVal> {
        let value = if self.is_u64() {
            constant.parse::<u64>().ok()? as i64
        } else {
            constant.parse::<i64>().ok()?
        };
        self.reverse_lookup(value, false)
    }

    pub fn lookup(&self, name: &str) -> Option<&EnumVal> {
        self.vals.iter().find(|val| val.name == name)
    }

    /// The value of a member as decimal text.
    pub fn value_text(&self, val: &EnumVal) -> String {
        self.integer_text(val.value)
    }

    /// All members of a `bit_flags` enum combined, as decimal text.
    pub fn all_flags(&self) -> String {
        self.integer_text(self.vals.iter().fold(0, |flags, val| flags | val.value))
    }

    fn integer_text(&self, value: i64) -> String {
        if self.is_u64() {
            (value as u64).to_string()
        } else {
            value.to_string()
        }
    }
}

/// Upstream `RPCCall`.
#[derive(Debug, Clone)]
pub(super) struct RpcCall {
    pub def: Definition,
    pub request: StructId,
    pub response: StructId,
}

/// Upstream `ServiceDef`.
#[derive(Debug, Clone)]
pub(super) struct ServiceDef {
    pub def: Definition,
    pub calls: Vec<RpcCall>,
}

/// Upstream `IncludedFile`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct IncludedFile {
    /// The path as written in the `include` statement.
    pub schema_name: String,
    /// The path of the file that was found.
    pub filename: String,
}

/// Upstream `Parser`, after parsing.
pub(super) struct Idl<'a> {
    pub opts: &'a IdlOptions,
    /// Name of the schema without directory and extension.
    pub file_name: &'a str,
    /// Path of the schema as given to the compiler (`file_being_parsed_`).
    pub input_path: String,
    /// The namespace at the end of the schema (`current_namespace_`).
    pub current_namespace: Vec<String>,
    /// The schema this model was made from.
    pub schema: &'a ResolvedSchema,
    /// In declaration order, included files first.
    pub structs: Vec<StructDef>,
    pub enums: Vec<EnumDef>,
    pub services: Vec<ServiceDef>,
    pub root_struct_def: Option<StructId>,
    /// Empty if not declared.
    pub file_identifier: String,
    pub file_extension: String,
    /// `native_include` statements of all files.
    pub native_included_files: Vec<String>,
    /// Files that the schema itself includes, sorted by path.
    pub included_files: Vec<IncludedFile>,
    /// The `include` statements that led to all other files, in upstream's
    /// order.
    pub all_includes: &'a [String],
    /// Every namespace, in the order of the declarations.
    pub namespaces: Vec<Vec<String>>,
    pub uses_flexbuffers: bool,
}

impl<'a> Idl<'a> {
    pub fn new(
        schema: &'a ResolvedSchema,
        opts: &'a IdlOptions,
        file_name: &'a str,
    ) -> Result<Self, CodeGenError> {
        let structs = schema
            .objects
            .iter()
            .map(|object| struct_def(schema, object, opts))
            .collect::<Result<Vec<_>, _>>()?;
        let enums = schema
            .enums
            .iter()
            .enumerate()
            .map(|(index, enum_def)| make_enum_def(schema, EnumId(index), enum_def, opts))
            .collect::<Result<Vec<_>, _>>()?;
        let services = schema
            .services
            .iter()
            .map(|service| service_def(service, opts))
            .collect::<Vec<_>>();
        let main_file = schema.fbs_files.last();
        // Without a file, e.g. in a schema from a string, the best guess is the
        // namespace of the last service.
        let current_namespace = match main_file {
            Some(file) => idl_model::namespace_parts(file.last_namespace.as_ref())
                .into_iter()
                .map(str::to_string)
                .collect(),
            None => services
                .last()
                .map(|service: &ServiceDef| service.def.namespace.clone())
                .unwrap_or_default(),
        };
        let included_files = schema
            .fbs_files
            .last()
            .map(|file| {
                file.include_statements
                    .iter()
                    .zip(&file.included_filenames)
                    .map(|(schema_name, filename)| IncludedFile {
                        schema_name: schema_name.clone(),
                        filename: filename.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        // Upstream starts with the root namespace. A schema without files, or from
        // a binary one, has the namespaces of its types.
        let mut namespaces = vec![Vec::new()];
        let declared = schema.fbs_files.iter().flat_map(|file| &file.namespaces);
        let declared = declared.map(|namespace| namespace.split('.').map(str::to_string).collect());
        let used = structs.iter().map(|def| &def.def);
        let used = used.chain(enums.iter().map(|def: &EnumDef| &def.def));
        for namespace in declared.chain(used.map(|def| def.namespace.clone())) {
            if !namespaces.contains(&namespace) {
                namespaces.push(namespace);
            }
        }
        let uses_flexbuffers = structs
            .iter()
            .flat_map(|def| &def.fields)
            .any(|field| field.flexbuffer);
        Ok(Self {
            opts,
            file_name,
            input_path: main_file
                .map(|file| file.opened_path.clone())
                .filter(|path| !path.is_empty())
                .unwrap_or_else(|| format!("{file_name}.fbs")),
            current_namespace,
            schema,
            structs,
            enums,
            services,
            root_struct_def: schema.root_table_index.map(StructId),
            file_identifier: schema.file_ident.clone().unwrap_or_default(),
            file_extension: if opts.with_binary_schema_file {
                "bfbs".to_string()
            } else {
                schema.file_ext.clone().unwrap_or_default()
            },
            native_included_files: schema
                .fbs_files
                .iter()
                .flat_map(|file| file.native_includes.iter().cloned())
                .collect(),
            included_files,
            all_includes: main_file.map_or(&[], |file| &file.all_includes),
            namespaces,
            uses_flexbuffers,
        })
    }

    pub fn struct_def(&self, id: StructId) -> &StructDef {
        &self.structs[id.0]
    }

    pub fn enum_def(&self, id: EnumId) -> &EnumDef {
        &self.enums[id.0]
    }

    /// The path of the file that declares `def`, as upstream has it in
    /// `Definition::file`.
    pub fn opened_path<'s>(&'s self, def: &'s Definition) -> &'s str {
        self.schema
            .fbs_files
            .iter()
            .find(|file| file.filename.as_deref() == Some(&def.declaration_file))
            .map_or(&self.input_path, |file| &file.opened_path)
    }

    /// The table or struct that `ty`, or its elements, refer to.
    pub fn type_struct(&self, ty: &Type) -> Option<&StructDef> {
        ty.struct_def.map(|id| self.struct_def(id))
    }

    /// The enum or union that `ty`, or its elements, refer to.
    pub fn type_enum(&self, ty: &Type) -> Option<&EnumDef> {
        ty.enum_def.map(|id| self.enum_def(id))
    }

    pub fn root(&self) -> Option<&StructDef> {
        self.root_struct_def.map(|id| self.struct_def(id))
    }

    pub fn is_struct(&self, ty: &Type) -> bool {
        ty.base_type == BaseType::Struct && self.type_struct(ty).is_some_and(|def| def.fixed)
    }

    pub fn is_table(&self, ty: &Type) -> bool {
        ty.base_type == BaseType::Struct && self.type_struct(ty).is_some_and(|def| !def.fixed)
    }

    /// Whether this is a union, its discriminator, or a vector of them.
    pub fn is_union(&self, ty: &Type) -> bool {
        self.type_enum(ty).is_some_and(|def| def.is_union)
    }

    pub fn is_vector_of_struct(&self, ty: &Type) -> bool {
        ty.is_vector() && self.is_struct(&ty.vector_type())
    }

    pub fn is_vector_of_table(&self, ty: &Type) -> bool {
        ty.is_vector() && self.is_table(&ty.vector_type())
    }

    pub fn inline_size(&self, ty: &Type) -> usize {
        match self.type_struct(ty) {
            Some(def) if self.is_struct(ty) => def.bytesize,
            _ if ty.is_array() => self.inline_size(&ty.vector_type()) * ty.fixed_length as usize,
            _ => ty.base_type.size_of(),
        }
    }

    pub fn inline_alignment(&self, ty: &Type) -> usize {
        let single = if ty.is_array() { ty.vector_type() } else { *ty };
        match self.type_struct(&single) {
            Some(def) if self.is_struct(&single) => def.minalign,
            _ => single.base_type.size_of(),
        }
    }

    /// Strings with the default `0` are never absent. Upstream takes this
    /// default for none, and so do the generators that do not call this.
    pub fn keep_zero_strings(&mut self) {
        for field in self.structs.iter_mut().flat_map(|def| &mut def.fields) {
            if field.has_default_string && field.is_optional() {
                field.presence = Presence::Default;
            }
        }
    }

    /// Reject what upstream rejects for `language` while parsing.
    pub fn check_language(&self, language: Language) -> Result<(), CodeGenError> {
        use Language::{
            CSharp, Cpp, Go, Java, JsonSchema, Kotlin, KotlinKmp, Lobster, Nim, Php, Python, Rust,
            TypeScript,
        };
        let unsupported = |field: &FieldDef, def: &StructDef, what: &str| {
            Err(CodeGenError::Unsupported(format!(
                "field '{}.{}': {what} for {language:?}",
                def.def.fully_qualified_name(),
                field.name()
            )))
        };
        for def in &self.structs {
            for field in &def.fields {
                let ty = &field.ty;
                if field.is_scalar_optional()
                    && !matches!(
                        language,
                        Lobster
                            | KotlinKmp
                            | Cpp
                            | CSharp
                            | Go
                            | Python
                            | Nim
                            | Java
                            | Kotlin
                            | Rust
                            | TypeScript
                    )
                {
                    return unsupported(field, def, "optional scalars are not supported");
                }
                if (ty.is_string() || ty.is_vector())
                    && field.constant != "0"
                    && !matches!(language, Nim | Cpp | Rust | TypeScript)
                {
                    return unsupported(
                        field,
                        def,
                        "default values for strings and vectors are not supported",
                    );
                }
                if ty.is_vector()
                    && ty.element == BaseType::Union
                    && !matches!(
                        language,
                        Cpp | Php | CSharp | Nim | KotlinKmp | Java | Kotlin | TypeScript
                    )
                {
                    return unsupported(field, def, "vectors of unions are not supported");
                }
                // Upstream has no arrays for Kotlin.
                if ty.is_array()
                    && !matches!(
                        language,
                        Cpp | Python | CSharp | JsonSchema | Java | Kotlin | Rust | TypeScript
                    )
                {
                    return unsupported(field, def, "fixed-length arrays are not supported");
                }
                if field.offset64 && language != Cpp {
                    return unsupported(field, def, "64-bit offsets are not supported");
                }
            }
        }
        for def in self.enums.iter().filter(|def| def.is_union) {
            if def.underlying_type.base_type != BaseType::UType
                && !matches!(language, Cpp | TypeScript)
            {
                return Err(CodeGenError::Unsupported(format!(
                    "union '{}': an underlying type is not supported for {language:?}",
                    def.def.fully_qualified_name()
                )));
            }
            let only_tables =
                |val: &EnumVal| !self.is_struct(&val.union_type) && !val.union_type.is_string();
            if !matches!(
                language,
                Cpp | Php | CSharp | Nim | KotlinKmp | Java | Kotlin | TypeScript
            ) && !def.vals.iter().all(only_tables)
            {
                return Err(CodeGenError::Unsupported(format!(
                    "union '{}': only tables can be members for {language:?}",
                    def.def.fully_qualified_name()
                )));
            }
        }
        Ok(())
    }
}

fn to_usize(value: Option<i32>) -> usize {
    value
        .and_then(|value| usize::try_from(value).ok())
        .unwrap_or(0)
}

fn struct_def(
    schema: &ResolvedSchema,
    object: &ResolvedObject,
    opts: &IdlOptions,
) -> Result<StructDef, CodeGenError> {
    let def = Definition::new(
        &object.name,
        object.documentation.as_ref(),
        object.attributes.as_ref(),
        object.namespace.as_ref(),
        object.declaration_file.as_deref(),
        opts,
    );
    let wire_fields = idl_model::wire_fields(object)?;
    let fields = wire_fields
        .iter()
        .enumerate()
        .map(|(position, field)| field_def(schema, object, &wire_fields, position, field, opts))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(StructDef {
        sortbysize: !object.is_struct && !def.attributes.has("original_order"),
        has_key: fields.iter().any(|field| field.key),
        fixed: object.is_struct,
        minalign: to_usize(object.min_align).max(1),
        bytesize: to_usize(object.byte_size),
        def,
        fields,
    })
}

fn field_def(
    schema: &ResolvedSchema,
    object: &ResolvedObject,
    fields: &[&ResolvedField],
    position: usize,
    field: &ResolvedField,
    opts: &IdlOptions,
) -> Result<FieldDef, CodeGenError> {
    let ty = Type::from_schema(schema, &field.type_)?;
    let single = if ty.is_series() {
        ty.element
    } else {
        ty.base_type
    };
    let sibling_name = match single {
        BaseType::Union => Some(format!("{}_type", field.name)),
        base_type if base_type.is_integer() && is_union_ref(schema, &ty) => {
            field.name.strip_suffix("_type").map(str::to_string)
        }
        _ => None,
    };
    let def = Definition::new(
        &field.name,
        field.documentation.as_ref(),
        field.attributes.as_ref(),
        object.namespace.as_ref(),
        object.declaration_file.as_deref(),
        opts,
    );
    let constant = constant(field, &ty);
    let has_default_string = ty.is_string() && field.default_string.is_some();
    let key = idl_model::is_key(field);
    let sibling_union_field = sibling_name
        .and_then(|name| fields.iter().position(|other| other.name == name))
        .filter(|sibling| *sibling != position);
    // The discriminators of a vector of unions are required if the vector is.
    let is_required = field.is_required
        || (ty.element == BaseType::UType
            && sibling_union_field.is_some_and(|sibling| fields[sibling].is_required));
    let presence = if object.is_struct {
        Presence::Default
    } else if is_required || (key && ty.is_string()) {
        Presence::Required
    } else if (ty.base_type.is_scalar() && constant == "null")
        || (!ty.base_type.is_scalar() && constant == "0")
    {
        Presence::Optional
    } else {
        Presence::Default
    };
    let offset = if object.is_struct {
        crate::codegen::field_offset(field)?
    } else {
        idl_model::vtable_offset(field)?
    };
    let nested_flatbuffer = idl_model::nested_table_index(
        schema,
        &object.name,
        crate::codegen::type_map::object_namespace(object),
        field,
    )?;
    Ok(FieldDef {
        deprecated: field.is_deprecated || def.attributes.has("deprecated"),
        shared: def.attributes.has("shared"),
        native_inline: def.attributes.has("native_inline"),
        flexbuffer: def.attributes.has("flexbuffer"),
        offset64: field.is_offset_64
            || def.attributes.has("offset64")
            || def.attributes.has("vector64"),
        nested_flatbuffer: nested_flatbuffer.map(StructId),
        padding: field.padding.unwrap_or(0) as usize,
        def,
        ty,
        constant,
        has_default_string,
        offset,
        key,
        presence,
    })
}

fn is_union_ref(schema: &ResolvedSchema, ty: &Type) -> bool {
    ty.enum_def.is_some_and(|id| schema.enums[id.0].is_union)
}

/// Upstream `Value::constant`.
fn constant(field: &ResolvedField, ty: &Type) -> String {
    let base_type = ty.base_type;
    if base_type.is_scalar() && field.is_optional {
        return "null".to_string();
    }
    if base_type.is_float() {
        // Like upstream, ignore the sign of NaN.
        let text = field.default_float_text.as_deref();
        if text.and_then(parse_float).is_some_and(f64::is_nan) {
            return "nan".to_string();
        }
        return field
            .default_float_text
            .clone()
            .unwrap_or_else(|| match field.default_real {
                Some(value) if value.is_nan() => "nan".to_string(),
                Some(value) if value.is_infinite() => {
                    if value > 0.0 { "inf" } else { "-inf" }.to_string()
                }
                Some(value) => idl_model::real_text(value),
                None => format!("{}.0", idl_model::default_integer(field)),
            });
    }
    if base_type.is_scalar() {
        let value = idl_model::default_integer(field);
        return if base_type == BaseType::ULong {
            (value as u64).to_string()
        } else {
            value.to_string()
        };
    }
    match &field.default_string {
        Some(_) if ty.is_vector() => "[]".to_string(),
        Some(text) if ty.is_string() => text.clone(),
        _ => "0".to_string(),
    }
}

fn make_enum_def(
    schema: &ResolvedSchema,
    id: EnumId,
    enum_def: &ResolvedEnum,
    opts: &IdlOptions,
) -> Result<EnumDef, CodeGenError> {
    let mut vals = idl_model::enum_members(enum_def)
        .into_iter()
        .map(|member| {
            Ok(EnumVal {
                name: member.name,
                doc_comment: member
                    .def
                    .documentation
                    .as_ref()
                    .map(|documentation| documentation.lines.clone())
                    .unwrap_or_default(),
                union_type: match &member.def.union_type {
                    Some(ty) => Type::from_schema(schema, ty)?,
                    None => Type::NONE,
                },
                value: member.value,
            })
        })
        .collect::<Result<Vec<_>, CodeGenError>>()?;
    if vals.is_empty() {
        // Like upstream, give an enum without members one.
        vals.push(EnumVal {
            name: "NONE".to_string(),
            doc_comment: Vec::new(),
            union_type: Type::NONE,
            value: i64::from(idl_model::has_attribute(
                enum_def.attributes.as_ref(),
                "bit_flags",
            )),
        });
    }
    let uses_multiple_type_instances = enum_def.is_union
        && vals.iter().enumerate().any(|(i, val)| {
            vals[..i]
                .iter()
                .any(|other| other.union_type == val.union_type)
        });
    Ok(EnumDef {
        def: Definition::new(
            &enum_def.name,
            enum_def.documentation.as_ref(),
            enum_def.attributes.as_ref(),
            enum_def.namespace.as_ref(),
            enum_def.declaration_file.as_deref(),
            opts,
        ),
        is_union: enum_def.is_union,
        uses_multiple_type_instances,
        underlying_type: Type {
            enum_def: Some(id),
            ..Type::scalar(BaseType::from_schema(enum_def.underlying_type.base_type))
        },
        vals,
    })
}

fn service_def(service: &ResolvedService, opts: &IdlOptions) -> ServiceDef {
    let definition = |name: &str, documentation, attributes| {
        Definition::new(
            name,
            documentation,
            attributes,
            service.namespace.as_ref(),
            service.declaration_file.as_deref(),
            opts,
        )
    };
    ServiceDef {
        def: definition(
            &service.name,
            service.documentation.as_ref(),
            service.attributes.as_ref(),
        ),
        calls: service
            .calls
            .iter()
            .map(|call| RpcCall {
                def: definition(
                    &call.name,
                    call.documentation.as_ref(),
                    call.attributes.as_ref(),
                ),
                request: StructId(call.request_index),
                response: StructId(call.response_index),
            })
            .collect(),
    }
}
