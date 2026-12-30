//! Writes a binary schema (`.bfbs`) with the bytes that `flatc` writes.
//!
//! It is a port of `Parser::Serialize` and of the `Serialize` functions it
//! calls in upstream's `idl_parser.cpp` (Apache-2.0). The tables are written in
//! the order of the declarations, and their fields in the order of the
//! generated `Create*` functions of `reflection_generated.h`.

use crate::schema::resolved::{
    ResolvedEnum, ResolvedEnumVal, ResolvedField, ResolvedObject, ResolvedRpcCall, ResolvedSchema,
    ResolvedService, ResolvedType,
};
use crate::schema::{unquoted, Attributes, BaseType, Documentation, Namespace};

use crate::flat_builder::{BuilderError, FlatBuilder, Position, Table};

/// What a `.bfbs` file contains besides the types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BfbsOptions {
    /// Doc comments: `--bfbs-comments`.
    pub comments: bool,
    /// The attributes that `flatc` itself knows: `--bfbs-builtins`.
    pub builtins: bool,
}

/// The attributes of `known_attributes_` in upstream's `idl.h`.
pub(crate) const BUILTIN_ATTRIBUTES: [&str; 27] = [
    "deprecated",
    "required",
    "key",
    "shared",
    "hash",
    "id",
    "force_align",
    "bit_flags",
    "original_order",
    "nested_flatbuffer",
    "csharp_partial",
    "streaming",
    "idempotent",
    "cpp_type",
    "cpp_ptr_type",
    "cpp_ptr_type_get",
    "cpp_str_type",
    "cpp_str_flex_ctor",
    "native_inline",
    "native_custom_alloc",
    "native_type",
    "native_type_pack_name",
    "native_default",
    "flexbuffer",
    "private",
    "offset64",
    "vector64",
];

type Result<T> = std::result::Result<T, BuilderError>;

/// The ids of the fields in `reflection.fbs`, in the order they are written.
mod ids {
    pub mod ty {
        pub const ELEMENT_SIZE: usize = 5;
        pub const BASE_SIZE: usize = 4;
        pub const INDEX: usize = 2;
        pub const FIXED_LENGTH: usize = 3;
        pub const ELEMENT: usize = 1;
        pub const BASE_TYPE: usize = 0;
    }
    pub mod key_value {
        pub const VALUE: usize = 1;
        pub const KEY: usize = 0;
    }
    pub mod enum_val {
        pub const VALUE: usize = 1;
        pub const ATTRIBUTES: usize = 5;
        pub const DOCUMENTATION: usize = 4;
        pub const UNION_TYPE: usize = 3;
        pub const NAME: usize = 0;
    }
    pub mod enum_def {
        pub const DECLARATION_FILE: usize = 6;
        pub const DOCUMENTATION: usize = 5;
        pub const ATTRIBUTES: usize = 4;
        pub const UNDERLYING_TYPE: usize = 3;
        pub const VALUES: usize = 1;
        pub const NAME: usize = 0;
        pub const IS_UNION: usize = 2;
    }
    pub mod field {
        pub const DEFAULT_REAL: usize = 5;
        pub const DEFAULT_INTEGER: usize = 4;
        pub const DOCUMENTATION: usize = 10;
        pub const ATTRIBUTES: usize = 9;
        pub const TYPE: usize = 1;
        pub const NAME: usize = 0;
        pub const PADDING: usize = 12;
        pub const OFFSET: usize = 3;
        pub const ID: usize = 2;
        pub const OFFSET64: usize = 13;
        pub const OPTIONAL: usize = 11;
        pub const KEY: usize = 8;
        pub const REQUIRED: usize = 7;
        pub const DEPRECATED: usize = 6;
    }
    pub mod object {
        pub const DECLARATION_FILE: usize = 7;
        pub const DOCUMENTATION: usize = 6;
        pub const ATTRIBUTES: usize = 5;
        pub const BYTESIZE: usize = 4;
        pub const MINALIGN: usize = 3;
        pub const FIELDS: usize = 1;
        pub const NAME: usize = 0;
        pub const IS_STRUCT: usize = 2;
    }
    pub mod rpc_call {
        pub const DOCUMENTATION: usize = 4;
        pub const ATTRIBUTES: usize = 3;
        pub const RESPONSE: usize = 2;
        pub const REQUEST: usize = 1;
        pub const NAME: usize = 0;
    }
    pub mod service {
        pub const DECLARATION_FILE: usize = 4;
        pub const DOCUMENTATION: usize = 3;
        pub const ATTRIBUTES: usize = 2;
        pub const CALLS: usize = 1;
        pub const NAME: usize = 0;
    }
    pub mod schema_file {
        pub const INCLUDED_FILENAMES: usize = 1;
        pub const FILENAME: usize = 0;
    }
    pub mod schema {
        pub const ADVANCED_FEATURES: usize = 6;
        pub const FBS_FILES: usize = 7;
        pub const SERVICES: usize = 5;
        pub const ROOT_TABLE: usize = 4;
        pub const FILE_EXT: usize = 3;
        pub const FILE_IDENT: usize = 2;
        pub const ENUMS: usize = 1;
        pub const OBJECTS: usize = 0;
    }
}

