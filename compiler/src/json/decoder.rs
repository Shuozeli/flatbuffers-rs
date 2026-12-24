//! Decode a FlatBuffers binary into a JSON value using a compiled Schema.
//!
//! Reads the binary buffer directly using vtable/offset metadata from the schema,
//! producing a `serde_json::Value` tree. No intermediate representation.

use flatc_rs_schema::buf_reader::BufReader;
use flatc_rs_schema::resolved::{
    ObjectIndex, ObjectLookupError, ResolvedEnum, ResolvedField, ResolvedObject, ResolvedSchema,
    ResolvedType,
};
use flatc_rs_schema::BaseType;
use serde_json::{json, Map, Value};
use std::collections::HashMap;

use super::error::JsonError;
use super::flexbuffer::decode_flexbuffer;
use super::source::{mark_bytes, mark_group, mark_verbatim};

const MAX_DEPTH: usize = 64;
pub const DEFAULT_MAX_VECTOR_ELEMENTS: usize = 1_000_000;

/// Options controlling JSON output format.
#[derive(Debug, Clone)]
pub struct JsonOptions {
    /// Use strict JSON: no trailing commas, quoted field names (always true for serde_json).
    pub strict_json: bool,
    /// Output fields even when they have default values.
    pub output_defaults: bool,
    /// Output enum values as string identifiers rather than integers.
    pub output_enum_identifiers: bool,
    /// Treat input binary as size-prefixed (4-byte length header before the FlatBuffer).
    pub size_prefixed: bool,
    /// Skip file identifier validation when a schema declares one.
    pub raw_binary: bool,
    /// Maximum number of elements decoded from any single vector.
    pub max_vector_elements: usize,
    /// Accept strings that are not UTF-8. The result is only meant for
    /// [`super::format_json`] and for the encoder.
    pub allow_non_utf8: bool,
    /// Keep the text that upstream writes for FlexBuffers. The result is only
    /// meant for [`super::format_json`].
    pub verbatim_flexbuffers: bool,
    /// Write `nan` and `inf` without quotes, as upstream does. The result is
    /// only meant for [`super::format_json`].
    pub bare_non_finite: bool,
    /// Mark the fields with a table, struct or vector for
    /// [`super::JsonLayout::protobuf_ascii`]. The result is only meant for
    /// [`super::format_json_with_layout`].
    pub mark_groups: bool,
}

impl Default for JsonOptions {
    fn default() -> Self {
        Self {
            strict_json: false,
            output_defaults: false,
            output_enum_identifiers: true,
            size_prefixed: false,
            raw_binary: false,
            max_vector_elements: DEFAULT_MAX_VECTOR_ELEMENTS,
            allow_non_utf8: false,
            verbatim_flexbuffers: false,
            bare_non_finite: false,
            mark_groups: false,
        }
    }
}

/// Decode a FlatBuffers binary into a JSON value.
///
/// `buf` is the complete FlatBuffer binary (including root offset and optional file identifier).
/// `schema` is the compiled FlatBuffers schema.
/// `root_type` is the name of the root table type.
/// `opts` controls output formatting.
pub fn binary_to_json(
    buf: &[u8],
    schema: &ResolvedSchema,
    root_type: &str,
    opts: &JsonOptions,
) -> Result<Value, JsonError> {
    schema.validate()?;
    let reader = BufReader::new(buf);
    let mut decoder = Decoder::new(reader, schema, opts);
    decoder.decode(root_type)
}

/// Decode the table or struct at `offset`, which may be anywhere in `buf`. Its
/// type is the object of the schema with the index `object`.
pub fn object_to_json(
    buf: &[u8],
    offset: usize,
    schema: &ResolvedSchema,
    object: usize,
    opts: &JsonOptions,
) -> Result<Value, JsonError> {
    let decoder = Decoder::new(BufReader::new(buf), schema, opts);
    if decoder.get_object(object)?.is_struct {
        decoder.decode_struct(offset, object, 0)
    } else {
        decoder.decode_table(offset, object, 0)
    }
}

// ---------------------------------------------------------------------------
// Decoder
// ---------------------------------------------------------------------------

struct Decoder<'a> {
    reader: BufReader<'a>,
    schema: &'a ResolvedSchema,
    opts: &'a JsonOptions,
    object_index: ObjectIndex,
}

#[derive(Default)]
struct TableUnionValues {
    scalars: HashMap<String, i64>,
    vectors: HashMap<String, Vec<i64>>,
}

impl<'a> Decoder<'a> {
    fn new(reader: BufReader<'a>, schema: &'a ResolvedSchema, opts: &'a JsonOptions) -> Self {
        let object_index = schema.build_object_index();
        Self {
            reader,
            schema,
            opts,
            object_index,
        }
    }