/// Write a schema that is valid.
pub(crate) fn write(schema: &ResolvedSchema, options: BfbsOptions) -> Result<Vec<u8>> {
    let objects = schema.objects.iter();
    let object_names = objects.map(|o| qualified_name(o.namespace.as_ref(), &o.name));
    let enums = schema.enums.iter();
    let enum_names = enums.map(|e| qualified_name(e.namespace.as_ref(), &e.name));
    Writer {
        schema,
        options,
        object_ranks: ranks(object_names.collect()),
        enum_ranks: ranks(enum_names.collect()),
        builder: FlatBuilder::new(),
    }
    .schema()
}

/// The place of each name in the sorted names.
fn ranks(names: Vec<String>) -> Vec<usize> {
    let mut order: Vec<usize> = (0..names.len()).collect();
    order.sort_by_key(|i| &names[*i]);
    let mut ranks = vec![0; names.len()];
    for (rank, i) in order.into_iter().enumerate() {
        ranks[i] = rank;
    }
    ranks
}

struct Writer<'a> {
    schema: &'a ResolvedSchema,
    options: BfbsOptions,
    /// Types refer to objects and enums by their place in the sorted vectors.
    object_ranks: Vec<usize>,
    enum_ranks: Vec<usize>,
    builder: FlatBuilder,
}