    fn decode(&mut self, root_type: &str) -> Result<Value, JsonError> {
        // Size-prefixed buffers have a 4-byte length prefix before the FlatBuffer
        let base = if self.opts.size_prefixed { 4 } else { 0 };

        if self.reader.len() < base + 4 {
            return Err(JsonError::OutOfBounds {
                offset: base,
                need: 4,
                buf_len: self.reader.len(),
            });
        }

        if !self.opts.raw_binary {
            if let Some(identifier) = self.schema.file_ident.as_deref() {
                let bytes = self.reader.read_bytes(base + 4, 4)?;
                if bytes != identifier.as_bytes() {
                    return Err(JsonError::FileIdentifierMismatch {
                        expected: identifier.to_string(),
                        actual: String::from_utf8_lossy(bytes).into_owned(),
                    });
                }
            }
        }

        let root_offset = self.reader.read_u32_le(base)? as usize + base;
        let root_idx = self.find_object_index(root_type)?;
        self.decode_table(root_offset, root_idx, 0)
    }

    // -------------------------------------------------------------------
    // Schema lookup helpers
    // -------------------------------------------------------------------

    fn find_object_index(&self, name: &str) -> Result<usize, JsonError> {
        self.object_index
            .resolve(name)
            .map_err(|error| match error {
                ObjectLookupError::NotFound { .. } => JsonError::RootTypeNotFound {
                    name: name.to_string(),
                },
                ObjectLookupError::Ambiguous { candidates, .. } => JsonError::AmbiguousRootType {
                    name: name.to_string(),
                    candidates,
                },
            })
    }

    fn get_object(&self, idx: usize) -> Result<&ResolvedObject, JsonError> {
        self.schema
            .objects
            .get(idx)
            .ok_or(JsonError::ObjectIndexOutOfRange {
                index: idx,
                count: self.schema.objects.len(),
            })
    }

    fn get_enum(&self, idx: usize) -> Result<&ResolvedEnum, JsonError> {
        self.schema
            .enums
            .get(idx)
            .ok_or(JsonError::EnumIndexOutOfRange {
                index: idx,
                count: self.schema.enums.len(),
            })
    }

    // -------------------------------------------------------------------
    // Table decoding
    // -------------------------------------------------------------------

    fn decode_table(
        &self,
        table_offset: usize,
        obj_idx: usize,
        depth: usize,
    ) -> Result<Value, JsonError> {
        if depth > MAX_DEPTH {
            return Err(JsonError::MaxDepthExceeded { max: MAX_DEPTH });
        }

        let obj = self.get_object(obj_idx)?;
        let mut fields: Vec<ResolvedField> = obj.fields.clone();
        fields.sort_by_key(|field| field.id);

        // Read soffset to vtable
        let vtable_soffset = self.reader.read_i32_le(table_offset)?;
        let vtable_offset = (table_offset as i64 - vtable_soffset as i64) as usize;
        let vtable_size = self.reader.read_u16_le(vtable_offset)? as usize;

        // Two-pass: first collect union type discriminants, then decode all fields
        let mut union_values = TableUnionValues::default();

        // First pass: read the type fields of unions
        for field in &fields {
            let ty = &field.type_;
            let is_vector = ty.base_type == BaseType::BASE_TYPE_VECTOR;
            let value_type = if is_vector {
                ty.element_type_or_none()
            } else {
                ty.base_type
            };
            if !self.is_union_type(value_type, ty) {
                continue;
            }

            let field_id = field.id.unwrap_or(0) as usize;
            let vtable_entry_offset = vtable_offset + 4 + field_id * 2;
            if vtable_entry_offset + 2 > vtable_offset + vtable_size {
                continue;
            }

            let field_offset_in_table = self.reader.read_u16_le(vtable_entry_offset)? as usize;
            if field_offset_in_table == 0 {
                continue;
            }

            let field_data_offset = table_offset + field_offset_in_table;
            let fname = &field.name;
            let union_name = fname.strip_suffix("_type").unwrap_or(fname).to_string();
            if !is_vector {
                let discriminant = self.read_integer(field_data_offset, value_type)?;
                union_values.scalars.insert(union_name, discriminant);
                continue;
            }
            let vector_start = self.follow(field_data_offset, false, "union type vector")?;
            let (count, data_start) = self.read_vector_length(vector_start, ty)?;
            let size = value_type.scalar_byte_size();
            self.reader.check_bounds(
                data_start,
                checked_mul(count, size, "union type vector storage")?,
            )?;
            if count > self.opts.max_vector_elements {
                return Err(JsonError::VectorElementLimitExceeded {
                    count,
                    max: self.opts.max_vector_elements,
                });
            }
            let values = (0..count)
                .map(|i| self.read_integer(data_start + i * size, value_type))
                .collect::<Result<_, _>>()?;
            union_values.vectors.insert(union_name, values);
        }

        // Second pass: decode all fields
        let mut result = Map::new();

        for field in &fields {
            let ty = &field.type_;
            let bt = ty.base_type;

            let field_id = field.id.unwrap_or(0) as usize;
            let vtable_entry_offset = vtable_offset + 4 + field_id * 2;
            // Older writers have shorter vtables.
            let field_offset_in_table = if vtable_entry_offset + 2 > vtable_offset + vtable_size {
                0
            } else {
                self.reader.read_u16_le(vtable_entry_offset)? as usize
            };
            if field_offset_in_table == 0 {
                // Like upstream, a key is written even if it is the default.
                if (self.opts.output_defaults || field.is_key) && !field.is_deprecated {
                    let fname = self.key(field);
                    if let Some(default) = self.default_value(field, bt, ty) {
                        result.insert(fname, default);
                    }
                }
                continue;
            }

            let field_data_offset = table_offset + field_offset_in_table;
            let fname = self.key(field);

            if let Some(nested) = self.decode_nested(field_data_offset, obj, field, depth)? {
                result.insert(fname, nested);
                continue;
            }
            let value = self.decode_field(field_data_offset, field, depth, &union_values)?;

            if let Some(v) = value {
                result.insert(fname, v);
            }
        }

        Ok(Value::Object(result))
    }