impl Writer<'_> {
    fn schema(mut self) -> Result<Vec<u8>> {
        let schema = self.schema;
        let mut objects = Vec::with_capacity(schema.objects.len());
        for object in &schema.objects {
            objects.push(self.object(object)?);
        }
        let mut enums = Vec::with_capacity(schema.enums.len());
        for (index, enum_def) in schema.enums.iter().enumerate() {
            enums.push(self.enum_def(enum_def, index)?);
        }
        let mut services = Vec::with_capacity(schema.services.len());
        for service in &schema.services {
            let name = qualified_name(service.namespace.as_ref(), &service.name);
            services.push((name, self.service(service, &objects)?));
        }
        let files = self.schema_files()?;

        let sorted = |positions: &[Position], ranks: &[usize]| {
            let mut sorted: Vec<_> = ranks.iter().zip(positions.iter().copied()).collect();
            sorted.sort();
            sorted.into_iter().map(|(_, position)| position).collect()
        };
        let sorted_objects: Vec<_> = sorted(&objects, &self.object_ranks);
        let sorted_enums: Vec<_> = sorted(&enums, &self.enum_ranks);
        let object_vector = self.builder.create_offset_vector(&sorted_objects)?;
        let enum_vector = self.builder.create_offset_vector(&sorted_enums)?;
        let ident = schema.file_ident.as_deref().unwrap_or("");
        let ident = self.builder.create_string(ident)?;
        let extension = schema.file_ext.as_deref().unwrap_or("");
        let extension = self.builder.create_string(extension)?;
        let service_vector = self.sorted_vector(services)?;
        let root = schema.root_table_index.map(|index| objects[index]);

        let mut table = self.builder.start_table();
        let features = schema.advanced_features.0;
        self.scalar(
            &mut table,
            ids::schema::ADVANCED_FEATURES,
            &features.to_le_bytes(),
            features == 0,
        );
        self.offset(&mut table, ids::schema::FBS_FILES, files)?;
        self.offset(&mut table, ids::schema::SERVICES, Some(service_vector))?;
        self.offset(&mut table, ids::schema::ROOT_TABLE, root)?;
        self.offset(&mut table, ids::schema::FILE_EXT, Some(extension))?;
        self.offset(&mut table, ids::schema::FILE_IDENT, Some(ident))?;
        self.offset(&mut table, ids::schema::ENUMS, Some(enum_vector))?;
        self.offset(&mut table, ids::schema::OBJECTS, Some(object_vector))?;
        let root = self.builder.end_table(table)?;
        self.builder.finish(root, Some(*b"BFBS"), false)
    }

    // -------------------------------------------------------------------
    // Fields of a table
    // -------------------------------------------------------------------

    fn scalar(&mut self, table: &mut Table, id: usize, bytes: &[u8], is_default: bool) {
        if !is_default {
            self.builder.push_scalar(bytes);
            self.builder.track_field(table, id);
        }
    }

    fn flag(&mut self, table: &mut Table, id: usize, value: bool) {
        self.scalar(table, id, &[value.into()], !value);
    }

    /// `reflection.fbs` has no more bits for these numbers.
    fn short(&mut self, table: &mut Table, id: usize, value: u32) -> Result<()> {
        let value = u16::try_from(value).map_err(|_| BuilderError::Number(value.into()))?;
        self.scalar(table, id, &value.to_le_bytes(), value == 0);
        Ok(())
    }

    fn offset(&mut self, table: &mut Table, id: usize, target: Option<Position>) -> Result<()> {
        if let Some(target) = target {
            self.builder.push_offset(target)?;
            self.builder.track_field(table, id);
        }
        Ok(())
    }

    // -------------------------------------------------------------------
    // Vectors
    // -------------------------------------------------------------------

    /// A vector of tables that are sorted by their name.
    fn sorted_vector(&mut self, mut tables: Vec<(String, Position)>) -> Result<Position> {
        tables.sort_by(|(a, _), (b, _)| a.cmp(b));
        let positions: Vec<_> = tables.into_iter().map(|(_, position)| position).collect();
        self.builder.create_offset_vector(&positions)
    }

    fn attributes(&mut self, attributes: Option<&Attributes>) -> Result<Option<Position>> {
        self.attributes_and(attributes, Vec::new())
    }

    /// An attribute that `flatc` knows is a normal one if a schema declares it.
    fn is_written(&self, attribute: &str) -> bool {
        self.options.builtins
            || !BUILTIN_ATTRIBUTES.contains(&attribute)
            || self
                .schema
                .declared_attributes
                .iter()
                .any(|a| a == attribute)
    }

    /// The attributes, and those that upstream's parser adds.
    fn attributes_and(
        &mut self,
        attributes: Option<&Attributes>,
        implied: Vec<(&str, String)>,
    ) -> Result<Option<Position>> {
        let implied = implied.iter().map(|(key, value)| (*key, value.as_str()));
        let entries = attributes.into_iter().flat_map(|a| &a.entries);
        let mut entries: Vec<(&str, &str)> = entries
            .filter_map(|entry| {
                // `flatc` writes 0 for an attribute without a value.
                let value = entry.value.as_deref().map_or("0", unquoted);
                Some((entry.key.as_deref()?, value))
            })
            .chain(implied)
            .filter(|(key, _)| self.is_written(key))
            .collect();
        if entries.is_empty() {
            return Ok(None);
        }
        // Of an attribute that is there twice, `flatc` keeps the first.
        entries.sort_by_key(|(key, _)| *key);
        entries.dedup_by_key(|(key, _)| *key);
        let mut positions = Vec::with_capacity(entries.len());
        for (key, value) in entries {
            let key = self.builder.create_string(key)?;
            let value = self.builder.create_string(value)?;
            let mut table = self.builder.start_table();
            self.offset(&mut table, ids::key_value::VALUE, Some(value))?;
            self.offset(&mut table, ids::key_value::KEY, Some(key))?;
            positions.push(self.builder.end_table(table)?);
        }
        self.builder.create_offset_vector(&positions).map(Some)
    }

    fn documentation(&mut self, docs: Option<&Documentation>) -> Result<Option<Position>> {
        match docs {
            Some(docs) if self.options.comments && !docs.lines.is_empty() => {
                let mut lines = Vec::with_capacity(docs.lines.len());
                for line in &docs.lines {
                    lines.push(self.builder.create_string(line)?);
                }
                self.builder.create_offset_vector(&lines).map(Some)
            }
            _ => Ok(None),
        }
    }

    // -------------------------------------------------------------------
    // The tables of reflection.fbs
    // -------------------------------------------------------------------

    fn ty(&mut self, ty: &ResolvedType) -> Result<Position> {
        let enum_def = ty
            .index
            .and_then(|i| self.schema.enums.get(usize::try_from(i).ok()?));
        let is_union = enum_def.is_some_and(|enum_def| enum_def.is_union);
        // The type field of a union is a `UType`, whatever its underlying type.
        let reflected = |base_type: BaseType| {
            if is_union && base_type.is_scalar() {
                BaseType::BASE_TYPE_U_TYPE
            } else {
                base_type
            }
        };
        self.exact_type(&ResolvedType {
            base_type: reflected(ty.base_type),
            element_type: ty.element_type.map(reflected),
            ..*ty
        })
    }

    fn exact_type(&mut self, ty: &ResolvedType) -> Result<Position> {
        let index = ty.index.and_then(|index| usize::try_from(index).ok());
        let base_type = ty.base_type;
        let element = ty.element_type.unwrap_or(BaseType::BASE_TYPE_NONE);
        let refers_to_object = [base_type, element].iter().any(|base_type| {
            matches!(
                base_type,
                BaseType::BASE_TYPE_TABLE | BaseType::BASE_TYPE_STRUCT
            )
        });
        let ranks = if refers_to_object {
            &self.object_ranks
        } else {
            &self.enum_ranks
        };
        let rank = index.and_then(|index| ranks.get(index));
        let rank = rank.map_or(-1, |rank| *rank as i32);
        // Upstream knows the size of a struct only for elements of a vector.
        let is_struct_vector =
            base_type == BaseType::BASE_TYPE_VECTOR && element == BaseType::BASE_TYPE_STRUCT;
        let struct_size = index
            .filter(|_| is_struct_vector)
            .and_then(|index| u32::try_from(self.schema.objects.get(index)?.byte_size?).ok())
            .filter(|size| *size != 0);
        let element_size = struct_size.unwrap_or_else(|| size_of(element));
        let base_size = size_of(base_type);

        let mut table = self.builder.start_table();
        self.scalar(
            &mut table,
            ids::ty::ELEMENT_SIZE,
            &element_size.to_le_bytes(),
            false,
        );
        self.scalar(
            &mut table,
            ids::ty::BASE_SIZE,
            &base_size.to_le_bytes(),
            base_size == 4,
        );
        self.scalar(&mut table, ids::ty::INDEX, &rank.to_le_bytes(), rank == -1);
        self.short(
            &mut table,
            ids::ty::FIXED_LENGTH,
            ty.fixed_length.unwrap_or(0),
        )?;
        let element = element.to_reflection_byte();
        self.scalar(&mut table, ids::ty::ELEMENT, &[element], element == 0);
        let base_type = base_type.to_reflection_byte();
        self.scalar(&mut table, ids::ty::BASE_TYPE, &[base_type], base_type == 0);
        self.builder.end_table(table)
    }

    /// The attributes of a field that only upstream's parser sets.
    fn implied_attributes(
        field: &ResolvedField,
        id: u32,
        next: Option<&ResolvedField>,
    ) -> Vec<(&'static str, String)> {
        let has = |field: &ResolvedField, name: &str| {
            let mut attributes = field.attributes.iter().flat_map(|a| &a.entries);
            attributes.any(|entry| entry.key.as_deref() == Some(name))
        };
        let mut implied = Vec::new();
        if has(field, "cpp_type") && !has(field, "cpp_ptr_type") {
            implied.push(("cpp_ptr_type", "naked".to_string()));
        }
        let is_union = |field: &ResolvedField| {
            field.type_.base_type == BaseType::BASE_TYPE_UNION
                || field.type_.element_type == Some(BaseType::BASE_TYPE_UNION)
        };
        // The type field of a union has the id before the one of the union.
        if next.is_some_and(|next| is_union(next) && has(next, "id")) && !has(field, "id") {
            implied.push(("id", id.to_string()));
        }
        implied
    }

    fn field(
        &mut self,
        field: &ResolvedField,
        id: u32,
        next: Option<&ResolvedField>,
        in_struct: bool,
    ) -> Result<Position> {
        let name = self.builder.create_string(&field.name)?;
        let ty = self.ty(&field.type_)?;
        let implied = Self::implied_attributes(field, id, next);
        let attributes = self.attributes_and(field.attributes.as_ref(), implied)?;
        let documentation = self.documentation(field.documentation.as_ref())?;
        // The sign of a NaN is not kept.
        let real = field.default_real.unwrap_or(0.0);
        let real = if real.is_nan() { f64::NAN } else { real };
        // Upstream reads the default as a `long`, and a `ulong` that is too
        // large for it as 0.
        let is_ulong = field.type_.base_type == BaseType::BASE_TYPE_U_LONG;
        let integer = field.default_integer.unwrap_or(0);
        let integer = if is_ulong { integer.max(0) } else { integer };
        // In a table, where its vtable entry is.
        let offset = if in_struct {
            field.offset.unwrap_or(0)
        } else {
            4 + id * 2
        };

        let mut table = self.builder.start_table();
        self.scalar(
            &mut table,
            ids::field::DEFAULT_REAL,
            &real.to_le_bytes(),
            real == 0.0,
        );
        self.scalar(
            &mut table,
            ids::field::DEFAULT_INTEGER,
            &integer.to_le_bytes(),
            integer == 0,
        );
        self.offset(&mut table, ids::field::DOCUMENTATION, documentation)?;
        self.offset(&mut table, ids::field::ATTRIBUTES, attributes)?;
        self.offset(&mut table, ids::field::TYPE, Some(ty))?;
        self.offset(&mut table, ids::field::NAME, Some(name))?;
        self.short(&mut table, ids::field::PADDING, field.padding.unwrap_or(0))?;
        self.short(&mut table, ids::field::OFFSET, offset)?;
        self.short(&mut table, ids::field::ID, id)?;
        self.flag(&mut table, ids::field::OFFSET64, field.is_offset_64);
        // The types of a vector of unions are required if the unions are.
        let unions = next.filter(|n| n.type_.element_type == Some(BaseType::BASE_TYPE_UNION));
        let presence = unions.unwrap_or(field);
        let is_optional = is_optional(presence, in_struct);
        self.flag(&mut table, ids::field::OPTIONAL, is_optional);
        self.flag(&mut table, ids::field::KEY, field.is_key);
        self.flag(&mut table, ids::field::REQUIRED, presence.must_be_present());
        self.flag(&mut table, ids::field::DEPRECATED, field.is_deprecated);
        self.builder.end_table(table)
    }

    fn object(&mut self, object: &ResolvedObject) -> Result<Position> {
        // The fields of a struct have no id in the schema.
        let mut by_id: Vec<(u32, &ResolvedField)> = (0..)
            .zip(&object.fields)
            .map(|(position, field)| (field.id.unwrap_or(position), field))
            .collect();
        by_id.sort_by_key(|(id, _)| *id);
        let mut fields = Vec::with_capacity(by_id.len());
        for (i, (id, field)) in by_id.iter().enumerate() {
            let next = by_id.get(i + 1).map(|(_, next)| *next);
            let position = self.field(field, *id, next, object.is_struct)?;
            fields.push((field.name.clone(), position));
        }
        let name = qualified_name(object.namespace.as_ref(), &object.name);
        let name = self.builder.create_string(&name)?;
        let fields = self.sorted_vector(fields)?;
        let attributes = self.attributes(object.attributes.as_ref())?;
        let documentation = self.documentation(object.documentation.as_ref())?;
        let file = self.declaration_file(object.declaration_file.as_deref())?;
        let size = object.byte_size.unwrap_or(0);
        let alignment = object.min_align.unwrap_or(1);

        let mut table = self.builder.start_table();
        self.offset(&mut table, ids::object::DECLARATION_FILE, Some(file))?;
        self.offset(&mut table, ids::object::DOCUMENTATION, documentation)?;
        self.offset(&mut table, ids::object::ATTRIBUTES, attributes)?;
        self.scalar(
            &mut table,
            ids::object::BYTESIZE,
            &size.to_le_bytes(),
            size == 0,
        );
        self.scalar(
            &mut table,
            ids::object::MINALIGN,
            &alignment.to_le_bytes(),
            alignment == 0,
        );
        self.offset(&mut table, ids::object::FIELDS, Some(fields))?;
        self.offset(&mut table, ids::object::NAME, Some(name))?;
        self.flag(&mut table, ids::object::IS_STRUCT, object.is_struct);
        self.builder.end_table(table)
    }

    fn enum_val(&mut self, value: &ResolvedEnumVal) -> Result<Position> {
        let name = self.builder.create_string(value.name.replace('.', "_"))?;
        // Also `NONE` and the values of other enums have a type.
        let none = ResolvedType {
            base_type: BaseType::BASE_TYPE_NONE,
            base_size: None,
            element_size: None,
            element_type: None,
            index: None,
            fixed_length: None,
        };
        let union_type = self.ty(value.union_type.as_ref().unwrap_or(&none))?;
        let attributes = self.attributes(value.attributes.as_ref())?;
        let documentation = self.documentation(value.documentation.as_ref())?;

        let mut table = self.builder.start_table();
        self.scalar(
            &mut table,
            ids::enum_val::VALUE,
            &value.value.to_le_bytes(),
            value.value == 0,
        );
        self.offset(&mut table, ids::enum_val::ATTRIBUTES, attributes)?;
        self.offset(&mut table, ids::enum_val::DOCUMENTATION, documentation)?;
        self.offset(&mut table, ids::enum_val::UNION_TYPE, Some(union_type))?;
        self.offset(&mut table, ids::enum_val::NAME, Some(name))?;
        self.builder.end_table(table)
    }

    fn enum_def(&mut self, enum_def: &ResolvedEnum, index: usize) -> Result<Position> {
        let mut values: Vec<_> = enum_def.values.iter().collect();
        if enum_def.underlying_type.base_type == BaseType::BASE_TYPE_U_LONG {
            values.sort_by_key(|value| (value.value as u64, &value.name));
        } else {
            values.sort_by_key(|value| (value.value, &value.name));
        }
        let mut positions = Vec::with_capacity(values.len());
        for value in values {
            positions.push(self.enum_val(value)?);
        }
        let name = qualified_name(enum_def.namespace.as_ref(), &enum_def.name);
        let name = self.builder.create_string(&name)?;
        let values = self.builder.create_offset_vector(&positions)?;
        // The underlying type names the enum itself.
        let underlying_type = self.exact_type(&ResolvedType {
            index: i32::try_from(index).ok(),
            ..enum_def.underlying_type
        })?;
        let attributes = self.attributes(enum_def.attributes.as_ref())?;
        let documentation = self.documentation(enum_def.documentation.as_ref())?;
        let file = self.declaration_file(enum_def.declaration_file.as_deref())?;

        let mut table = self.builder.start_table();
        self.offset(&mut table, ids::enum_def::DECLARATION_FILE, Some(file))?;
        self.offset(&mut table, ids::enum_def::DOCUMENTATION, documentation)?;
        self.offset(&mut table, ids::enum_def::ATTRIBUTES, attributes)?;
        self.offset(
            &mut table,
            ids::enum_def::UNDERLYING_TYPE,
            Some(underlying_type),
        )?;
        self.offset(&mut table, ids::enum_def::VALUES, Some(values))?;
        self.offset(&mut table, ids::enum_def::NAME, Some(name))?;
        self.flag(&mut table, ids::enum_def::IS_UNION, enum_def.is_union);
        self.builder.end_table(table)
    }

    fn rpc_call(&mut self, call: &ResolvedRpcCall, objects: &[Position]) -> Result<Position> {
        let name = self.builder.create_string(&call.name)?;
        let attributes = self.attributes(call.attributes.as_ref())?;
        let documentation = self.documentation(call.documentation.as_ref())?;

        let mut table = self.builder.start_table();
        self.offset(&mut table, ids::rpc_call::DOCUMENTATION, documentation)?;
        self.offset(&mut table, ids::rpc_call::ATTRIBUTES, attributes)?;
        let response = Some(objects[call.response_index]);
        self.offset(&mut table, ids::rpc_call::RESPONSE, response)?;
        let request = Some(objects[call.request_index]);
        self.offset(&mut table, ids::rpc_call::REQUEST, request)?;
        self.offset(&mut table, ids::rpc_call::NAME, Some(name))?;
        self.builder.end_table(table)
    }

    fn service(&mut self, service: &ResolvedService, objects: &[Position]) -> Result<Position> {
        let mut calls = Vec::with_capacity(service.calls.len());
        for call in &service.calls {
            calls.push(self.rpc_call(call, objects)?);
        }
        let name = qualified_name(service.namespace.as_ref(), &service.name);
        let name = self.builder.create_string(&name)?;
        let calls = self.builder.create_offset_vector(&calls)?;
        let attributes = self.attributes(service.attributes.as_ref())?;
        let documentation = self.documentation(service.documentation.as_ref())?;
        let file = self.declaration_file(service.declaration_file.as_deref())?;

        let mut table = self.builder.start_table();
        self.offset(&mut table, ids::service::DECLARATION_FILE, Some(file))?;
        self.offset(&mut table, ids::service::DOCUMENTATION, documentation)?;
        self.offset(&mut table, ids::service::ATTRIBUTES, attributes)?;
        self.offset(&mut table, ids::service::CALLS, Some(calls))?;
        self.offset(&mut table, ids::service::NAME, Some(name))?;
        self.builder.end_table(table)
    }

    /// Without a project root there are no names of files.
    fn declaration_file(&mut self, file: Option<&str>) -> Result<Position> {
        self.builder.create_shared_string(file.unwrap_or(""))
    }

    fn schema_files(&mut self) -> Result<Option<Position>> {
        if self.schema.fbs_files.is_empty() {
            return Ok(None);
        }
        let mut files = Vec::with_capacity(self.schema.fbs_files.len());
        // `flatc` keeps the files in a map from the path that was opened.
        let mut in_order: Vec<_> = self.schema.fbs_files.iter().collect();
        in_order.sort_by(|a, b| a.opened_path.cmp(&b.opened_path));
        for file in in_order {
            let name = file.filename.as_deref().unwrap_or("");
            let filename = self.builder.create_shared_string(name)?;
            let mut included = Vec::with_capacity(file.included_filenames.len());
            for name in &file.included_filenames {
                included.push(self.builder.create_shared_string(name)?);
            }
            let included = self.builder.create_offset_vector(&included)?;

            let mut table = self.builder.start_table();
            self.offset(
                &mut table,
                ids::schema_file::INCLUDED_FILENAMES,
                Some(included),
            )?;
            self.offset(&mut table, ids::schema_file::FILENAME, Some(filename))?;
            files.push((name.to_string(), self.builder.end_table(table)?));
        }
        self.sorted_vector(files).map(Some)
    }
}

/// `SizeOf` of upstream's `idl.h`.
fn size_of(base_type: BaseType) -> u32 {
    match base_type {
        BaseType::BASE_TYPE_NONE => 1,
        BaseType::BASE_TYPE_VECTOR64 => 8,
        base_type if base_type.is_scalar() => base_type.scalar_byte_size() as u32,
        _ => 4,
    }
}

/// Whether a field may be absent, in the sense of `reflection.fbs`: also
/// strings, vectors and tables without a default that are not required.
fn is_optional(field: &ResolvedField, in_struct: bool) -> bool {
    if in_struct {
        return false;
    }
    if field.type_.base_type.is_scalar() {
        return field.is_optional;
    }
    !field.must_be_present() && field.default_string.is_none()
}

fn qualified_name(namespace: Option<&Namespace>, name: &str) -> String {
    match namespace.and_then(|namespace| namespace.namespace.as_deref()) {
        Some(namespace) if !namespace.is_empty() => [namespace, ".", name].concat(),
        _ => name.to_string(),
    }
}