    /// Whether `value_type`, the type of a field or of its elements, is the
    /// one of the type field of a union, which may have an underlying type.
    fn is_union_type(&self, value_type: BaseType, ty: &ResolvedType) -> bool {
        let index = ty.index.and_then(|index| usize::try_from(index).ok());
        let enum_def = index.and_then(|index| self.schema.enums.get(index));
        value_type.is_scalar() && enum_def.is_some_and(|enum_def| enum_def.is_union)
    }

    /// An integer of any type, with the bits of a `ulong`.
    fn read_integer(&self, offset: usize, bt: BaseType) -> Result<i64, JsonError> {
        Ok(match bt {
            BaseType::BASE_TYPE_BYTE => self.reader.read_i8(offset)?.into(),
            BaseType::BASE_TYPE_SHORT => self.reader.read_i16_le(offset)?.into(),
            BaseType::BASE_TYPE_U_SHORT => self.reader.read_u16_le(offset)?.into(),
            BaseType::BASE_TYPE_INT => self.reader.read_i32_le(offset)?.into(),
            BaseType::BASE_TYPE_U_INT => self.reader.read_u32_le(offset)?.into(),
            BaseType::BASE_TYPE_LONG | BaseType::BASE_TYPE_U_LONG => {
                self.reader.read_i64_le(offset)?
            }
            _ => self.reader.read_u8(offset)?.into(),
        })
    }

    /// Where the offset at `offset` points to.
    fn follow(&self, offset: usize, is_64_bit: bool, context: &str) -> Result<usize, JsonError> {
        let relative = if is_64_bit {
            self.reader.read_u64_le(offset)?
        } else {
            self.reader.read_u32_le(offset)?.into()
        };
        checked_add(offset, to_usize(relative, context)?, context)
    }

    /// The number of elements of a vector, and where they start.
    fn read_vector_length(
        &self,
        vector_start: usize,
        ty: &ResolvedType,
    ) -> Result<(usize, usize), JsonError> {
        let (length, length_size) = if ty.base_type == BaseType::BASE_TYPE_VECTOR64 {
            (self.reader.read_u64_le(vector_start)?, 8)
        } else {
            (self.reader.read_u32_le(vector_start)?.into(), 4)
        };
        let count = to_usize(length, "vector element count")?;
        let data_start = checked_add(vector_start, length_size, "vector data start")?;
        Ok((count, data_start))
    }

    /// The buffer inside a field with the attribute `nested_flatbuffer` or
    /// `flexbuffer`.
    fn decode_nested(
        &self,
        offset: usize,
        obj: &ResolvedObject,
        field: &ResolvedField,
        depth: usize,
    ) -> Result<Option<Value>, JsonError> {
        let is_flexbuffer = is_flexbuffer(field);
        let table_index = nested_table_index(self.schema, obj, field)?;
        if table_index.is_none() && !is_flexbuffer {
            return Ok(None);
        }
        let vector = self.follow(offset, field.is_offset_64, "nested buffer")?;
        let (size, data_start) = self.read_vector_length(vector, &field.type_)?;
        if size == 0 {
            return Ok(None);
        }
        let bytes = self.reader.read_bytes(data_start, size)?;
        // Like upstream, if a field has both.
        let Some(table_index) = table_index.filter(|_| !is_flexbuffer) else {
            return decode_flexbuffer(bytes, &field.name, self.opts).map(Some);
        };
        let nested = Decoder::new(BufReader::new(bytes), self.schema, self.opts);
        let root = nested.reader.read_u32_le(0)? as usize;
        nested.decode_table(root, table_index, depth + 1).map(Some)
    }

    // -------------------------------------------------------------------
    // Field decoding
    // -------------------------------------------------------------------

    fn decode_field(
        &self,
        offset: usize,
        field: &ResolvedField,
        depth: usize,
        union_values: &TableUnionValues,
    ) -> Result<Option<Value>, JsonError> {
        let ty = &field.type_;
        let fname = field.name.as_str();
        match ty.base_type {
            // Scalars
            BaseType::BASE_TYPE_BOOL => {
                let v = self.reader.read_u8(offset)?;
                Ok(Some(Value::Bool(v != 0)))
            }

            BaseType::BASE_TYPE_BYTE => {
                let v = self.reader.read_i8(offset)?;
                Ok(Some(self.maybe_enum_value(v as i64, ty)))
            }
            BaseType::BASE_TYPE_U_BYTE => {
                let v = self.reader.read_u8(offset)?;
                Ok(Some(self.maybe_enum_value(v as i64, ty)))
            }
            BaseType::BASE_TYPE_SHORT => {
                let v = self.reader.read_i16_le(offset)?;
                Ok(Some(self.maybe_enum_value(v as i64, ty)))
            }
            BaseType::BASE_TYPE_U_SHORT => {
                let v = self.reader.read_u16_le(offset)?;
                Ok(Some(self.maybe_enum_value(v as i64, ty)))
            }
            BaseType::BASE_TYPE_INT => {
                let v = self.reader.read_i32_le(offset)?;
                Ok(Some(self.maybe_enum_value(v as i64, ty)))
            }
            BaseType::BASE_TYPE_U_INT => {
                let v = self.reader.read_u32_le(offset)?;
                Ok(Some(self.maybe_enum_value(v as i64, ty)))
            }
            BaseType::BASE_TYPE_LONG => {
                let v = self.reader.read_i64_le(offset)?;
                Ok(Some(self.maybe_enum_value(v, ty)))
            }
            BaseType::BASE_TYPE_U_LONG => {
                let v = self.reader.read_u64_le(offset)?;
                Ok(Some(self.maybe_ulong_enum_value(v, ty)))
            }
            BaseType::BASE_TYPE_FLOAT => {
                let v = self.reader.read_f32_le(offset)?;
                Ok(Some(self.float_value(shortest_double(v))))
            }
            BaseType::BASE_TYPE_DOUBLE => {
                let v = self.reader.read_f64_le(offset)?;
                Ok(Some(self.float_value(v)))
            }

            // Union type discriminant -- output as enum name or integer
            BaseType::BASE_TYPE_U_TYPE => {
                let v = self.reader.read_u8(offset)?;
                let enum_idx = require_type_index(ty, fname)?;
                Ok(Some(self.enum_value_to_json(v as i64, enum_idx)))
            }

            // String
            BaseType::BASE_TYPE_STRING => {
                let str_start = self.follow(offset, field.is_offset_64, "string field")?;
                let length = self.reader.read_u32_le(str_start)? as usize;
                let bytes = self.reader.read_bytes(str_start + 4, length)?;
                Ok(Some(string_to_json(bytes, fname, self.opts)?))
            }

            // Table (referenced by offset)
            BaseType::BASE_TYPE_TABLE => {
                let uoffset = self.reader.read_u32_le(offset)? as usize;
                let table_start = offset + uoffset;
                let obj_idx = require_type_index(ty, fname)?;
                let val = self.decode_table(table_start, obj_idx, depth + 1)?;
                Ok(Some(val))
            }

            // Struct (inline in the table)
            BaseType::BASE_TYPE_STRUCT => {
                let obj_idx = require_type_index(ty, fname)?;
                let val = self.decode_struct(offset, obj_idx, depth + 1)?;
                Ok(Some(val))
            }

            // Vector
            BaseType::BASE_TYPE_VECTOR | BaseType::BASE_TYPE_VECTOR64 => {
                let vec_start = self.follow(offset, field.is_offset_64, "vector field")?;
                let val = if ty.element_type == Some(BaseType::BASE_TYPE_UNION) {
                    let discriminants = union_values.vectors.get(fname).ok_or_else(|| {
                        JsonError::MissingUnionType {
                            field_name: fname.to_string(),
                        }
                    })?;
                    self.decode_union_vector(vec_start, ty, fname, discriminants, depth + 1)?
                } else {
                    self.decode_vector(vec_start, ty, fname, depth + 1)?
                };
                Ok(Some(val))
            }

            // Union data
            BaseType::BASE_TYPE_UNION => {
                if let Some(&discriminant) = union_values.scalars.get(fname) {
                    if discriminant == 0 {
                        return Ok(None);
                    }
                    let uoffset = self.reader.read_u32_le(offset)? as usize;
                    let data_start = offset + uoffset;
                    let val =
                        self.decode_union_data(data_start, ty, fname, discriminant, depth + 1)?;
                    Ok(Some(val))
                } else {
                    Ok(None)
                }
            }

            _ => Ok(None),
        }
    }

    // -------------------------------------------------------------------
    // Struct decoding (inline, fixed layout)
    // -------------------------------------------------------------------

    fn decode_struct(
        &self,
        offset: usize,
        obj_idx: usize,
        depth: usize,
    ) -> Result<Value, JsonError> {
        if depth > MAX_DEPTH {
            return Err(JsonError::MaxDepthExceeded { max: MAX_DEPTH });
        }

        let obj = self.get_object(obj_idx)?;
        let fields: Vec<ResolvedField> = obj.fields.clone();

        let mut result = Map::new();

        for field in &fields {
            let field_ty = &field.type_;
            let field_bt = field_ty.base_type;
            let field_offset = offset + field.offset.unwrap_or(0) as usize;
            let fname = self.key(field);

            match field_bt {
                BaseType::BASE_TYPE_STRUCT => {
                    let inner_idx = require_type_index(field_ty, &fname)?;
                    let val = self.decode_struct(field_offset, inner_idx, depth + 1)?;
                    result.insert(fname, val);
                }
                BaseType::BASE_TYPE_ARRAY => {
                    let val = self.decode_fixed_array(field_offset, field_ty, depth + 1)?;
                    result.insert(fname, val);
                }
                BaseType::BASE_TYPE_BOOL => {
                    let v = self.reader.read_u8(field_offset)?;
                    result.insert(fname, Value::Bool(v != 0));
                }
                bt if bt.is_scalar() => {
                    let val = self.read_scalar_value(field_offset, bt, field_ty)?;
                    result.insert(fname, val);
                }
                _ => {}
            }
        }

        Ok(Value::Object(result))
    }

    // -------------------------------------------------------------------
    // Fixed-length array decoding (struct-only)
    // -------------------------------------------------------------------

    fn decode_fixed_array(
        &self,
        offset: usize,
        ty: &ResolvedType,
        depth: usize,
    ) -> Result<Value, JsonError> {
        let elem_bt = ty.element_type.unwrap_or(BaseType::BASE_TYPE_U_BYTE);
        let fixed_len = ty.fixed_length.unwrap_or(0) as usize;

        let mut arr = Vec::with_capacity(fixed_len);

        match elem_bt {
            bt if bt.is_scalar() => {
                let elem_size = bt.scalar_byte_size();
                for i in 0..fixed_len {
                    let elem_offset = offset + i * elem_size;
                    let val = self.read_scalar_value(elem_offset, bt, ty)?;
                    arr.push(val);
                }
            }
            BaseType::BASE_TYPE_STRUCT => {
                let inner_idx = require_type_index(ty, "fixed_array element")?;
                let obj = self.get_object(inner_idx)?;
                let struct_size = obj.byte_size.unwrap_or(0) as usize;
                for i in 0..fixed_len {
                    let elem_offset = offset + i * struct_size;
                    let val = self.decode_struct(elem_offset, inner_idx, depth + 1)?;
                    arr.push(val);
                }
            }
            _ => {}
        }

        Ok(Value::Array(arr))
    }

    // -------------------------------------------------------------------
    // Vector decoding
    // -------------------------------------------------------------------

    fn decode_vector(
        &self,
        vec_start: usize,
        ty: &ResolvedType,
        fname: &str,
        depth: usize,
    ) -> Result<Value, JsonError> {
        let (count, data_start) = self.read_vector_length(vec_start, ty)?;
        let elem_bt = ty.element_type.unwrap_or(BaseType::BASE_TYPE_U_BYTE);
        let elem_size = match elem_bt {
            bt if bt.is_scalar() => bt.scalar_byte_size(),
            BaseType::BASE_TYPE_STRING | BaseType::BASE_TYPE_TABLE | BaseType::BASE_TYPE_UNION => 4,
            BaseType::BASE_TYPE_STRUCT => {
                let obj_idx = require_type_index(ty, "vector element")?;
                self.get_object(obj_idx)?.byte_size.unwrap_or(0) as usize
            }
            _ => 0,
        };
        let storage_size = checked_mul(count, elem_size, "vector storage size")?;
        self.reader.check_bounds(data_start, storage_size)?;

        if count > self.opts.max_vector_elements {
            return Err(JsonError::VectorElementLimitExceeded {
                count,
                max: self.opts.max_vector_elements,
            });
        }

        let mut arr = Vec::new();
        arr.try_reserve_exact(count)
            .map_err(|_| JsonError::VectorAllocationFailed { count })?;

        match elem_bt {
            bt if bt.is_scalar() => {
                for i in 0..count {
                    let elem_offset = checked_vector_element_offset(data_start, i, elem_size)?;
                    let val = self.read_scalar_value(elem_offset, bt, ty)?;
                    arr.push(val);
                }
            }

            BaseType::BASE_TYPE_STRING => {
                for i in 0..count {
                    let elem_offset = checked_vector_element_offset(data_start, i, 4)?;
                    let uoffset =
                        usize::try_from(self.reader.read_u32_le(elem_offset)?).map_err(|_| {
                            JsonError::ArithmeticOverflow {
                                context: "string vector element offset".to_string(),
                            }
                        })?;
                    let str_start = checked_add(elem_offset, uoffset, "string vector target")?;
                    let length =
                        usize::try_from(self.reader.read_u32_le(str_start)?).map_err(|_| {
                            JsonError::ArithmeticOverflow {
                                context: "string vector element length".to_string(),
                            }
                        })?;
                    let bytes_start = checked_add(str_start, 4, "string vector data start")?;
                    let bytes = self.reader.read_bytes(bytes_start, length)?;
                    arr.push(string_to_json(bytes, fname, self.opts)?);
                }
            }

            BaseType::BASE_TYPE_TABLE => {
                let obj_idx = require_type_index(ty, "vector element")?;
                for i in 0..count {
                    let elem_offset = checked_vector_element_offset(data_start, i, 4)?;
                    let uoffset =
                        usize::try_from(self.reader.read_u32_le(elem_offset)?).map_err(|_| {
                            JsonError::ArithmeticOverflow {
                                context: "table vector element offset".to_string(),
                            }
                        })?;
                    let table_start = checked_add(elem_offset, uoffset, "table vector target")?;
                    let val = self.decode_table(table_start, obj_idx, depth + 1)?;
                    arr.push(val);
                }
            }

            BaseType::BASE_TYPE_STRUCT => {
                let obj_idx = require_type_index(ty, "vector element")?;
                let obj = self.get_object(obj_idx)?;
                let struct_size = obj.byte_size.unwrap_or(0) as usize;
                for i in 0..count {
                    let elem_offset = checked_vector_element_offset(data_start, i, struct_size)?;
                    let val = self.decode_struct(elem_offset, obj_idx, depth + 1)?;
                    arr.push(val);
                }
            }

            BaseType::BASE_TYPE_UNION => {}

            _ => {}
        }

        Ok(Value::Array(arr))
    }

    fn decode_union_vector(
        &self,
        vector_start: usize,
        ty: &ResolvedType,
        field_name: &str,
        discriminants: &[i64],
        depth: usize,
    ) -> Result<Value, JsonError> {
        let count = usize::try_from(self.reader.read_u32_le(vector_start)?).map_err(|_| {
            JsonError::ArithmeticOverflow {
                context: format!("union vector '{field_name}' count"),
            }
        })?;
        if count != discriminants.len() {
            return Err(JsonError::UnionVectorLengthMismatch {
                field_name: field_name.to_string(),
                type_count: discriminants.len(),
                value_count: count,
            });
        }
        if count > self.opts.max_vector_elements {
            return Err(JsonError::VectorElementLimitExceeded {
                count,
                max: self.opts.max_vector_elements,
            });
        }
        let data_start = checked_add(vector_start, 4, "union vector data")?;
        self.reader
            .check_bounds(data_start, checked_mul(count, 4, "union vector storage")?)?;

        let mut values = Vec::new();
        values
            .try_reserve_exact(count)
            .map_err(|_| JsonError::VectorAllocationFailed { count })?;
        for (index, &discriminant) in discriminants.iter().enumerate() {
            if discriminant == 0 {
                values.push(Value::Null);
                continue;
            }
            let element = checked_vector_element_offset(data_start, index, 4)?;
            let uoffset = usize::try_from(self.reader.read_u32_le(element)?).map_err(|_| {
                JsonError::ArithmeticOverflow {
                    context: format!("union vector '{field_name}' element offset"),
                }
            })?;
            let target = checked_add(element, uoffset, "union vector element target")?;
            values.push(self.decode_union_data(target, ty, field_name, discriminant, depth + 1)?);
        }
        Ok(Value::Array(values))
    }

    // -------------------------------------------------------------------
    // Union data decoding
    // -------------------------------------------------------------------

    fn decode_union_data(
        &self,
        offset: usize,
        ty: &ResolvedType,
        fname: &str,
        discriminant: i64,
        depth: usize,
    ) -> Result<Value, JsonError> {
        if discriminant == 0 {
            return Ok(Value::Null);
        }

        let enum_idx = require_type_index(ty, "union")?;
        let enum_def = self.get_enum(enum_idx)?;

        let variant = enum_def.values.iter().find(|v| v.value == discriminant);

        if let Some(variant) = variant {
            if let Some(ref union_type) = variant.union_type {
                let variant_bt = union_type.base_type;

                return match variant_bt {
                    BaseType::BASE_TYPE_TABLE => {
                        let variant_idx = require_type_index(union_type, "union variant")?;
                        self.decode_table(offset, variant_idx, depth + 1)
                    }
                    BaseType::BASE_TYPE_STRUCT => {
                        let variant_idx = require_type_index(union_type, "union variant")?;
                        self.decode_struct(offset, variant_idx, depth + 1)
                    }
                    BaseType::BASE_TYPE_STRING => {
                        let length = self.reader.read_u32_le(offset)? as usize;
                        let bytes = self.reader.read_bytes(offset + 4, length)?;
                        string_to_json(bytes, fname, self.opts)
                    }
                    _ => Ok(Value::Null),
                };
            }
        }

        Err(JsonError::UnknownUnionType {
            field_name: fname.to_string(),
            value: discriminant,
        })
    }

    // -------------------------------------------------------------------
    // Scalar reading
    // -------------------------------------------------------------------

    fn read_scalar_value(
        &self,
        offset: usize,
        bt: BaseType,
        ty: &ResolvedType,
    ) -> Result<Value, JsonError> {
        match bt {
            BaseType::BASE_TYPE_BOOL => {
                let v = self.reader.read_u8(offset)?;
                Ok(Value::Bool(v != 0))
            }
            BaseType::BASE_TYPE_BYTE => {
                let v = self.reader.read_i8(offset)?;
                Ok(self.maybe_enum_value(v as i64, ty))
            }
            BaseType::BASE_TYPE_U_BYTE => {
                let v = self.reader.read_u8(offset)?;
                Ok(self.maybe_enum_value(v as i64, ty))
            }
            BaseType::BASE_TYPE_SHORT => {
                let v = self.reader.read_i16_le(offset)?;
                Ok(self.maybe_enum_value(v as i64, ty))
            }
            BaseType::BASE_TYPE_U_SHORT => {
                let v = self.reader.read_u16_le(offset)?;
                Ok(self.maybe_enum_value(v as i64, ty))
            }
            BaseType::BASE_TYPE_INT => {
                let v = self.reader.read_i32_le(offset)?;
                Ok(self.maybe_enum_value(v as i64, ty))
            }
            BaseType::BASE_TYPE_U_INT => {
                let v = self.reader.read_u32_le(offset)?;
                Ok(self.maybe_enum_value(v as i64, ty))
            }
            BaseType::BASE_TYPE_LONG => {
                let v = self.reader.read_i64_le(offset)?;
                Ok(self.maybe_enum_value(v, ty))
            }
            BaseType::BASE_TYPE_U_LONG => {
                let v = self.reader.read_u64_le(offset)?;
                Ok(self.maybe_ulong_enum_value(v, ty))
            }
            BaseType::BASE_TYPE_FLOAT => {
                let v = self.reader.read_f32_le(offset)?;
                Ok(self.float_value(shortest_double(v)))
            }
            BaseType::BASE_TYPE_DOUBLE => {
                let v = self.reader.read_f64_le(offset)?;
                Ok(self.float_value(v))
            }
            BaseType::BASE_TYPE_U_TYPE => {
                let v = self.reader.read_u8(offset)?;
                let enum_idx = require_type_index(ty, "union type vector element")?;
                Ok(self.enum_value_to_json(v as i64, enum_idx))
            }
            _ => Ok(Value::Null),
        }
    }

    // -------------------------------------------------------------------
    // Enum helpers
    // -------------------------------------------------------------------

    /// Convert an integer value to JSON, resolving enum names if applicable.
    fn maybe_enum_value(&self, val: i64, ty: &ResolvedType) -> Value {
        let enum_idx = ty.index.and_then(|idx| usize::try_from(idx).ok());
        enum_idx
            .and_then(|idx| self.enum_names(val, idx))
            .unwrap_or_else(|| json!(val))
    }

    /// Like [`Self::maybe_enum_value`], for a `ulong`.
    fn maybe_ulong_enum_value(&self, val: u64, ty: &ResolvedType) -> Value {
        match self.maybe_enum_value(val as i64, ty) {
            Value::Number(_) => json!(val),
            names => names,
        }
    }

    /// Convert an enum discriminant to JSON (name or integer).
    fn enum_value_to_json(&self, val: i64, enum_idx: usize) -> Value {
        self.enum_names(val, enum_idx).unwrap_or_else(|| json!(val))
    }

    /// The name of an enum value, or the names of all flags in a combination
    /// of `bit_flags`. `None` if a part of the value has no name.
    fn enum_names(&self, val: i64, enum_idx: usize) -> Option<Value> {
        if !self.opts.output_enum_identifiers {
            return None;
        }
        let enum_def = self.schema.enums.get(enum_idx)?;
        if let Some(ev) = enum_def.values.iter().find(|ev| ev.value == val) {
            // A variant from another namespace, `N.A`, is written `N_A`.
            return Some(Value::String(ev.name.replace('.', "_")));
        }
        let is_bit_flags = enum_def.attributes.as_ref().is_some_and(|a| {
            a.entries
                .iter()
                .any(|entry| entry.key.as_deref() == Some("bit_flags"))
        });
        if !is_bit_flags || val == 0 {
            return None;
        }
        let flags = || enum_def.values.iter().filter(|ev| ev.value & val != 0);
        let covered = flags().fold(0, |bits, ev| bits | ev.value);
        let names: Vec<&str> = flags().map(|ev| ev.name.as_str()).collect();
        (covered == val).then(|| Value::String(names.join(" ")))
    }

    fn float_value(&self, value: f64) -> Value {
        match float_to_json(value) {
            Value::String(text) if self.opts.bare_non_finite => Value::String(mark_verbatim(&text)),
            value => value,
        }
    }

    /// The key for `field` in the result.
    fn key(&self, field: &ResolvedField) -> String {
        let is_group = matches!(
            field.type_.base_type,
            BaseType::BASE_TYPE_TABLE
                | BaseType::BASE_TYPE_STRUCT
                | BaseType::BASE_TYPE_VECTOR
                | BaseType::BASE_TYPE_VECTOR64
        );
        if is_group && self.opts.mark_groups {
            mark_group(&field.name)
        } else {
            field.name.clone()
        }
    }

    /// Produce a default JSON value for a field type.
    fn default_value(
        &self,
        field: &ResolvedField,
        bt: BaseType,
        ty: &ResolvedType,
    ) -> Option<Value> {
        if field.is_optional && bt.is_scalar() {
            return Some(Value::Null);
        }
        // Use the field's default_integer / default_real if available,
        // otherwise use the type's zero value.
        match bt {
            BaseType::BASE_TYPE_BOOL => {
                let v = field.default_integer.unwrap_or(0);
                Some(Value::Bool(v != 0))
            }
            BaseType::BASE_TYPE_BYTE
            | BaseType::BASE_TYPE_U_BYTE
            | BaseType::BASE_TYPE_SHORT
            | BaseType::BASE_TYPE_U_SHORT
            | BaseType::BASE_TYPE_INT
            | BaseType::BASE_TYPE_U_INT
            | BaseType::BASE_TYPE_LONG => {
                let v = field.default_integer.unwrap_or(0);
                Some(self.maybe_enum_value(v, ty))
            }
            BaseType::BASE_TYPE_U_LONG => {
                let v = field.default_integer.unwrap_or(0) as u64;
                Some(self.maybe_ulong_enum_value(v, ty))
            }
            BaseType::BASE_TYPE_FLOAT => {
                // As a reader of the buffer gets it.
                let v = field.default_real.unwrap_or(0.0) as f32;
                Some(self.float_value(shortest_double(v)))
            }
            BaseType::BASE_TYPE_DOUBLE => {
                let v = field.default_real.unwrap_or(0.0);
                Some(self.float_value(v))
            }
            BaseType::BASE_TYPE_U_TYPE => {
                let v = field.default_integer.unwrap_or(0);
                let enum_idx = ty.index.filter(|&i| i >= 0).map(|i| i as usize)?;
                Some(self.enum_value_to_json(v, enum_idx))
            }
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// Free functions
// ---------------------------------------------------------------------------

fn to_usize(value: u64, context: &str) -> Result<usize, JsonError> {
    usize::try_from(value).map_err(|_| JsonError::ArithmeticOverflow {
        context: context.to_string(),
    })
}

fn checked_add(base: usize, relative: usize, context: &str) -> Result<usize, JsonError> {
    base.checked_add(relative)
        .ok_or_else(|| JsonError::ArithmeticOverflow {
            context: context.to_string(),
        })
}

fn checked_mul(count: usize, size: usize, context: &str) -> Result<usize, JsonError> {
    count
        .checked_mul(size)
        .ok_or_else(|| JsonError::ArithmeticOverflow {
            context: context.to_string(),
        })
}

fn checked_vector_element_offset(
    data_start: usize,
    index: usize,
    elem_size: usize,
) -> Result<usize, JsonError> {
    let relative = checked_mul(index, elem_size, "vector element position")?;
    checked_add(data_start, relative, "vector element address")
}

/// Extract a non-negative type index from a `ResolvedType`, or return a `JsonError`.
fn require_type_index(ty: &ResolvedType, context: &str) -> Result<usize, JsonError> {
    ty.index
        .filter(|&i| i >= 0)
        .map(|i| i as usize)
        .ok_or_else(|| JsonError::MissingTypeIndex {
            context: context.to_string(),
        })
}

/// The index of the table named by the attribute `nested_flatbuffer`.
pub(super) fn nested_table_index(
    schema: &ResolvedSchema,
    obj: &ResolvedObject,
    field: &ResolvedField,
) -> Result<Option<usize>, JsonError> {
    let attribute = field
        .attributes
        .as_ref()
        .and_then(|a| a.get("nested_flatbuffer"));
    let Some(name) = attribute.map(|name| name.trim_matches('"')) else {
        return Ok(None);
    };
    let namespace = obj.namespace.as_ref().and_then(|n| n.namespace.as_deref());
    schema
        .find_table_in_scope(name, namespace.unwrap_or(""))
        .map(Some)
        .ok_or_else(|| JsonError::UnknownNestedType {
            field_name: field.name.clone(),
            type_name: name.to_string(),
        })
}

/// The field holds a FlexBuffer.
pub(super) fn is_flexbuffer(field: &ResolvedField) -> bool {
    field.type_.base_type == BaseType::BASE_TYPE_VECTOR
        && field
            .attributes
            .as_ref()
            .is_some_and(|a| a.has("flexbuffer"))
}

fn string_to_json(
    bytes: &[u8],
    field_name: &str,
    options: &JsonOptions,
) -> Result<Value, JsonError> {
    match std::str::from_utf8(bytes) {
        Ok(text) => Ok(Value::String(text.to_string())),
        Err(_) if options.allow_non_utf8 => Ok(Value::String(mark_bytes(bytes))),
        Err(_) => Err(JsonError::InvalidUtf8 {
            field_name: field_name.to_string(),
        }),
    }
}

/// The double with the fewest digits that reads back as `v`: 0.1, not
/// 0.10000000149011612.
fn shortest_double(v: f32) -> f64 {
    v.to_string().parse().unwrap_or(f64::from(v))
}

/// Convert an f64 to a JSON value, preserving integer representation for whole numbers.
pub(super) fn float_to_json(v: f64) -> Value {
    if v.is_nan() {
        Value::String("nan".to_string())
    } else if v == f64::INFINITY {
        Value::String("inf".to_string())
    } else if v == f64::NEG_INFINITY {
        Value::String("-inf".to_string())
    } else {
        json!(v)
    }
}
